//! A Download followed from add to completion against a fake qBittorrent that serves the
//! answers in `tests/fixtures/qbittorrent` (README there) and enforces its session cookie.
//! It answers login and add as 5.0 and 5.1 do, or as 5.2 on do.
#![allow(
    clippy::unwrap_used,
    reason = "the fake's handlers and setup are test code outside #[test] functions"
)]

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::body::Bytes;
use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use bowerbird_core::id::{IndexerId, ReleaseId};
use bowerbird_core::plugin::{
    ClientDownloadId, ClientState, DownloadClient, DownloadState, FetchedLink, RemoveFiles,
    TorrentFile,
};
use bowerbird_core::words::UNAUTHORIZED;
use bowerbird_core::{DownloadLink, ErrorKind, ExternalIds, FilledLink, Release};
use bowerbird_download_clients::qbittorrent::{Qbittorrent, QbittorrentSettings};
use bowerbird_http::HttpClient;
use serde_json::json;

const HASH: &str = "000102030405060708090a0b0c0d0e0f10111213";
const API_KEY: &str = "qbt_made0up0made0up0made0up0made";
const BANNED: &str =
    "Your IP address has been banned after too many failed authentication attempts.";

/// Which answers to `auth/login` and `torrents/add` the fake gives.
#[derive(Debug, Clone, Copy, Default)]
enum Answers {
    /// `Ok.`/`Fails.`, 200 either way.
    #[default]
    Text,
    /// 204 or 401 on login; JSON, or 409 when nothing was added. Takes [`API_KEY`].
    Json,
    /// As `Json`, but a refused key gets 401, as Web API 2.17 documents.
    Json217,
}

#[derive(Default)]
struct Fake {
    answers: Answers,
    /// The live session; `None` after a "restart".
    session: Option<String>,
    logins: usize,
    /// API calls sent with an `Authorization` header.
    keyed: usize,
    banned: bool,
    added: Vec<Bytes>,
    deleted: Vec<String>,
    completed: bool,
    /// The category the torrent is already held in, before Bowerbird adds it.
    held_in: Option<&'static str>,
    /// Every torrent file is refused as unreadable.
    unreadable: bool,
    /// Adds nothing and does not hold the torrent.
    refuses: bool,
    /// 5.2 on: answers an add 202 with `pending_count` 1.
    pending: bool,
    /// `torrents/info` calls that still leave out an added torrent.
    unlisted_for: usize,
    adds: usize,
    /// What `app/webapiVersion` answers; empty is 5.3's.
    web_api: &'static str,
    /// Every post to `torrents/recheck`, `start` and `resume`, by name.
    posts: Vec<(&'static str, String)>,
    /// Every `torrents/info` and `torrents/files` call.
    infos: usize,
    files: usize,
    /// Every `torrents/trackers` call.
    trackers: usize,
    /// Asks this address for no sign-in.
    trusts: bool,
    /// The last sign-in's form.
    signed_in_with: String,
    /// Torrents are managed automatically, so a category's folder counts.
    by_category: bool,
    /// Another program's torrents, each as `torrents/info` lists it, with its file names under
    /// `files`: null fails that call.
    others: Vec<serde_json::Value>,
}

type Shared = Arc<Mutex<Fake>>;

/// `path` under `tests/fixtures/qbittorrent`, e.g. `recorded-5.3.1/torrents_info_downloading.json`.
fn fixture(path: &str) -> String {
    std::fs::read_to_string(format!(
        "{}/tests/fixtures/qbittorrent/{path}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}

fn signed_in(fake: &Shared, headers: &HeaderMap) -> bool {
    let cookie = headers.get(header::COOKIE).and_then(|v| v.to_str().ok());
    let mut fake = fake.lock().unwrap();
    if let Some(sent) = headers.get(header::AUTHORIZATION) {
        fake.keyed += 1;
        // 5.1 reads no such header.
        return !matches!(fake.answers, Answers::Text) && *sent == format!("Bearer {API_KEY}");
    }
    let session = fake.session.clone();
    fake.trusts || session.is_some() && cookie == session.as_deref()
}

fn forbidden(fake: &Shared) -> Response {
    match fake.lock().unwrap().answers {
        Answers::Json217 => StatusCode::UNAUTHORIZED.into_response(),
        _ => (StatusCode::FORBIDDEN, "Forbidden").into_response(),
    }
}

/// The Web UI's own page, sent a key.
async fn page(State(fake): State<Shared>) -> Response {
    match fake.lock().unwrap().answers {
        Answers::Text => "<html>sign in</html>".into_response(),
        Answers::Json => StatusCode::NOT_FOUND.into_response(),
        Answers::Json217 => StatusCode::UNAUTHORIZED.into_response(),
    }
}

async fn login(State(fake): State<Shared>, body: String) -> Response {
    let mut fake = fake.lock().unwrap();
    fake.logins += 1;
    fake.signed_in_with.clone_from(&body);
    if fake.banned {
        return (StatusCode::FORBIDDEN, BANNED).into_response();
    }
    if body != "username=admin&password=hunter2" {
        return match fake.answers {
            Answers::Text => "Fails.".into_response(),
            _ => (StatusCode::UNAUTHORIZED, "Unauthorized").into_response(),
        };
    }
    let session = format!("SID=session{}", fake.logins);
    let cookie = format!("{session}; HttpOnly; SameSite=Strict; path=/");
    fake.session = Some(session);
    match fake.answers {
        Answers::Text => ([(header::SET_COOKIE, cookie)], "Ok.").into_response(),
        _ => (StatusCode::NO_CONTENT, [(header::SET_COOKIE, cookie)]).into_response(),
    }
}

async fn add(State(fake): State<Shared>, headers: HeaderMap, body: Bytes) -> Response {
    if !signed_in(&fake, &headers) {
        return forbidden(&fake);
    }
    let mut fake = fake.lock().unwrap();
    fake.adds += 1;
    if fake.unreadable {
        let said = "Error: 'upload.torrent' is not a valid torrent file.";
        return (StatusCode::UNSUPPORTED_MEDIA_TYPE, said).into_response();
    }
    let added = fake.held_in.is_none() && !fake.refuses;
    if added {
        fake.added.push(body);
    }
    match (fake.answers, added) {
        (Answers::Text, true) => "Ok.".into_response(),
        (Answers::Text, false) => "Fails.".into_response(),
        (_, true) if fake.pending => (
            StatusCode::ACCEPTED,
            axum::Json(json!({
                "success_count": 0, "failure_count": 0, "pending_count": 1,
                "added_torrent_ids": [],
            })),
        )
            .into_response(),
        (_, true) => axum::Json(json!({
            "success_count": 1, "failure_count": 0, "pending_count": 0,
            "added_torrent_ids": [HASH],
        }))
        .into_response(),
        (_, false) => (StatusCode::CONFLICT, "Conflict").into_response(),
    }
}

async fn info(
    State(fake): State<Shared>,
    headers: HeaderMap,
    Query(query): Query<Vec<(String, String)>>,
) -> Response {
    if !signed_in(&fake, &headers) {
        return forbidden(&fake);
    }
    let mut fake = fake.lock().unwrap();
    fake.infos += 1;
    if query.is_empty() {
        let seeding = fixture("hand-written/torrents_info_seeding.json");
        let mut all: Vec<serde_json::Value> = serde_json::from_str(&seeding).unwrap();
        all.extend(fake.others.clone());
        return axum::Json(all).into_response();
    }
    let asked = |key: &str, value: &str| {
        query
            .iter()
            .any(|(k, v)| k == key && v.split('|').any(|one| one == value))
    };
    if asked("filter", "completed") && !fake.completed {
        return "[]".into_response();
    }
    if !asked("hashes", HASH) && !asked("category", "bowerbird") && !asked("filter", "completed") {
        return "[]".into_response();
    }
    if fake.refuses {
        return "[]".into_response();
    }
    if fake.unlisted_for > 0 {
        fake.unlisted_for -= 1;
        return "[]".into_response();
    }
    if let Some(category) = fake.held_in {
        return downloading(category).into_response();
    }
    match fake.completed {
        true => fixture("hand-written/torrents_info_seeding.json"),
        false => downloading("bowerbird"),
    }
    .into_response()
}

/// A real downloading torrent, recorded, as [`HASH`] in `category`.
fn downloading(category: &str) -> String {
    let mut torrents: Vec<serde_json::Value> =
        serde_json::from_str(&fixture("recorded-5.3.1/torrents_info_downloading.json")).unwrap();
    torrents[0]["hash"] = json!(HASH);
    torrents[0]["category"] = json!(category);
    json!(torrents).to_string()
}

async fn files(
    State(fake): State<Shared>,
    headers: HeaderMap,
    Query(query): Query<Vec<(String, String)>>,
) -> Response {
    if !signed_in(&fake, &headers) {
        return forbidden(&fake);
    }
    let mut fake = fake.lock().unwrap();
    fake.files += 1;
    let other = (fake.others.iter()).find(|other| query.iter().any(|(_, v)| other["hash"] == **v));
    if let Some(other) = other {
        let Some(names) = other["files"].as_array() else {
            return StatusCode::INTERNAL_SERVER_ERROR.into_response();
        };
        let files: Vec<_> = (names.iter())
            .map(|name| json!({"name": name, "size": 1}))
            .collect();
        return axum::Json(files).into_response();
    }
    fixture("hand-written/torrents_files.json").into_response()
}

/// [`HASH`]'s one Tracker cannot be reached; any other hash is unknown.
async fn trackers(
    State(fake): State<Shared>,
    headers: HeaderMap,
    Query(query): Query<Vec<(String, String)>>,
) -> Response {
    if !signed_in(&fake, &headers) {
        return forbidden(&fake);
    }
    fake.lock().unwrap().trackers += 1;
    if !query.iter().any(|(k, v)| k == "hash" && v == HASH) {
        return (StatusCode::NOT_FOUND, "Not Found").into_response();
    }
    fixture("hand-written/torrents_trackers_unreachable.json").into_response()
}

async fn delete(State(fake): State<Shared>, headers: HeaderMap, body: String) -> Response {
    if !signed_in(&fake, &headers) {
        return forbidden(&fake);
    }
    fake.lock().unwrap().deleted.push(body);
    StatusCode::OK.into_response()
}

async fn preferences(State(fake): State<Shared>, headers: HeaderMap) -> Response {
    if !signed_in(&fake, &headers) {
        return forbidden(&fake);
    }
    let by_category = fake.lock().unwrap().by_category;
    axum::Json(json!({
        "save_path": "/downloads",
        "auto_tmm_enabled": by_category,
        "use_category_paths_in_manual_mode": false,
        "use_subcategories": false,
    }))
    .into_response()
}

async fn categories(State(fake): State<Shared>, headers: HeaderMap) -> Response {
    if !signed_in(&fake, &headers) {
        return forbidden(&fake);
    }
    let folder = |name: &str, folder: &str| json!({"name": name, "savePath": folder});
    axum::Json(json!({
        "bowerbird": folder("bowerbird", "/library/downloads"),
        "radarr": folder("radarr", "/downloads/movies"),
        "relative": folder("relative", "movies"),
        "plain": folder("plain", ""),
        "windows": folder("windows", r"D:\torrents\movies"),
    }))
    .into_response()
}

async fn web_api(State(fake): State<Shared>, headers: HeaderMap) -> Response {
    if !signed_in(&fake, &headers) {
        return forbidden(&fake);
    }
    let version = fake.lock().unwrap().web_api;
    if version.is_empty() {
        "2.16.2"
    } else {
        version
    }
    .into_response()
}

async fn recheck(state: State<Shared>, headers: HeaderMap, body: String) -> Response {
    posted("recheck", state, &headers, body)
}

/// Since 5.0, [`resume`] until then.
async fn begin(state: State<Shared>, headers: HeaderMap, body: String) -> Response {
    if matches!(state.lock().unwrap().answers, Answers::Text) {
        return StatusCode::NOT_FOUND.into_response();
    }
    posted("start", state, &headers, body)
}

async fn resume(state: State<Shared>, headers: HeaderMap, body: String) -> Response {
    posted("resume", state, &headers, body)
}

fn posted(
    name: &'static str,
    State(fake): State<Shared>,
    headers: &HeaderMap,
    body: String,
) -> Response {
    if !signed_in(&fake, headers) {
        return forbidden(&fake);
    }
    fake.lock().unwrap().posts.push((name, body));
    StatusCode::OK.into_response()
}

/// A folder here the path mappings give qBittorrent.
const DOWNLOADS: &str = "/data/torrents";

/// The fake's state and a client that logs in with `password`.
async fn start_with(
    answers: Answers,
    password: &str,
) -> (Shared, Arc<Qbittorrent>, tempfile::TempDir) {
    let settings = json!({"username": "admin", "password": "qbittorrent.password"});
    start_as(answers, settings, &[("qbittorrent.password", password)]).await
}

/// As [`start_with`], signing in by `settings` and the Secret they name.
async fn start_as(
    answers: Answers,
    mut settings: serde_json::Value,
    secrets: &[(&str, &str)],
) -> (Shared, Arc<Qbittorrent>, tempfile::TempDir) {
    let fake = Shared::new(Mutex::new(Fake {
        answers,
        ..Fake::default()
    }));
    let app = Router::new()
        .route("/", get(page))
        .route("/api/v2/auth/login", post(login))
        .route("/api/v2/torrents/add", post(add))
        .route("/api/v2/torrents/info", get(info))
        .route("/api/v2/torrents/files", get(files))
        .route("/api/v2/torrents/trackers", get(trackers))
        .route("/api/v2/torrents/delete", post(delete))
        .route("/api/v2/app/preferences", get(preferences))
        .route("/api/v2/torrents/categories", get(categories))
        .route("/api/v2/app/webapiVersion", get(web_api))
        .route("/api/v2/torrents/recheck", post(recheck))
        .route("/api/v2/torrents/start", post(begin))
        .route("/api/v2/torrents/resume", post(resume))
        .with_state(fake.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await });

    let (dir, secrets) = bowerbird_secrets::testing::secrets_with(secrets);
    settings["url"] = json!(format!("{url}/"));
    settings["path_mappings"] = json!([
        {"path_in_client": "/downloads", "path_in_bowerbird": "/data/torrents"},
        {"path_in_client": "/library/downloads", "path_in_bowerbird": "/data/torrents/bowerbird"},
    ]);
    let settings: QbittorrentSettings = serde_json::from_value(settings).unwrap();
    let http = HttpClient::new().unwrap();
    let client = Qbittorrent::new(settings, http, secrets).unwrap().unwrap();
    (fake, Arc::new(client), dir)
}

async fn start(answers: Answers) -> (Shared, Arc<Qbittorrent>, tempfile::TempDir) {
    start_with(answers, "hunter2").await
}

fn fetched(magnet: &str) -> FetchedLink {
    FetchedLink::Magnet(FilledLink::received(magnet))
}

fn release(link: String) -> Release {
    Release {
        id: ReleaseId::of(
            &IndexerId::new("test"),
            "Big.Buck.Bunny.2008.1080p.BluRay.x264-GRP",
        ),
        indexer_id: IndexerId::new("test"),
        name: "Big.Buck.Bunny.2008.1080p.BluRay.x264-GRP".into(),
        link: DownloadLink::marked(&link, &bowerbird_core::Access::default()),
        bytes: Some(1_500_000_000),
        seeders: Some(4),
        peers: Some(7),
        published_at: None,
        ids: ExternalIds::default(),
        info_url: None,
        info_hash: None,
        category_language: None,
        added_dub: None,
        category: None,
        site_id: None,
    }
}

async fn a_magnet_is_added_and_followed_to_completion(answers: Answers) {
    let (fake, client, _secrets) = start(answers).await;
    let download_client: Arc<dyn DownloadClient> = client.clone();

    let magnet = "magnet:?xt=urn:btih:AAAQEAYEAUDAOCAJBIFQYDIOB4IBCEQT&dn=bunny".to_owned();
    let folder = Path::new("/data/torrents/shows");
    let id = download_client
        .add(&release(magnet.clone()), fetched(&magnet), folder)
        .await
        .unwrap();
    assert_eq!(id, ClientDownloadId::new(HASH), "the magnet's hash");
    {
        let fake = fake.lock().unwrap();
        let body = String::from_utf8_lossy(&fake.added[0]);
        assert!(body.contains(&magnet), "the magnet goes in `urls`: {body}");
        assert!(body.contains("bowerbird"), "the category is sent: {body}");
        for sent in ["savepath", "/downloads/shows", "autoTMM"] {
            assert!(body.contains(sent), "its folder is sent ({sent}): {body}");
        }
    }

    let ids = [id.clone()];
    let status = download_client.downloads(&ids).await.unwrap().remove(0);
    assert_eq!(status.state, DownloadState::Downloading, "{answers:?}");
    assert!(
        (status.progress - 0.035_319).abs() < 1e-6,
        "{}",
        status.progress
    );
    assert_eq!(fake.lock().unwrap().files, 0, "files wait for completion");

    // qBittorrent restarts and forgets the session: the client logs in again.
    {
        let mut fake = fake.lock().unwrap();
        fake.session = None;
        fake.completed = true;
    }
    let status = download_client.downloads(&ids).await.unwrap().remove(0);
    assert_eq!(status.state, DownloadState::Completed, "{answers:?}");
    assert_eq!(status.figures.seconds_left, None, "8640000 is no estimate");
    assert_eq!(
        status.figures.bytes_done,
        Some(4_194_304_000),
        "nothing left"
    );
    assert_eq!(status.figures.ratio, Some(0.0), "nothing uploaded yet");
    let files = download_client.files(&id).await.unwrap().files;
    let name = "Night.of.the.Living.Dead.1968.1080p.BluRay.x264-EXAMPLE.mkv";
    let paths: Vec<PathBuf> = files.iter().map(|f| f.path.clone()).collect();
    assert_eq!(
        paths,
        [Path::new("/data/torrents/bowerbird").join(name)],
        "mapped to Bowerbird's paths: {answers:?}"
    );
    assert_eq!(
        files[0].bytes, 4_194_304_000,
        "the size qBittorrent reports"
    );
    assert_eq!(
        fake.lock().unwrap().logins,
        2,
        "one login, one after the restart"
    );

    download_client
        .remove(&id, RemoveFiles::Keep)
        .await
        .unwrap();
    let deleted = fake.lock().unwrap().deleted.clone();
    assert_eq!(
        deleted,
        [format!("hashes={HASH}&deleteFiles=false")],
        "kept its files"
    );
}

/// qBittorrent reads each line of `urls` as a download.
#[tokio::test]
async fn a_magnet_with_a_line_break_is_never_sent() {
    let (fake, client, _secrets) = start(Answers::Json).await;
    let magnet = format!("magnet:?xt=urn:btih:{HASH}&dn=a\nb");
    let error = client
        .add(
            &release(magnet.clone()),
            fetched(&magnet),
            Path::new(DOWNLOADS),
        )
        .await
        .unwrap_err();
    assert_eq!(error.kind, ErrorKind::InvalidInput, "{error:?}");
    assert!(fake.lock().unwrap().added.is_empty());
}

#[tokio::test]
async fn a_magnet_is_followed_to_completion_on_5_0_and_5_3() {
    for answers in [Answers::Text, Answers::Json] {
        a_magnet_is_added_and_followed_to_completion(answers).await;
    }
}

#[tokio::test]
async fn a_torrent_file_is_hashed_and_uploaded() {
    let (fake, client, _secrets) = start(Answers::Text).await;
    let mut info = b"d6:lengthi12e4:name5:a.mkv12:piece lengthi16384e6:pieces20:".to_vec();
    info.extend_from_slice(&[0; 20]);
    info.push(b'e');
    let mut torrent = b"d4:info".to_vec();
    torrent.extend_from_slice(&info);
    torrent.push(b'e');

    let link = "http://indexer/film.torrent".to_owned();
    let fetched = FetchedLink::Torrent(TorrentFile(torrent));
    let id = client
        .add(&release(link), fetched, Path::new(DOWNLOADS))
        .await
        .unwrap();
    assert_eq!(id.as_str(), "1a3c30ac00d8304cde81bb6bdc5679b22ccfd8c8");
    let body = fake.lock().unwrap().added[0].clone();
    let uploaded = body.windows(info.len()).any(|window| window == info);
    assert!(uploaded, "the torrent file itself is uploaded");
}

#[tokio::test]
async fn an_unreadable_torrent_file_is_refused_not_retried() {
    for answers in [Answers::Text, Answers::Json] {
        let (fake, client, _secrets) = start(answers).await;
        fake.lock().unwrap().unreadable = true;
        let mut torrent = b"d4:infod6:lengthi1e4:name1:a12:piece lengthi16384e6:pieces20:".to_vec();
        torrent.extend_from_slice(&[0; 20]);
        torrent.extend_from_slice(b"ee");
        let fetched = FetchedLink::Torrent(TorrentFile(torrent));
        let error = client
            .add(
                &release("http://indexer/a.torrent".into()),
                fetched,
                Path::new(DOWNLOADS),
            )
            .await
            .unwrap_err();
        assert_eq!(
            error.kind,
            ErrorKind::InvalidInput,
            "{answers:?}: {error:?}"
        );
    }
}

/// qBittorrent already holds the torrent: `Fails.` before 5.2, 409 since.
#[tokio::test]
async fn a_torrent_already_held_is_claimed_only_in_the_category() {
    for answers in [Answers::Text, Answers::Json] {
        let (fake, client, _secrets) = start(answers).await;
        let magnet = format!("magnet:?xt=urn:btih:{HASH}");
        fake.lock().unwrap().held_in = Some("bowerbird");
        let id = client
            .add(
                &release(magnet.clone()),
                fetched(&magnet),
                Path::new(DOWNLOADS),
            )
            .await
            .unwrap();
        assert_eq!(id.as_str(), HASH, "{answers:?}: ours, so claimed");

        fake.lock().unwrap().held_in = Some("manual");
        let error = client
            .add(
                &release(magnet.clone()),
                fetched(&magnet),
                Path::new(DOWNLOADS),
            )
            .await
            .unwrap_err();
        assert_eq!(error.kind, ErrorKind::Conflict, "{answers:?}: {error:?}");
        let id = ClientDownloadId::new(HASH);
        let error = client.remove(&id, RemoveFiles::Delete).await.unwrap_err();
        assert_eq!(error.kind, ErrorKind::Conflict, "{error:?}");
        assert!(fake.lock().unwrap().deleted.is_empty(), "left alone");
    }
}

/// Another torrent's data goes with a removal that deletes a file it uses.
#[tokio::test]
async fn another_torrent_over_the_same_file_is_found() {
    let (fake, client, _secrets) = start(Answers::Json).await;
    let id = ClientDownloadId::new(HASH);
    let film = "Night.of.the.Living.Dead.1968.1080p.BluRay.x264-EXAMPLE.mkv";
    let other = |save: &str, content: &str, files: serde_json::Value| {
        json!({
            "hash": "aa", "category": "films", "progress": 1, "save_path": save,
            "download_path": "", "content_path": content, "files": files,
        })
    };
    let ours = "/library/downloads";
    let alone = other(ours, &format!("{ours}/{film}"), json!([film]));
    let with = |more: serde_json::Value| {
        let mut torrent = alone.clone();
        (torrent.as_object_mut().unwrap()).extend(more.as_object().unwrap().clone());
        torrent
    };
    // Each with how many torrents' files are asked for: ours, and one that can have the file.
    for (case, torrent, shared, asked) in [
        ("the same file", alone.clone(), Some(true), 2),
        (
            "one file of several, from before `content_path`",
            other(ours, "", json!(["b.mkv", film])),
            Some(true),
            2,
        ),
        (
            "the folder under its other path",
            other(
                "/downloads/bowerbird",
                &format!("/downloads/bowerbird/{film}"),
                json!([film]),
            ),
            Some(true),
            2,
        ),
        (
            "finished, and checked again",
            with(json!({"progress": 0, "download_path": "/incomplete"})),
            Some(true),
            2,
        ),
        (
            "unfinished, elsewhere until it is done",
            with(json!({
                "progress": 0.5, "save_path": "/tv", "download_path": ours,
                "content_path": format!("{ours}/{film}.!qB"),
            })),
            Some(true),
            2,
        ),
        (
            "the same name in another folder",
            other("/tv", &format!("/tv/{film}"), json!([film])),
            Some(false),
            1,
        ),
        (
            "another file in the same folder",
            other(ours, "", json!(["b.mkv"])),
            Some(false),
            2,
        ),
        ("no answer", with(json!({"files": null})), None, 2),
    ] {
        {
            let mut fake = fake.lock().unwrap();
            fake.others = vec![torrent];
            fake.files = 0;
        }
        let found = client.shares_files(&id).await.ok();
        assert_eq!(found, shared, "{case}");
        assert_eq!(fake.lock().unwrap().files, asked, "{case}");
    }
    fake.lock().unwrap().others.clear();
    assert!(!client.shares_files(&id).await.unwrap(), "no other torrent");
}

/// `Fails.` before 5.2, 409 since, and qBittorrent does not hold it either: qBittorrent's
/// fault, not the Release's, since a file it cannot read is a 415.
#[tokio::test]
async fn a_torrent_added_nowhere_is_the_clients_error() {
    for answers in [Answers::Text, Answers::Json] {
        let (fake, client, _secrets) = start(answers).await;
        fake.lock().unwrap().refuses = true;
        let magnet = format!("magnet:?xt=urn:btih:{HASH}");
        let error = client
            .add(
                &release(magnet.clone()),
                fetched(&magnet),
                Path::new(DOWNLOADS),
            )
            .await
            .unwrap_err();
        assert_eq!(error.kind, ErrorKind::Unavailable, "{answers:?}: {error:?}");
        assert_eq!(ClientState::of(&error), ClientState::Error, "{answers:?}");
        assert_eq!(fake.lock().unwrap().adds, 1, "{answers:?}");
    }
}

/// Read as nothing added, the lookup would find no torrent yet and refuse it.
#[tokio::test]
async fn a_pending_add_on_5_3_is_added() {
    let (fake, client, _secrets) = start(Answers::Json).await;
    {
        let mut fake = fake.lock().unwrap();
        fake.pending = true;
        fake.unlisted_for = 2;
    }
    let magnet = format!("magnet:?xt=urn:btih:{HASH}");
    let id = client
        .add(
            &release(magnet.clone()),
            fetched(&magnet),
            Path::new(DOWNLOADS),
        )
        .await
        .unwrap();
    assert_eq!(id.as_str(), HASH);
}

/// qBittorrent answers the add before it lists the torrent.
#[tokio::test]
async fn an_added_torrent_is_listed_before_add_returns() {
    for answers in [Answers::Text, Answers::Json] {
        let (fake, client, _secrets) = start(answers).await;
        fake.lock().unwrap().unlisted_for = 3;
        let magnet = format!("magnet:?xt=urn:btih:{HASH}");
        let id = client
            .add(
                &release(magnet.clone()),
                fetched(&magnet),
                Path::new(DOWNLOADS),
            )
            .await
            .unwrap();
        assert_eq!(fake.lock().unwrap().unlisted_for, 0, "{answers:?}");
        let status = client.downloads(&[id]).await.unwrap().remove(0);
        assert_eq!(status.state, DownloadState::Downloading, "{answers:?}");
    }
}

/// A wrong password is tried once, not at every poll, so qBittorrent never bans Bowerbird
/// for it.
#[tokio::test]
async fn a_refused_password_is_tried_once() {
    for answers in [Answers::Text, Answers::Json] {
        let (fake, client, _secrets) = start_with(answers, "wrong").await;
        let id = ClientDownloadId::new(HASH);
        for _ in 0..3 {
            let error = client
                .downloads(std::slice::from_ref(&id))
                .await
                .unwrap_err();
            assert_eq!(error.kind, ErrorKind::Unavailable, "{error:?}");
            assert_eq!(ClientState::of(&error), ClientState::Refused, "{answers:?}");
            assert_eq!(error.message, UNAUTHORIZED, "{answers:?}");
        }
        assert_eq!(fake.lock().unwrap().logins, 1, "{answers:?}");
    }
}

async fn start_with_key(
    answers: Answers,
    key: &str,
) -> (Shared, Arc<Qbittorrent>, tempfile::TempDir) {
    let settings = json!({"api_key": "qbittorrent.api_key"});
    start_as(answers, settings, &[("qbittorrent.api_key", key)]).await
}

#[tokio::test]
async fn an_api_key_goes_with_every_call_and_nothing_signs_in() {
    let (fake, client, _secrets) = start_with_key(Answers::Json, API_KEY).await;
    fake.lock().unwrap().by_category = true;
    let magnet = format!("magnet:?xt=urn:btih:{HASH}");
    let id = client
        .add(
            &release(magnet.clone()),
            fetched(&magnet),
            Path::new(DOWNLOADS),
        )
        .await
        .unwrap();
    client.list().await.unwrap();
    client.files(&id).await.unwrap();
    client.why_stuck(&id).await.unwrap();
    client.default_folder().await.unwrap();
    client.remove(&id, RemoveFiles::Keep).await.unwrap();
    let fake = fake.lock().unwrap();
    assert_eq!(fake.logins, 0);
    assert!(fake.keyed >= 8, "{}", fake.keyed);
    assert_eq!((fake.adds, fake.files, fake.trackers), (1, 1, 1));
    assert_eq!(fake.deleted.len(), 1);
}

/// The key first, then what there is of a user name and password, then nothing. Half a pair is
/// sent as it is, and qBittorrent refuses it.
#[tokio::test]
async fn a_key_goes_before_a_user_name_and_password_and_those_before_nothing() {
    let all = json!({
        "username": "admin", "password": "qbittorrent.password", "api_key": "qbittorrent.api_key",
    });
    for (names, sent, works) in [
        (&["username", "password", "api_key"][..], None, true),
        (
            &["username", "password"],
            Some("username=admin&password=hunter2"),
            true,
        ),
        (&["username"], Some("username=admin&password="), false),
        (&["password"], Some("username=&password=hunter2"), false),
        (&[], None, false),
    ] {
        let mut settings = all.clone();
        let settings_map = settings.as_object_mut().unwrap();
        settings_map.retain(|key, _| names.contains(&key.as_str()));
        let secrets = [
            ("qbittorrent.password", "hunter2"),
            ("qbittorrent.api_key", API_KEY),
        ];
        let (fake, client, _secrets) = start_as(Answers::Json, settings, &secrets).await;
        let listed = client.list().await;
        assert_eq!(listed.is_ok(), works, "{names:?}: {listed:?}");
        if let Err(error) = listed {
            assert_eq!(ClientState::of(&error), ClientState::Refused, "{names:?}");
            assert_eq!(error.message, UNAUTHORIZED, "{names:?}");
        }
        let fake = fake.lock().unwrap();
        assert_eq!(fake.logins, usize::from(sent.is_some()), "{names:?}");
        assert_eq!(fake.signed_in_with, sent.unwrap_or_default(), "{names:?}");
        assert_eq!(fake.keyed > 0, names.contains(&"api_key"), "{names:?}");
    }
}

#[tokio::test]
async fn a_qbittorrent_that_trusts_the_address_needs_no_sign_in() {
    let (fake, client, _secrets) = start_as(Answers::Json, json!({}), &[]).await;
    fake.lock().unwrap().trusts = true;
    client.list().await.unwrap();
    assert_eq!(fake.lock().unwrap().logins, 0);
}

/// 5.1 answers a key as it answers no sign-in, so only its Web UI page tells it apart.
#[tokio::test]
async fn a_refused_api_key_is_told_apart_from_a_qbittorrent_too_old_for_one() {
    for (answers, key, says) in [
        (Answers::Json, "qbt_wrong", UNAUTHORIZED),
        (Answers::Json217, "qbt_wrong", UNAUTHORIZED),
        (Answers::Text, API_KEY, "5.2 or later"),
    ] {
        let (fake, client, _secrets) = start_with_key(answers, key).await;
        let error = client.list().await.unwrap_err();
        assert_eq!(error.kind, ErrorKind::Unavailable, "{error:?}");
        assert_eq!(ClientState::of(&error), ClientState::Refused, "{answers:?}");
        assert!(error.message.contains(says), "{answers:?}: {error:?}");
        assert!(!format!("{error:?}").contains(key), "{error:?}");
        assert_eq!(fake.lock().unwrap().logins, 0, "{answers:?}");
    }
}

#[tokio::test]
async fn a_banned_address_says_so() {
    let (fake, client, _secrets) = start(Answers::Json).await;
    fake.lock().unwrap().banned = true;
    let error = client
        .downloads(&[ClientDownloadId::new(HASH)])
        .await
        .unwrap_err();
    assert!(error.message.ends_with(BANNED), "{error:?}");
    assert_eq!(ClientState::of(&error), ClientState::Refused);
    assert!(error.hint.unwrap().contains("ban"));
}

#[tokio::test]
async fn an_unknown_hash_is_left_out_and_has_no_files() {
    let (_fake, client, _secrets) = start(Answers::Text).await;
    let unknown = ClientDownloadId::new("ffffffffffffffffffffffffffffffffffffffff");
    let read = client
        .downloads(std::slice::from_ref(&unknown))
        .await
        .unwrap();
    assert_eq!(read, []);
    let error = client.files(&unknown).await.unwrap_err();
    assert_eq!(error.kind, ErrorKind::NotFound);
}

/// One `torrents/info` per 100 Downloads asked about, and none for no Download:
/// qBittorrent reads an empty `hashes` as every torrent.
#[tokio::test]
async fn many_downloads_are_read_in_one_request() {
    let (fake, client, _secrets) = start(Answers::Text).await;
    let ids = |count: usize| -> Vec<ClientDownloadId> {
        (0..count)
            .map(|n| ClientDownloadId::new(format!("{n:040x}")))
            .chain([ClientDownloadId::new(HASH)])
            .collect()
    };
    let read = client.downloads(&ids(50)).await.unwrap();
    assert_eq!(read.len(), 1, "only the one it holds");
    assert_eq!(fake.lock().unwrap().infos, 1);
    assert_eq!(client.downloads(&[]).await.unwrap(), []);
    assert_eq!(fake.lock().unwrap().infos, 1, "no request for none");
    client.downloads(&ids(250)).await.unwrap();
    assert_eq!(fake.lock().unwrap().infos, 4, "251 in three");
}

/// The figures of a real downloading torrent, as recorded.
#[tokio::test]
async fn a_downloading_torrent_carries_its_figures() {
    let (_fake, client, _secrets) = start(Answers::Text).await;
    let read = client
        .downloads(&[ClientDownloadId::new(HASH)])
        .await
        .unwrap()
        .remove(0);
    let figures = read.figures;
    assert_eq!(figures.reported_state.as_deref(), Some("downloading"));
    assert_eq!(figures.bytes, Some(100_663_296));
    assert_eq!(figures.bytes_done, Some(3_555_328));
    assert_eq!(figures.bytes_per_second, Some(468_495));
    assert_eq!(figures.upload_bytes_per_second, Some(0));
    assert_eq!(figures.seconds_left, Some(527));
    assert_eq!((figures.seeders, figures.leechers), (Some(1), Some(0)));
    assert_eq!(figures.bytes_downloaded, Some(3_504_802));
    assert_eq!(figures.bytes_uploaded, Some(0));
    assert_eq!(figures.ratio, Some(0.0));
}

#[tokio::test]
async fn the_list_reads_the_category() {
    let (_fake, client, _secrets) = start(Answers::Text).await;
    let downloads = client.list().await.unwrap();
    assert_eq!(downloads.len(), 1);
    let download = &downloads[0];
    assert_eq!(download.client_download_id.as_str(), HASH);
    assert_eq!(download.name, "Bowerbird.Fixture.2026.1080p.WEB.mkv");
    assert_eq!(download.state, DownloadState::Downloading);
    assert_eq!(download.figures.bytes, Some(100_663_296));
}

/// The Tracker's own message, in one `torrents/trackers` call; the passkey in its URL stays
/// in the client.
#[tokio::test]
async fn a_stuck_download_says_its_trackers_error() {
    let (fake, client, _secrets) = start(Answers::Text).await;
    let why = client
        .why_stuck(&ClientDownloadId::new(HASH))
        .await
        .unwrap();
    assert_eq!(why.as_deref(), Some("Tracker: Host is unreachable"));
    assert_eq!(fake.lock().unwrap().trackers, 1);
    let gone = ClientDownloadId::new("ffffffffffffffffffffffffffffffffffffffff");
    assert_eq!(
        client.why_stuck(&gone).await.unwrap(),
        None,
        "removed since the poll"
    );
}

/// The folder qBittorrent saves a new torrent in, through the path mappings.
#[tokio::test]
async fn qbittorrent_says_its_default_folder() {
    let (fake, client, _secrets) = start(Answers::Json).await;
    let folder = client.default_folder().await.unwrap();
    assert_eq!(folder, Some(PathBuf::from("/data/torrents")));
    fake.lock().unwrap().by_category = true;
    let folder = client.default_folder().await.unwrap();
    assert_eq!(folder, Some(PathBuf::from("/data/torrents/bowerbird")));
}

/// The folder another program's category has, through the path mappings.
#[tokio::test]
async fn the_folder_of_another_programs_category_is_read() {
    let (fake, client, _secrets) = start(Answers::Json).await;
    for (category, by_category, folder) in [
        ("radarr", false, Some("/data/torrents/movies")),
        ("relative", false, Some("/data/torrents/movies")),
        ("plain", false, Some("/data/torrents")),
        ("plain", true, Some("/data/torrents/plain")),
        ("gone", false, None),
    ] {
        fake.lock().unwrap().by_category = by_category;
        let read = client.category_folder(category).await.unwrap();
        assert_eq!(read, folder.map(PathBuf::from), "{category}");
    }
    let error = client.category_folder("windows").await.unwrap_err();
    assert_eq!(error.kind, ErrorKind::InvalidInput, "no folder here");
}

/// A folder qBittorrent has no path for holds the Release back, and refuses it nowhere.
#[tokio::test]
async fn a_folder_no_mapping_gives_qbittorrent_adds_nothing() {
    let (fake, client, _secrets) = start(Answers::Json).await;
    let magnet = format!("magnet:?xt=urn:btih:{HASH}");
    let folder = Path::new("/downloads/films");
    let error = client
        .add(&release(magnet.clone()), fetched(&magnet), folder)
        .await
        .unwrap_err();
    assert_eq!(error.kind, ErrorKind::Unavailable, "{error:?}");
    assert_eq!(fake.lock().unwrap().adds, 0);
}

/// Stopped, checked, and never moved to a download path: `stopped` was `paused` before 5.0, and
/// `start` was `resume`. One that cannot turn the download path off is sent nothing.
#[tokio::test]
async fn a_torrent_goes_over_files_stopped_and_checked() {
    let mut torrent = b"d4:infod6:lengthi1e4:name1:a12:piece lengthi16384e6:pieces20:".to_vec();
    torrent.extend_from_slice(&[0; 20]);
    torrent.extend_from_slice(b"ee");
    let torrent = TorrentFile(torrent);
    let release = release("http://indexer/a.torrent".into());
    let folder = Path::new(DOWNLOADS);
    for (answers, starts) in [(Answers::Json, "start"), (Answers::Text, "resume")] {
        let (fake, client, _secrets) = start(answers).await;
        let added = client.add_over_files(&release, &torrent, folder).await;
        // The fake lists only its own torrent, so the add ends as one qBittorrent does not list.
        assert_eq!(
            added.unwrap_err().kind,
            ErrorKind::Unavailable,
            "{answers:?}"
        );
        let form = String::from_utf8_lossy(&fake.lock().unwrap().added[0]).into_owned();
        for (key, value) in [
            ("stopped", "true"),
            ("paused", "true"),
            ("useDownloadPath", "false"),
            ("contentLayout", "Original"),
            ("savepath", "/downloads"),
            ("category", "bowerbird"),
        ] {
            let field = format!("name=\"{key}\"\r\n\r\n{value}\r\n");
            assert!(form.contains(&field), "{answers:?}: {key}: {form}");
        }

        client.start(&ClientDownloadId::new(HASH)).await.unwrap();
        let posts = fake.lock().unwrap().posts.clone();
        assert_eq!(posts, [(starts, format!("hashes={HASH}"))], "{answers:?}");
        (client.check_again(&ClientDownloadId::new(HASH)).await).unwrap();
        let posts = fake.lock().unwrap().posts.clone();
        assert_eq!(posts[1], ("recheck", format!("hashes={HASH}")));
    }

    let (fake, client, _secrets) = start(Answers::Text).await;
    fake.lock().unwrap().web_api = "2.8.3";
    let refused = client.add_over_files(&release, &torrent, folder).await;
    assert_eq!(refused.unwrap_err().kind, ErrorKind::InvalidInput);
    assert_eq!(fake.lock().unwrap().adds, 0);
}
