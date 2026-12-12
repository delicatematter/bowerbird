//! A Download followed from add to completion against a fake qBittorrent that serves
//! recorded responses and enforces its session cookie.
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
use bowerbird_core::plugin::{ClientDownloadId, DownloadClient, DownloadState, RemoveFiles};
use bowerbird_core::{
    CallContext, Caller, DownloadLink, ErrorKind, ExternalIds, Registry, Release,
};
use bowerbird_http::{HttpClient, HttpSettings};
use bowerbird_qbittorrent::{Qbittorrent, QbittorrentSettings};
use serde_json::{Value, json};

const HASH: &str = "000102030405060708090a0b0c0d0e0f10111213";

#[derive(Default)]
struct Fake {
    /// The live session; `None` after a "restart".
    session: Option<String>,
    logins: usize,
    added: Vec<Bytes>,
    deleted: Vec<String>,
    completed: bool,
    /// The user already holds the torrent under their own category.
    foreign: bool,
}

type Shared = Arc<Mutex<Fake>>;

fn fixture(name: &str) -> String {
    std::fs::read_to_string(format!(
        "{}/tests/fixtures/{name}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}

fn signed_in(fake: &Shared, headers: &HeaderMap) -> bool {
    let cookie = headers.get(header::COOKIE).and_then(|v| v.to_str().ok());
    let session = fake.lock().unwrap().session.clone();
    session.is_some() && cookie == session.as_deref()
}

async fn login(State(fake): State<Shared>, body: String) -> Response {
    if body != "username=admin&password=hunter2" {
        return "Fails.".into_response();
    }
    let mut fake = fake.lock().unwrap();
    fake.logins += 1;
    let session = format!("SID=session{}", fake.logins);
    let cookie = format!("{session}; HttpOnly; SameSite=Strict; path=/");
    fake.session = Some(session);
    ([(header::SET_COOKIE, cookie)], "Ok.").into_response()
}

async fn add(State(fake): State<Shared>, headers: HeaderMap, body: Bytes) -> Response {
    if !signed_in(&fake, &headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let mut fake = fake.lock().unwrap();
    if fake.foreign {
        return "Fails.".into_response();
    }
    fake.added.push(body);
    "Ok.".into_response()
}

async fn info(
    State(fake): State<Shared>,
    headers: HeaderMap,
    Query(query): Query<Vec<(String, String)>>,
) -> Response {
    if !signed_in(&fake, &headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let wanted = |key: &str, value: &str| query.iter().any(|(k, v)| k == key && v == value);
    if !wanted("hashes", HASH) && !wanted("category", "bowerbird") {
        return "[]".into_response();
    }
    let fake = fake.lock().unwrap();
    if fake.foreign {
        return fixture("torrents_info_downloading.json")
            .replace(r#""category": "bowerbird""#, r#""category": "manual""#)
            .into_response();
    }
    match fake.completed {
        true => fixture("torrents_info_completed.json"),
        false => fixture("torrents_info_downloading.json"),
    }
    .into_response()
}

async fn files(State(fake): State<Shared>, headers: HeaderMap) -> Response {
    if !signed_in(&fake, &headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    fixture("torrents_files.json").into_response()
}

async fn delete(State(fake): State<Shared>, headers: HeaderMap, body: String) -> Response {
    if !signed_in(&fake, &headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    fake.lock().unwrap().deleted.push(body);
    StatusCode::OK.into_response()
}

/// The fake's state and a client that logs in with the right password.
async fn start() -> (Shared, Arc<Qbittorrent>, tempfile::TempDir) {
    let fake = Shared::default();
    let app = Router::new()
        .route("/api/v2/auth/login", post(login))
        .route("/api/v2/torrents/add", post(add))
        .route("/api/v2/torrents/info", get(info))
        .route("/api/v2/torrents/files", get(files))
        .route("/api/v2/torrents/delete", post(delete))
        .with_state(fake.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await });

    let secrets = tempfile::tempdir().unwrap();
    let username = secrets.path().join("username");
    let password = secrets.path().join("password");
    std::fs::write(&username, "admin\n").unwrap();
    std::fs::write(&password, "hunter2\n").unwrap();
    let settings: QbittorrentSettings = serde_json::from_value(json!({
        "url": format!("{url}/"),
        "login": {"username": {"file": username}, "password": {"file": password}},
        "path_mappings": [{"client": "/downloads", "local": "/data/torrents"}],
    }))
    .unwrap();
    let http = HttpClient::new(&HttpSettings {
        per_host_interval_ms: 0,
        ..HttpSettings::default()
    })
    .unwrap();
    let client = Qbittorrent::new(settings, http).unwrap().unwrap();
    (fake, Arc::new(client), secrets)
}

fn release(link: String) -> Release {
    Release {
        id: ReleaseId::of(
            &IndexerId::new("test"),
            "Big.Buck.Bunny.2008.1080p.BluRay.x264-GRP",
        ),
        indexer_id: IndexerId::new("test"),
        name: "Big.Buck.Bunny.2008.1080p.BluRay.x264-GRP".into(),
        link: DownloadLink::new(link),
        bytes: Some(1_500_000_000),
        seeders: Some(4),
        peers: Some(7),
        published_at: None,
        categories: vec![2040],
        ids: ExternalIds::default(),
        info_url: None,
    }
}

#[tokio::test]
async fn a_magnet_is_added_and_followed_to_completion() {
    let (fake, client, _secrets) = start().await;
    let download_client: Arc<dyn DownloadClient> = client.clone();

    let magnet = "magnet:?xt=urn:btih:AAAQEAYEAUDAOCAJBIFQYDIOB4IBCEQT&dn=bunny".to_owned();
    let id = download_client.add(&release(magnet.clone())).await.unwrap();
    assert_eq!(id, ClientDownloadId::new(HASH));
    {
        let fake = fake.lock().unwrap();
        let body = String::from_utf8_lossy(&fake.added[0]);
        assert!(body.contains(&magnet), "the magnet goes in `urls`: {body}");
        assert!(body.contains("bowerbird"), "the category is sent: {body}");
    }

    let status = download_client.status(&id).await.unwrap();
    assert_eq!(status.state, DownloadState::Downloading);
    assert!(
        (status.progress - 0.42).abs() < f32::EPSILON,
        "{}",
        status.progress
    );

    // qBittorrent restarts and forgets the session: the client logs in again.
    {
        let mut fake = fake.lock().unwrap();
        fake.session = None;
        fake.completed = true;
    }
    let status = download_client.status(&id).await.unwrap();
    assert_eq!(status.state, DownloadState::Completed);
    let root = Path::new("/data/torrents/bowerbird/Big.Buck.Bunny.2008.1080p.BluRay.x264-GRP");
    let paths: Vec<PathBuf> = status.files.iter().map(|f| f.path.clone()).collect();
    assert_eq!(
        paths,
        [
            root.join("Big.Buck.Bunny.2008.1080p.BluRay.x264-GRP.mkv"),
            root.join("Big.Buck.Bunny.2008.1080p.BluRay.x264-GRP.nfo"),
        ]
    );
    assert_eq!(status.files[0].bytes, 1_499_000_000);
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
    assert_eq!(deleted, [format!("hashes={HASH}&deleteFiles=false")]);
}

#[tokio::test]
async fn a_torrent_url_is_fetched_hashed_and_uploaded() {
    let (fake, client, _secrets) = start().await;
    let mut info = b"d6:lengthi12e4:name5:a.mkv12:piece lengthi16384e6:pieces20:".to_vec();
    info.extend_from_slice(&[0; 20]);
    info.push(b'e');
    let mut torrent = b"d4:info".to_vec();
    torrent.extend_from_slice(&info);
    torrent.push(b'e');

    let indexer = Router::new().route("/film.torrent", get(move || async move { torrent }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let link = format!("http://{}/film.torrent", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, indexer).await });

    let id = client.add(&release(link)).await.unwrap();
    assert_eq!(id.as_str(), "1a3c30ac00d8304cde81bb6bdc5679b22ccfd8c8");
    let body = fake.lock().unwrap().added[0].clone();
    let uploaded = body.windows(info.len()).any(|window| window == info);
    assert!(uploaded, "the torrent file itself is uploaded");
}

#[tokio::test]
async fn a_link_that_redirects_to_a_magnet_adds_the_magnet() {
    let (fake, client, _secrets) = start().await;
    let magnet = format!("magnet:?xt=urn:btih:{HASH}&dn=bunny");
    let location = magnet.clone();
    let indexer = Router::new().route(
        "/download",
        get(move || async move { (StatusCode::FOUND, [(header::LOCATION, location)]) }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let link = format!(
        "http://{}/download?apikey=secret",
        listener.local_addr().unwrap()
    );
    tokio::spawn(async move { axum::serve(listener, indexer).await });

    let id = client.add(&release(link)).await.unwrap();
    assert_eq!(id, ClientDownloadId::new(HASH));
    let body = String::from_utf8_lossy(&fake.lock().unwrap().added[0]).into_owned();
    assert!(body.contains(&magnet), "the magnet goes in `urls`: {body}");
    assert!(
        !body.contains("apikey"),
        "the Indexer link stays here: {body}"
    );
}

/// A 4xx is the Release's fault and refuses it (#174), but 401 and 403 are the Indexer's
/// (#229); anything else is retried.
#[tokio::test]
async fn a_link_that_answers_4xx_refuses_the_release() {
    let (_fake, client, _secrets) = start().await;
    let indexer = Router::new().route(
        "/{status}",
        get(
            |axum::extract::Path(status): axum::extract::Path<u16>| async move {
                StatusCode::from_u16(status).unwrap()
            },
        ),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, indexer).await });

    // Five calls: the Indexer's default burst.
    for (status, kind) in [
        (404, ErrorKind::InvalidInput),
        (410, ErrorKind::InvalidInput),
        (401, ErrorKind::Forbidden),
        (403, ErrorKind::Forbidden),
        (500, ErrorKind::Unavailable),
    ] {
        let error = client
            .add(&release(format!("{base}/{status}")))
            .await
            .unwrap_err();
        assert_eq!(error.kind, kind, "{status}: {error:?}");
    }
}

#[tokio::test]
async fn a_torrent_held_outside_the_category_is_not_claimed() {
    let (fake, client, _secrets) = start().await;
    fake.lock().unwrap().foreign = true;
    let magnet = format!("magnet:?xt=urn:btih:{HASH}");
    let error = client.add(&release(magnet)).await.unwrap_err();
    assert_eq!(error.kind, ErrorKind::Conflict, "{error:?}");
    let id = ClientDownloadId::new(HASH);
    let error = client.remove(&id, RemoveFiles::Delete).await.unwrap_err();
    assert_eq!(error.kind, ErrorKind::Conflict, "{error:?}");
    assert!(fake.lock().unwrap().deleted.is_empty(), "left alone");
}

#[tokio::test]
async fn an_unknown_hash_is_not_found() {
    let (_fake, client, _secrets) = start().await;
    let error = client
        .status(&ClientDownloadId::new(
            "ffffffffffffffffffffffffffffffffffffffff",
        ))
        .await
        .unwrap_err();
    assert_eq!(error.kind, ErrorKind::NotFound);
}

#[tokio::test]
async fn qbittorrent_list_reads_the_category() {
    let (_fake, client, _secrets) = start().await;
    let mut registry = Registry::default();
    bowerbird_qbittorrent::register(&mut registry, Some(client)).unwrap();
    let context = CallContext {
        caller: Caller::Local,
    };
    let output = registry
        .call(context, "qbittorrent_list", Value::Null)
        .await
        .unwrap();
    let downloads = output["downloads"].as_array().unwrap();
    assert_eq!(downloads.len(), 1);
    assert_eq!(downloads[0]["client_download_id"], HASH);
    assert_eq!(downloads[0]["state"], "downloading");
    assert_eq!(
        downloads[0]["content_path"],
        "/data/torrents/bowerbird/Big.Buck.Bunny.2008.1080p.BluRay.x264-GRP"
    );
}
