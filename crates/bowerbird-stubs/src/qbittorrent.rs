//! qBittorrent's Web API v2: the calls `bowerbird-qbittorrent` makes, plus categories
//! and version for a curious person. A download is a timer; one runs at a time, in the
//! order added, and leaves placeholder videos when it ends.

use std::collections::{BTreeSet, HashMap};
use std::path::{Component, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use axum::extract::{Multipart, Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Form, Json, Router};
use serde_json::{Value, json};
use tokio::sync::Notify;
use tokio::time::Instant;

use crate::magnet::{Magnet, Misbehaviour};
use crate::not_found::not_found;
use crate::torrent_file::magnet_of;

/// qBittorrent's "forever" ETA.
const NO_ETA: u64 = 8_640_000;

#[derive(Debug, Clone)]
pub struct QbittorrentStubSettings {
    /// Where a download lands when the add call names no `savepath`.
    pub downloads: PathBuf,
    /// Each download takes a random time between these.
    pub min_duration: Duration,
    pub max_duration: Duration,
}

#[derive(Clone)]
pub struct QbittorrentStub {
    inner: Arc<Inner>,
}

struct Inner {
    settings: QbittorrentStubSettings,
    queue: Mutex<Queue>,
    /// Wakes the worker on an add, and on a delete that may have cancelled its download.
    wake: Notify,
}

#[derive(Default)]
struct Queue {
    /// In the order added, which is the order they run.
    torrents: Vec<Torrent>,
    categories: BTreeSet<String>,
}

struct Torrent {
    magnet: Magnet,
    category: String,
    save_path: PathBuf,
    /// Progress and speed are reckoned against it.
    size: u64,
    added_on: i64,
    state: TorrentState,
}

#[derive(Clone, Copy)]
enum TorrentState {
    Queued,
    Downloading {
        started: Instant,
        takes: Duration,
    },
    Done {
        completed_on: i64,
    },
    /// Never runs, so it holds up no other download.
    Stalled,
    /// A third done when its seeders left; never runs either.
    NoSeeds,
    Errored,
}

impl QbittorrentStub {
    /// Starts the worker; needs a tokio runtime.
    pub fn new(settings: QbittorrentStubSettings) -> Self {
        let stub = Self {
            inner: Arc::new(Inner {
                settings,
                queue: Mutex::default(),
                wake: Notify::new(),
            }),
        };
        tokio::spawn(stub.clone().work());
        stub
    }

    pub fn router(&self) -> Router {
        Router::new()
            .route("/api/v2/auth/login", post(login))
            .route("/api/v2/auth/logout", post(ok))
            .route("/api/v2/app/version", get(version))
            .route("/api/v2/app/webapiVersion", get(webapi_version))
            .route("/api/v2/torrents/info", get(info))
            .route("/api/v2/torrents/files", get(files))
            .route("/api/v2/torrents/add", post(add))
            .route("/api/v2/torrents/delete", post(delete))
            .route("/api/v2/torrents/categories", get(categories))
            .route("/api/v2/torrents/createCategory", post(create_category))
            .fallback(not_found)
            .with_state(self.clone())
    }

    fn queue(&self) -> MutexGuard<'_, Queue> {
        #[allow(
            clippy::expect_used,
            reason = "nothing panics while holding the lock; if it did, the stub is broken"
        )]
        self.inner.queue.lock().expect("queue lock")
    }

    /// Strictly one at a time: the oldest queued download starts when the last one ends
    /// or is deleted.
    async fn work(self) {
        loop {
            let Some((hash, started, deadline)) = self.start_next() else {
                self.inner.wake.notified().await;
                continue;
            };
            let finished = loop {
                tokio::select! {
                    () = tokio::time::sleep_until(deadline) => break true,
                    () = self.inner.wake.notified() => {
                        if !self.exists(&hash) {
                            break false;
                        }
                    }
                }
            };
            if finished {
                self.complete(&hash, started).await;
            }
        }
    }

    fn start_next(&self) -> Option<(String, Instant, Instant)> {
        let takes = self.duration();
        let mut queue = self.queue();
        let next = queue
            .torrents
            .iter_mut()
            .find(|t| matches!(t.state, TorrentState::Queued))?;
        let started = Instant::now();
        next.state = TorrentState::Downloading { started, takes };
        tracing::info!(name = %next.magnet.name, seconds = takes.as_secs_f64(), "downloading");
        Some((next.magnet.hash.clone(), started, started + takes))
    }

    fn exists(&self, hash: &str) -> bool {
        self.queue().torrents.iter().any(|t| t.magnet.hash == hash)
    }

    fn duration(&self) -> Duration {
        let QbittorrentStubSettings {
            min_duration: min,
            max_duration: max,
            ..
        } = self.inner.settings;
        let spread = max.saturating_sub(min).as_millis() as u64;
        let random = getrandom::u64().unwrap_or(0);
        min + Duration::from_millis(random % (spread + 1))
    }

    /// `started` tells this download from the same hash deleted and added again.
    async fn complete(&self, hash: &str, started: Instant) {
        let this_download = |t: &Torrent| {
            t.magnet.hash == hash
                && matches!(t.state, TorrentState::Downloading { started: s, .. } if s == started)
        };
        let placement = {
            let queue = self.queue();
            let found = queue.torrents.iter().find(|t| this_download(t));
            found.map(|t| (t.save_path.clone(), t.magnet.payload()))
        };
        let Some((save_path, files)) = placement else {
            return;
        };
        for (file, bytes) in &files {
            let path = save_path.join(file);
            let written = match path.parent() {
                Some(parent) => tokio::fs::create_dir_all(parent).await,
                None => Ok(()),
            };
            if let Err(error) = written.and(tokio::fs::write(&path, bytes).await) {
                tracing::error!(path = %path.display(), %error, "writing a placeholder");
            }
        }
        let mut queue = self.queue();
        if let Some(torrent) = queue.torrents.iter_mut().find(|t| this_download(t)) {
            tracing::info!(name = %torrent.magnet.name, "completed");
            torrent.state = TorrentState::Done {
                completed_on: now_seconds(),
            };
        }
    }
}

fn now_seconds() -> i64 {
    jiff::Timestamp::now().as_second()
}

async fn ok() -> &'static str {
    "Ok."
}

/// Any username and password. The cookie is only for show: no call checks it.
async fn login() -> Response {
    (
        [(header::SET_COOKIE, "SID=bowerbird-stubs; HttpOnly; path=/")],
        "Ok.",
    )
        .into_response()
}

async fn version() -> &'static str {
    "v5.0.0"
}

async fn webapi_version() -> &'static str {
    "2.11.2"
}

async fn info(
    State(stub): State<QbittorrentStub>,
    Query(params): Query<HashMap<String, String>>,
) -> Json<Vec<Value>> {
    let hashes: Option<Vec<&str>> = params
        .get("hashes")
        .filter(|h| h.as_str() != "all")
        .map(|h| h.split('|').collect());
    let category = params.get("category");
    let queue = stub.queue();
    let now = Instant::now();
    let listed = queue
        .torrents
        .iter()
        .enumerate()
        .filter(|(_, t)| category.is_none_or(|c| &t.category == c))
        .filter(|(_, t)| {
            hashes
                .as_ref()
                .is_none_or(|hashes| hashes.contains(&t.magnet.hash.as_str()))
        })
        .map(|(position, torrent)| torrent_info(torrent, position + 1, now))
        .collect();
    Json(listed)
}

fn torrent_info(torrent: &Torrent, priority: usize, now: Instant) -> Value {
    let size = torrent.size;
    let (state, progress, speed, eta, completed_on) = match torrent.state {
        TorrentState::Queued => ("queuedDL", 0.0, 0, NO_ETA, -1),
        TorrentState::Downloading { started, takes } => {
            let elapsed = now.saturating_duration_since(started);
            let progress = (elapsed.as_secs_f64() / takes.as_secs_f64().max(0.001)).min(0.999);
            let speed = (size as f64 / takes.as_secs_f64().max(0.001)) as u64;
            let eta = takes.saturating_sub(elapsed).as_secs();
            ("downloading", progress, speed, eta, -1)
        }
        TorrentState::Done { completed_on } => ("stalledUP", 1.0, 0, 0, completed_on),
        TorrentState::Stalled => ("stalledDL", 0.0, 0, NO_ETA, -1),
        TorrentState::NoSeeds => ("stalledDL", 0.3, 0, NO_ETA, -1),
        TorrentState::Errored => ("error", 0.0, 0, NO_ETA, -1),
    };
    let left = ((1.0 - progress) * size as f64) as u64;
    let save_path = torrent.save_path.to_string_lossy();
    json!({
        "hash": torrent.magnet.hash,
        "name": torrent.magnet.name,
        "state": state,
        "progress": progress,
        "size": size,
        "total_size": size,
        "amount_left": left,
        "downloaded": size - left,
        "dlspeed": speed,
        "upspeed": 0,
        "ratio": 0.0,
        "eta": eta,
        "num_seeds": if matches!(torrent.state, TorrentState::NoSeeds) { 0 } else { 12 },
        "num_leechs": 3,
        "priority": if completed_on < 0 { priority } else { 0 },
        "category": torrent.category,
        "save_path": save_path,
        "download_path": "",
        "content_path": torrent.save_path.join(&torrent.magnet.name).to_string_lossy(),
        "added_on": torrent.added_on,
        "completion_on": completed_on,
        "magnet_uri": torrent.magnet.link(),
    })
}

async fn files(
    State(stub): State<QbittorrentStub>,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    let hash = params.get("hash").map_or("", String::as_str);
    let queue = stub.queue();
    let Some(torrent) = queue.torrents.iter().find(|t| t.magnet.hash == hash) else {
        return (StatusCode::NOT_FOUND, "Torrent hash was not found").into_response();
    };
    let done = matches!(torrent.state, TorrentState::Done { .. });
    let payload = torrent.magnet.payload();
    // The size the torrent claims, not the placeholder's: Bowerbird compares it with the
    // Release's. A sample is a sliver of it.
    let size = match Misbehaviour::of(&torrent.magnet.name) {
        Some(Misbehaviour::Sample) => torrent.size / 100,
        _ => torrent.size / payload.len().max(1) as u64,
    };
    let files: Vec<Value> = payload
        .into_iter()
        .enumerate()
        .map(|(index, (name, _))| {
            json!({
                "index": index,
                "name": name,
                "size": size,
                "progress": if done { 1.0 } else { 0.0 },
                "priority": 1,
            })
        })
        .collect();
    Json(files).into_response()
}

/// A multipart form, as the real one takes: magnets in `urls`, or files in `torrents` as
/// the Indexer Stubs make them.
async fn add(State(stub): State<QbittorrentStub>, mut form: Multipart) -> Response {
    let mut urls = String::new();
    let mut files = Vec::new();
    let mut category = String::new();
    let mut save_path = None;
    while let Ok(Some(field)) = form.next_field().await {
        let name = field.name().unwrap_or_default().to_owned();
        if name == "torrents" {
            match field.bytes().await.ok().as_deref().and_then(magnet_of) {
                Some(magnet) => files.push(magnet),
                None => tracing::warn!("not a torrent file the Indexer Stubs make"),
            }
            continue;
        }
        let Ok(text) = field.text().await else {
            continue;
        };
        match name.as_str() {
            "urls" => urls = text,
            "category" => category = text,
            "savepath" if !text.is_empty() => save_path = Some(PathBuf::from(text)),
            _ => {}
        }
    }
    if let Some(path) = &save_path
        && (!path.is_absolute() || path.components().any(|c| c == Component::ParentDir))
    {
        return (
            StatusCode::BAD_REQUEST,
            "savepath must be absolute, without ..",
        )
            .into_response();
    }
    let save_path = save_path.unwrap_or_else(|| stub.inner.settings.downloads.clone());
    let mut added = false;
    {
        let mut queue = stub.queue();
        let magnets = urls.lines().filter_map(|link| {
            let magnet = Magnet::parse(link);
            if magnet.is_none() {
                tracing::warn!(link, "not a magnet with a v1 hash");
            }
            magnet
        });
        let given = magnets.chain(files);
        for magnet in given {
            // As qBittorrent does: a torrent it already has is not added again.
            if queue.torrents.iter().any(|t| t.magnet.hash == magnet.hash) {
                continue;
            }
            tracing::info!(name = %magnet.name, %category, "queued");
            queue.categories.insert(category.clone());
            let state = match Misbehaviour::of(&magnet.name) {
                Some(Misbehaviour::Stall) => TorrentState::Stalled,
                Some(Misbehaviour::NoSeeds) => TorrentState::NoSeeds,
                Some(Misbehaviour::Error) => TorrentState::Errored,
                Some(Misbehaviour::Sample) | None => TorrentState::Queued,
                Some(Misbehaviour::Reject) => continue,
            };
            queue.torrents.push(Torrent {
                size: size_of(&magnet),
                magnet,
                category: category.clone(),
                save_path: save_path.clone(),
                added_on: now_seconds(),
                state,
            });
            added = true;
        }
    }
    if !added {
        return "Fails.".into_response();
    }
    stub.inner.wake.notify_one();
    "Ok.".into_response()
}

/// A magnet without `xl` gets a pretend GiB per video.
fn size_of(magnet: &Magnet) -> u64 {
    const GIB: u64 = 1024 * 1024 * 1024;
    match magnet.bytes {
        0 => magnet.video_files().len() as u64 * GIB,
        bytes => bytes,
    }
}

#[derive(serde::Deserialize)]
struct DeleteForm {
    hashes: String,
    #[serde(rename = "deleteFiles", default)]
    delete_files: String,
}

#[allow(
    clippy::disallowed_methods,
    reason = "stands in for qBittorrent deleting its own files, wherever they are"
)]
async fn delete(State(stub): State<QbittorrentStub>, Form(form): Form<DeleteForm>) -> Response {
    let all = form.hashes == "all";
    let hashes: Vec<&str> = form.hashes.split('|').collect();
    let removed: Vec<Torrent> = {
        let mut queue = stub.queue();
        let (removed, kept) = std::mem::take(&mut queue.torrents)
            .into_iter()
            .partition(|t| all || hashes.contains(&t.magnet.hash.as_str()));
        queue.torrents = kept;
        removed
    };
    stub.inner.wake.notify_one();
    if form.delete_files == "true" {
        // Only what the stub wrote, so a delete can never reach past it.
        for torrent in removed {
            for (file, _) in torrent.magnet.payload() {
                let path = torrent.save_path.join(file);
                if let Err(error) = tokio::fs::remove_file(&path).await
                    && error.kind() != std::io::ErrorKind::NotFound
                {
                    tracing::warn!(path = %path.display(), %error, "deleting a placeholder");
                }
            }
            let folder = torrent.save_path.join(&torrent.magnet.name);
            if let Err(error) = tokio::fs::remove_dir(&folder).await
                && error.kind() != std::io::ErrorKind::NotFound
            {
                tracing::warn!(path = %folder.display(), %error, "deleting a Release folder");
            }
        }
    }
    StatusCode::OK.into_response()
}

async fn categories(State(stub): State<QbittorrentStub>) -> Json<Value> {
    let queue = stub.queue();
    let save_path = stub.inner.settings.downloads.to_string_lossy();
    let categories: serde_json::Map<String, Value> = queue
        .categories
        .iter()
        .map(|name| (name.clone(), json!({"name": name, "savePath": save_path})))
        .collect();
    Json(Value::Object(categories))
}

#[derive(serde::Deserialize)]
struct CategoryForm {
    category: String,
}

async fn create_category(
    State(stub): State<QbittorrentStub>,
    Form(form): Form<CategoryForm>,
) -> StatusCode {
    stub.queue().categories.insert(form.category);
    StatusCode::OK
}
