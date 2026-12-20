//! Announce to Jellyfin: the folders whose files were placed, replaced or deleted, so it
//! rescans those alone. Its own runner: changes are batched over a window, and a failed
//! call is retried from the cursor rather than skipped, since a refresh is safe to repeat
//! and a skipped one leaves Jellyfin stale.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use bowerbird_core::id::{EventId, JellyfinSinkId};
use bowerbird_core::path_mapping;
use bowerbird_core::{
    ConfigKind, Event, EventBus, LoggedEvent, MediaPath, Reached, ValidationError, url_field,
};
use bowerbird_http::{HttpClient, MAX_BODY_BYTES, read_body, refuses_the_key};
use bowerbird_secrets::{SecretName, Secrets};
use bowerbird_store::{Store, event_log};
use reqwest::Method;
use reqwest::header::AUTHORIZATION;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tokio::time::Instant;

use crate::sink::{SinkError, SinkName, secret};
use crate::sink_runner::{self, BATCH, POLL};

/// Tells a Jellyfin server what changed in the Library, defined in
/// `config/jellyfin_sinks/<id>.yaml`. A new id starts at the newest Event.
// #1919: its keys are bare under the item until the project rules on a prefix.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(extend("x-order" = ["url", "api_key", "sync_watch_data", "path_mappings"]))]
pub struct JellyfinSink {
    /// Jellyfin's address, like `http://jellyfin:8096`.
    ///
    /// Jellyfin is told which folders changed whenever files are placed, replaced or deleted, so it
    /// rescans only those.
    #[schemars(example = "http://jellyfin:8096")]
    pub url: String,
    /// An API key from Jellyfin's Dashboard > API Keys.
    pub api_key: SecretName,
    /// Reads what was watched in Jellyfin, for the Watched column.
    ///
    /// The `watch_sync` Schedule reads every Jellyfin user's plays; any one counts.
    #[serde(default)]
    pub sync_watch_data: bool,
    /// Bowerbird tells Jellyfin which folders changed, by Bowerbird's paths. If Jellyfin runs in
    /// its own container, it can know those folders by other paths. Each entry says: this path
    /// in Bowerbird is this path in Jellyfin. Leave it empty when both see the same paths.
    ///
    /// The first entry that matches turns Bowerbird's path into Jellyfin's. A path no entry
    /// matches is sent as Bowerbird sees it.
    #[serde(default)]
    pub path_mappings: Vec<PathMapping>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(extend("x-order" = ["local", "jellyfin"]))]
pub struct PathMapping {
    /// A path as Bowerbird sees it, like a Media path's.
    #[schemars(example = MediaPath::EXAMPLE)]
    pub local: PathBuf,
    /// That path as Jellyfin sees it.
    #[schemars(example = PathMapping::JELLYFIN_EXAMPLE)]
    pub jellyfin: PathBuf,
}

impl PathMapping {
    /// A `jellyfin` its empty field shows, and its refusal names.
    const JELLYFIN_EXAMPLE: &'static str = "/data/films";
}

impl ConfigKind for JellyfinSink {
    const KEY: &'static str = "jellyfin_sink";
    const FOLDER: &'static str = "jellyfin_sinks";
    type Id = JellyfinSinkId;

    fn validate(&self) -> Vec<ValidationError> {
        let mut errors = Vec::new();
        errors.extend(url_field::check("url", &self.url, Some("api_key")));
        for (index, mapping) in self.path_mappings.iter().enumerate() {
            if !mapping.local.is_absolute() {
                errors.push(ValidationError::new(
                    format!("path_mappings.{index}.local"),
                    format!("an absolute path, like {}", MediaPath::EXAMPLE),
                ));
            }
            if !mapping.jellyfin.is_absolute() {
                errors.push(ValidationError::new(
                    format!("path_mappings.{index}.jellyfin"),
                    format!("an absolute path, like {}", PathMapping::JELLYFIN_EXAMPLE),
                ));
            }
        }
        errors
    }
}

/// Jellyfin's `UpdateType`. It refreshes the folder either way; the type only says why.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub(crate) enum Update {
    Created,
    Deleted,
    Modified,
}

impl Update {
    fn and(self, other: Self) -> Self {
        if self == other { self } else { Self::Modified }
    }
}

/// The folders an Event changed: placed files' as `Created`, deleted files' as `Deleted`.
/// A file replaced in place is covered by its folder's refresh.
pub(crate) fn changes(event: &Event) -> Vec<(PathBuf, Update)> {
    let (files, update) = match event {
        Event::ReleasePlaced { files, .. } => (files, Update::Created),
        Event::TitleRemoved { files, .. } => (files, Update::Deleted),
        Event::TitleMoved {
            from_folder,
            to_folder,
            ..
        } => {
            return vec![
                (from_folder.clone(), Update::Deleted),
                (to_folder.clone(), Update::Created),
            ];
        }
        _ => return Vec::new(),
    };
    let mut folders: Vec<(PathBuf, Update)> = Vec::new();
    for file in files {
        let folder = file.parent().unwrap_or(file).to_path_buf();
        if !folders.iter().any(|(seen, _)| *seen == folder) {
            folders.push((folder, update));
        }
    }
    folders
}

/// `path` as Jellyfin sees it; the first match wins.
pub(crate) fn map_path(mappings: &[PathMapping], path: &Path) -> PathBuf {
    mappings
        .iter()
        .find_map(|mapping| path_mapping::map_prefix(&mapping.local, &mapping.jellyfin, path))
        .unwrap_or_else(|| path.to_owned())
}

/// Changes this close together go in one call, and calls are at least this far apart, so a
/// season pack is one rescan. Also long enough that a TitleRemoved, logged before its files
/// are deleted, is not rescanned while they are still there.
const WINDOW: Duration = Duration::from_secs(10);
const FIRST_RETRY: Duration = Duration::from_secs(5);
const MAX_RETRY: Duration = Duration::from_secs(600);
/// More folders than this in one call refresh the whole library instead: after a long
/// outage one scan is cheaper than hundreds of folder refreshes.
const MAX_FOLDERS: usize = 100;

/// The changes waiting for their call, and when that call may go. Time is passed in, so
/// tests drive it.
#[derive(Debug)]
pub(crate) struct Batch {
    window: Duration,
    pub(crate) changes: BTreeMap<PathBuf, Update>,
    /// The newest Event read; the cursor once the call works.
    pub(crate) through: Option<EventId>,
    opened: Option<Instant>,
    last_call: Option<Instant>,
    retry_at: Option<Instant>,
    retry_wait: Duration,
}

impl Batch {
    pub(crate) fn new(window: Duration) -> Self {
        Self {
            window,
            changes: BTreeMap::new(),
            through: None,
            opened: None,
            last_call: None,
            retry_at: None,
            retry_wait: FIRST_RETRY,
        }
    }

    pub(crate) fn add(&mut self, now: Instant, event: &LoggedEvent) {
        self.through = Some(event.id.clone());
        for (folder, update) in changes(&event.event) {
            self.opened.get_or_insert(now);
            self.changes
                .entry(folder)
                .and_modify(|seen| *seen = seen.and(update))
                .or_insert(update);
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.changes.is_empty()
    }

    /// When the call should go; `None` with nothing to announce.
    pub(crate) fn due(&self) -> Option<Instant> {
        let opened = self.opened.filter(|_| !self.is_empty())?;
        if let Some(retry_at) = self.retry_at {
            return Some(retry_at);
        }
        let spaced = self.last_call.map(|last| last + self.window);
        Some((opened + self.window).max(spaced.unwrap_or(opened)))
    }

    pub(crate) fn sent(&mut self, now: Instant) {
        self.changes.clear();
        self.opened = None;
        self.last_call = Some(now);
        self.retry_at = None;
        self.retry_wait = FIRST_RETRY;
    }

    /// Keeps the changes; the next try waits twice as long as the last, up to ten minutes.
    pub(crate) fn failed(&mut self, now: Instant) {
        self.last_call = Some(now);
        self.retry_at = Some(now + self.retry_wait);
        self.retry_wait = (self.retry_wait * 2).min(MAX_RETRY);
    }
}

pub(crate) struct Jellyfin {
    pub(crate) name: SinkName,
    sink: JellyfinSink,
    pub(crate) http: HttpClient,
    secrets: Secrets,
}

#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct MediaUpdated {
    updates: Vec<MediaUpdate>,
}

#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct MediaUpdate {
    path: String,
    update_type: Update,
}

/// What `/System/Info` names itself; Emby, which shares the API, names itself otherwise.
const PRODUCT_NAME: &str = "Jellyfin Server";

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct SystemInfo {
    product_name: String,
}

impl Jellyfin {
    pub(crate) fn new(
        name: SinkName,
        sink: JellyfinSink,
        http: HttpClient,
        secrets: Secrets,
    ) -> Self {
        Self {
            name,
            sink,
            http,
            secrets,
        }
    }

    /// `POST /Library/Media/Updated` with the folders, so Jellyfin rescans those alone;
    /// past `MAX_FOLDERS`, `POST /Library/Refresh`.
    pub(crate) async fn announce(
        &self,
        changes: &BTreeMap<PathBuf, Update>,
    ) -> Result<(), SinkError> {
        if changes.len() > MAX_FOLDERS {
            return self.post("/Library/Refresh", None).await;
        }
        let updates = changes
            .iter()
            .map(|(folder, update)| MediaUpdate {
                path: map_path(&self.sink.path_mappings, folder)
                    .to_string_lossy()
                    .into_owned(),
                update_type: *update,
            })
            .collect();
        let body = serde_json::to_vec(&MediaUpdated { updates })?;
        self.post("/Library/Media/Updated", Some(body)).await
    }

    /// One `GET /System/Info` with the key, for a Test; `None` while the key's Secret is unset.
    pub(crate) async fn reach(&self) -> Option<Reached> {
        // `request` fails only on an unset key.
        let Ok(request) = self.request(Method::GET, "/System/Info") else {
            return None;
        };
        let Ok(response) = self.http.send(request).await else {
            return Some(Reached::Down);
        };
        let status = response.status();
        if refuses_the_key(status) {
            return Some(Reached::Refused);
        }
        if !status.is_success() {
            return Some(Reached::Down);
        }
        let Ok(body) = read_body(response, MAX_BODY_BYTES).await else {
            return Some(Reached::Down);
        };
        Some(match serde_json::from_slice::<SystemInfo>(&body) {
            Ok(info) if info.product_name == PRODUCT_NAME => Reached::Ready,
            _ => Reached::WrongApp,
        })
    }

    pub(crate) fn request(
        &self,
        method: Method,
        path: &str,
    ) -> Result<reqwest::RequestBuilder, SinkError> {
        let url = format!("{}{path}", self.sink.url.trim_end_matches('/'));
        let api_key = secret(&self.secrets, &self.name, &self.sink.api_key)?;
        Ok(self.http.request(method, &url).header(
            AUTHORIZATION,
            format!("MediaBrowser Token=\"{}\"", api_key.expose()),
        ))
    }

    async fn post(&self, path: &str, body: Option<Vec<u8>>) -> Result<(), SinkError> {
        let mut request = self.request(Method::POST, path)?;
        if let Some(body) = body {
            request = request
                .header(reqwest::header::CONTENT_TYPE, "application/json")
                .body(body);
        }
        let response = self.http.send(request).await?;
        let status = response.status();
        if !status.is_success() {
            return Err(SinkError::Status(status));
        }
        Ok(())
    }
}

/// Reads the event log from `cursor`, batches what changed, announces it, and saves the
/// cursor only once Jellyfin took it. A failure keeps the batch and tries again later.
pub(crate) async fn run(
    store: Store,
    bus: EventBus,
    name: SinkName,
    jellyfin: Jellyfin,
    cursor: Option<EventId>,
) {
    let mut batch = Batch::new(WINDOW);
    let mut read = cursor;
    let mut wake = bus.subscribe();
    loop {
        wake = wake.resubscribe();
        let events = match store
            .call({
                let read = read.clone();
                move |connection| event_log::after(connection, read.as_ref(), BATCH)
            })
            .await
        {
            Ok(events) => events,
            Err(error) => {
                tracing::error!(sink = %name, %error, "reading the event log");
                tokio::time::sleep(POLL).await;
                continue;
            }
        };
        let now = Instant::now();
        for event in &events {
            batch.add(now, event);
        }
        if let Some(last) = events.last() {
            read = Some(last.id.clone());
            // Nothing waits to be announced, so the cursor can move past these.
            if batch.is_empty() {
                sink_runner::save(&store, &bus, &name, &last.id, false).await;
            }
        }
        if events.len() == BATCH as usize {
            continue;
        }
        let due = batch.due();
        let announce = async {
            match due {
                Some(due) => tokio::time::sleep_until(due).await,
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            _ = wake.recv() => continue,
            () = tokio::time::sleep(POLL) => continue,
            () = announce => {}
        }
        match jellyfin.announce(&batch.changes).await {
            Ok(()) => {
                if let Some(through) = &batch.through {
                    sink_runner::save(&store, &bus, &name, through, true).await;
                }
                batch.sent(Instant::now());
            }
            Err(error) => {
                tracing::warn!(sink = %name, %error, "announcing to Jellyfin; retrying later");
                sink_runner::failing(&store, &bus, &name, error.to_string()).await;
                batch.failed(Instant::now());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use bowerbird_core::id::{JobId, TitleId};
    use bowerbird_core::title::{Kind, Title};

    use super::*;

    /// #2200: the Add form reads in the order it is filled in, `url` first.
    #[test]
    fn its_keys_read_url_first() {
        let schema = schemars::schema_for!(JellyfinSink).to_value();
        let definitions = schema["$defs"].as_object().cloned().unwrap_or_default();
        let fields = bowerbird_settings::fields_of(&schema, &definitions, "", None);
        let keys = |fields: &[bowerbird_settings::Field]| -> Vec<String> {
            fields.iter().map(|field| field.key.clone()).collect()
        };
        assert_eq!(
            keys(&fields),
            ["url", "api_key", "sync_watch_data", "path_mappings"]
        );
        let mapping = fields[3].item.as_ref().unwrap();
        assert_eq!(keys(&mapping.fields), ["local", "jellyfin"]);
    }

    /// #2436: a refused path names the example its empty field shows.
    #[test]
    fn a_refused_path_names_the_example_its_field_shows() {
        let schema = schemars::schema_for!(JellyfinSink).to_value();
        let definitions = schema["$defs"].as_object().cloned().unwrap_or_default();
        let fields = bowerbird_settings::fields_of(&schema, &definitions, "", None);
        let mapping = fields.iter().find(|f| f.key == "path_mappings").unwrap();
        let mapping = mapping.item.as_ref().unwrap();
        assert_eq!(mapping.fields.len(), 2);
        let sink: JellyfinSink = serde_json::from_value(serde_json::json!({
            "url": "http://jellyfin:8096",
            "api_key": "jellyfin",
            "path_mappings": [{"local": "films", "jellyfin": "films"}],
        }))
        .unwrap();
        let errors = sink.validate();
        for field in &mapping.fields {
            let example = field.example.as_deref().unwrap();
            let refusal = errors
                .iter()
                .find(|error| error.field == format!("path_mappings.0.{}", field.key))
                .unwrap();
            assert_eq!(refusal.message, format!("an absolute path, like {example}"));
        }
    }

    fn title() -> Title {
        Title {
            id: TitleId::generate(),
            kind: Kind::Film,
            name: "Dune".into(),
            year: Some(2021),
            ids: Default::default(),
            poster: None,
            aliases: Vec::new(),
            profile_id: None,
            locked: false,
            removed: false,
            needs_pick: false,
            tags: Vec::new(),
            show_type: None,
            status: None,
            namesakes: None,
            genre: None,
            rating: None,
            language_names: Vec::new(),
        }
    }

    fn placed(files: &[&str]) -> LoggedEvent {
        LoggedEvent {
            id: EventId::generate(),
            happened_at: "2026-12-12T00:00:00Z".into(),
            event: Event::ReleasePlaced {
                job_id: JobId::generate(),
                title: title(),
                want_id: None,
                parts: Vec::new(),
                release_id: bowerbird_core::id::ReleaseId::of(
                    &bowerbird_core::id::IndexerId::new("test"),
                    "Dune.2021",
                ),
                release_name: "Dune.2021".into(),
                files: files.iter().map(PathBuf::from).collect(),
                replaced: Some(Vec::new()),
            },
        }
    }

    fn removed(files: &[&str]) -> LoggedEvent {
        LoggedEvent {
            id: EventId::generate(),
            happened_at: "2026-12-12T00:00:00Z".into(),
            event: Event::TitleRemoved {
                by: "user_a".into(),
                title: title(),
                files_deleted: true,
                files: files.iter().map(PathBuf::from).collect(),
                kept: Vec::new(),
            },
        }
    }

    #[test]
    fn a_season_pack_is_one_folder() {
        let pack: Vec<String> = (1..=10)
            .map(|n| format!("/shows/Show (2020)/Season 01/Show (2020) - S01E{n:02}.mkv"))
            .collect();
        let pack: Vec<&str> = pack.iter().map(String::as_str).collect();
        let mut batch = Batch::new(WINDOW);
        batch.add(Instant::now(), &placed(&pack));
        assert_eq!(
            batch.changes,
            BTreeMap::from([(
                PathBuf::from("/shows/Show (2020)/Season 01"),
                Update::Created
            )])
        );
    }

    #[test]
    fn changes_within_the_window_go_in_one_call_and_calls_are_spaced() {
        let start = Instant::now();
        let mut batch = Batch::new(WINDOW);
        assert_eq!(batch.due(), None, "nothing to announce");
        batch.add(start, &placed(&["/films/Dune (2021)/Dune (2021).mkv"]));
        batch.add(
            start + Duration::from_secs(4),
            &placed(&["/films/Heat (1995)/Heat (1995).mkv"]),
        );
        assert_eq!(
            batch.due(),
            Some(start + WINDOW),
            "the window opens at the first"
        );
        assert_eq!(batch.changes.len(), 2);

        let sent = start + WINDOW;
        batch.sent(sent);
        assert_eq!(batch.due(), None);
        // Long after: the window decides. Soon after: the spacing from the last call does.
        batch.add(
            sent + Duration::from_secs(2),
            &placed(&["/films/Up (2009)/Up.mkv"]),
        );
        assert_eq!(batch.due(), Some(sent + Duration::from_secs(12)));
    }

    #[test]
    fn an_event_that_changes_no_files_opens_no_window() {
        let mut batch = Batch::new(WINDOW);
        batch.add(Instant::now(), &removed(&[]));
        assert!(batch.is_empty());
        assert_eq!(batch.due(), None);
        assert!(batch.through.is_some(), "the cursor may still move past it");
    }

    #[test]
    fn a_folder_placed_into_and_deleted_from_is_modified() {
        let mut batch = Batch::new(WINDOW);
        let now = Instant::now();
        batch.add(now, &placed(&["/films/Dune (2021)/new.mkv"]));
        batch.add(now, &removed(&["/films/Dune (2021)/old.mkv"]));
        assert_eq!(
            batch.changes[Path::new("/films/Dune (2021)")],
            Update::Modified
        );
    }

    #[test]
    fn a_failure_keeps_the_changes_and_waits_longer_each_time() {
        let start = Instant::now();
        let mut batch = Batch::new(WINDOW);
        batch.add(start, &placed(&["/films/Dune (2021)/Dune.mkv"]));
        batch.failed(start);
        assert_eq!(batch.due(), Some(start + FIRST_RETRY));
        let second = start + FIRST_RETRY;
        batch.failed(second);
        assert_eq!(batch.due(), Some(second + FIRST_RETRY * 2));
        assert_eq!(batch.changes.len(), 1, "kept for the retry");
        let mut at = second;
        for _ in 0..20 {
            batch.failed(at);
            at += MAX_RETRY;
        }
        assert!(batch.due().unwrap() - at <= MAX_RETRY, "capped");
        batch.sent(at);
        assert!(batch.is_empty());
        batch.add(at, &placed(&["/films/Heat (1995)/Heat.mkv"]));
        batch.failed(at);
        assert_eq!(
            batch.due(),
            Some(at + FIRST_RETRY),
            "a success resets the wait"
        );
    }

    #[test]
    fn path_mappings_first_match_wins() {
        let mappings = vec![
            PathMapping {
                local: "/pool/films".into(),
                jellyfin: "/media/movies".into(),
            },
            PathMapping {
                local: "/pool".into(),
                jellyfin: "/data".into(),
            },
        ];
        let map = |p: &str| map_path(&mappings, Path::new(p));
        assert_eq!(
            map("/pool/films/Dune (2021)"),
            Path::new("/media/movies/Dune (2021)")
        );
        assert_eq!(
            map("/pool/shows/Severance"),
            Path::new("/data/shows/Severance")
        );
        assert_eq!(map("/pool/films"), Path::new("/media/movies"));
        // A prefix by characters but not by components is not a match.
        assert_eq!(map("/poolside/x"), Path::new("/poolside/x"));
    }
}
