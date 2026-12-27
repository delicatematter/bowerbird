//! The client against a fake Transmission that serves the answers in
//! `tests/fixtures/transmission` (README there), and enforces its session id and password.
#![allow(
    clippy::unwrap_used,
    reason = "the fake's handlers and setup are test code outside #[test] functions"
)]

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use bowerbird_core::plugin::{
    ClientDownloadId, ClientState, DownloadClient, DownloadState, FetchedLink, RemoveFiles,
    TorrentFile,
};
use bowerbird_core::words::UNAUTHORIZED;
use bowerbird_core::{ErrorKind, FilledLink, OperationError};
use bowerbird_http::HttpClient;
use bowerbird_indexers::transmission::{Transmission, TransmissionSettings};
use serde_json::{Value, json};

use crate::common::made_torrent::{bytes, release, torrent};

const HASH: &str = "000102030405060708090a0b0c0d0e0f10111213";
/// `tester:hunter2`.
const SIGN_IN: &str = "Basic dGVzdGVyOmh1bnRlcjI=";
/// A folder here the path mappings give Transmission.
const DOWNLOADS: &str = "/data/torrents";

struct Fake {
    session: usize,
    rpc_version: i64,
    incomplete: bool,
    /// Every call that got past the session id, and its arguments.
    calls: Vec<(String, Value)>,
    /// Requests, whatever came of them.
    requests: usize,
    /// What `torrent-add` answers.
    adds: Value,
    /// Every torrent it has, whole.
    torrents: Vec<Value>,
    /// Refuses with this status whatever is sent.
    refuses: Option<StatusCode>,
}

type Shared = Arc<Mutex<Fake>>;

fn success(arguments: &Value) -> Value {
    json!({"result": "success", "arguments": arguments})
}

/// The one torrent of a recorded `torrent-get`.
fn recorded(name: &str) -> Value {
    let text = std::fs::read_to_string(format!(
        "{}/tests/fixtures/transmission/recorded-4.1.5/{name}.json",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    let mut answer: Value = serde_json::from_str(&text).unwrap();
    answer["arguments"]["torrents"][0].take()
}

/// `torrent` with the fields of `more`.
fn with(mut torrent: Value, more: Value) -> Value {
    let Value::Object(more) = more else {
        panic!("an object")
    };
    torrent.as_object_mut().unwrap().extend(more);
    torrent
}

async fn rpc(State(fake): State<Shared>, headers: HeaderMap, Json(body): Json<Value>) -> Response {
    let mut fake = fake.lock().unwrap();
    fake.requests += 1;
    if let Some(status) = fake.refuses {
        return status.into_response();
    }
    if headers
        .get(header::AUTHORIZATION)
        .is_none_or(|sent| sent != SIGN_IN)
    {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let session = format!("session{}", fake.session);
    if headers
        .get("X-Transmission-Session-Id")
        .is_none_or(|sent| *sent != session)
    {
        return (
            StatusCode::CONFLICT,
            [("X-Transmission-Session-Id", session)],
        )
            .into_response();
    }
    let method = body["method"].as_str().unwrap().to_owned();
    let arguments = body["arguments"].clone();
    let answer = match method.as_str() {
        "session-get" => success(&json!({
            "rpc-version": fake.rpc_version,
            "download-dir": "/downloads",
            "incomplete-dir": "/downloads/incomplete",
            "incomplete-dir-enabled": fake.incomplete,
        })),
        "torrent-add" => fake.adds.clone(),
        "torrent-get" => {
            let asked = arguments["ids"].as_array();
            let listed: Vec<&Value> = (fake.torrents.iter())
                .filter(|one| asked.is_none_or(|ids| ids.contains(&one["hashString"])))
                .collect();
            success(&json!({"torrents": listed}))
        }
        _ => success(&json!({})),
    };
    fake.calls.push((method, arguments));
    Json(answer).into_response()
}

async fn start_with(password: &str) -> (Shared, Transmission, tempfile::TempDir) {
    let fake = Shared::new(Mutex::new(Fake {
        session: 1,
        rpc_version: 17,
        incomplete: false,
        calls: Vec::new(),
        requests: 0,
        adds: success(&json!({"torrent-added": {"hashString": HASH, "id": 1, "name": "a"}})),
        torrents: Vec::new(),
        refuses: None,
    }));
    let app = Router::new()
        .route("/transmission/rpc", post(rpc))
        .with_state(fake.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await });
    let name = "transmission.password";
    let (dir, secrets) = bowerbird_secrets::testing::secrets_with(&[(name, password)]);
    let settings: TransmissionSettings = serde_json::from_value(json!({
        "url": url, "username": "tester", "password": name,
        "path_mappings": [{"path_in_client": "/downloads", "path_in_bowerbird": DOWNLOADS}],
    }))
    .unwrap();
    let http = HttpClient::new().unwrap();
    let client = Transmission::new(settings, http, secrets).unwrap().unwrap();
    (fake, client, dir)
}

async fn start() -> (Shared, Transmission, tempfile::TempDir) {
    start_with("hunter2").await
}

fn magnet(text: &str) -> FetchedLink {
    FetchedLink::Magnet(FilledLink::received(text))
}

fn file(bytes: Vec<u8>) -> FetchedLink {
    FetchedLink::Torrent(TorrentFile(bytes))
}

async fn add(client: &Transmission, link: FetchedLink) -> Result<ClientDownloadId, OperationError> {
    (client.add(&release(), link, &Path::new(DOWNLOADS).join("films"))).await
}

fn called(fake: &Shared, method: &str) -> Vec<Value> {
    (fake.lock().unwrap().calls.iter())
        .filter(|(called, _)| called == method)
        .map(|(_, arguments)| arguments.clone())
        .collect()
}

fn id() -> ClientDownloadId {
    ClientDownloadId::new(HASH.to_owned())
}

/// The folder and the label go with the add itself, so no torrent is ever seen without them.
#[tokio::test]
async fn an_add_carries_the_label_and_the_folder_as_transmission_sees_it() {
    let (fake, client, _secrets) = start().await;
    let link = format!("magnet:?xt=urn:btih:{HASH}");
    assert_eq!(add(&client, magnet(&link)).await.unwrap(), id());
    let data = torrent("a.mkv", &bytes("a", 100), false);
    add(&client, file(data)).await.unwrap();
    let adds = called(&fake, "torrent-add");
    for one in &adds {
        assert_eq!(one["labels"], json!(["bowerbird"]));
        assert_eq!(one["download-dir"], "/downloads/films");
    }
    assert_eq!(adds[0]["filename"], link);
    assert!(adds[1]["metainfo"].is_string() && adds[1].get("filename").is_none());
}

/// A link Transmission would open as a URL or a file of its own, and a folder it cannot see.
#[tokio::test]
async fn what_transmission_must_not_get_is_never_sent() {
    let (fake, client, _secrets) = start().await;
    let broken = format!("magnet:?xt=urn:btih:{HASH}\n/etc/passwd");
    for link in [
        magnet("magnet:?dn=nameless"),
        magnet(&broken),
        file(b"<html>".to_vec()),
    ] {
        let error = add(&client, link).await.unwrap_err();
        assert_eq!(error.kind, ErrorKind::InvalidInput, "{error:?}");
    }
    let link = magnet(&format!("magnet:?xt=urn:btih:{HASH}"));
    let error = (client.add(&release(), link, Path::new("/downloads/films")))
        .await
        .unwrap_err();
    assert_eq!(error.kind, ErrorKind::Unavailable, "{error:?}");
    assert_eq!(fake.lock().unwrap().requests, 0);
}

/// Only a file or magnet it cannot read is the Release's fault; any other refusal waits.
#[tokio::test]
async fn a_refused_add_blames_the_release_only_when_it_is_unreadable() {
    let (fake, client, _secrets) = start().await;
    for (said, kind) in [
        ("unrecognized info", ErrorKind::InvalidInput),
        ("invalid or corrupt torrent file", ErrorKind::InvalidInput),
        (
            "download directory path is not absolute",
            ErrorKind::Unavailable,
        ),
    ] {
        fake.lock().unwrap().adds = json!({"result": said, "arguments": {}});
        let link = magnet(&format!("magnet:?xt=urn:btih:{HASH}"));
        let error = add(&client, link).await.unwrap_err();
        assert_eq!(error.kind, kind, "{said}: {error:?}");
    }
}

#[tokio::test]
async fn a_torrent_already_held_is_claimed_only_with_the_label() {
    let (fake, client, _secrets) = start().await;
    let link = || magnet(&format!("magnet:?xt=urn:btih:{HASH}"));
    fake.lock().unwrap().adds =
        success(&json!({"torrent-duplicate": {"hashString": HASH, "id": 1, "name": "a"}}));
    for (labels, outcome) in [
        (json!(["films", "bowerbird"]), Ok(id())),
        (json!(["films"]), Err(ErrorKind::Conflict)),
        (json!([]), Err(ErrorKind::Conflict)),
    ] {
        fake.lock().unwrap().torrents = vec![json!({"hashString": HASH, "labels": labels})];
        let added = add(&client, link()).await.map_err(|error| error.kind);
        assert_eq!(added, outcome, "{labels}");
    }
    // Gone between the two calls.
    fake.lock().unwrap().torrents.clear();
    let error = add(&client, link()).await.unwrap_err();
    assert_eq!(error.client_state, Some(ClientState::Error), "{error:?}");
}

#[tokio::test]
async fn the_list_and_a_remove_leave_other_labels_alone() {
    let (fake, client, _secrets) = start().await;
    let ours = recorded("torrent_get_downloading");
    let other = with(
        ours.clone(),
        json!({"hashString": HASH, "labels": ["films"]}),
    );
    fake.lock().unwrap().torrents = vec![other, ours.clone()];
    let listed = client.list().await.unwrap();
    let ids: Vec<&str> = (listed.iter())
        .map(|one| one.client_download_id.as_str())
        .collect();
    assert_eq!(ids, [ours["hashString"].as_str().unwrap()]);

    let error = client.remove(&id(), RemoveFiles::Delete).await.unwrap_err();
    assert_eq!(error.kind, ErrorKind::Conflict, "{error:?}");
    assert_eq!(called(&fake, "torrent-remove"), [] as [Value; 0]);
    let own = listed[0].client_download_id.clone();
    client.remove(&own, RemoveFiles::Keep).await.unwrap();
    client.remove(&own, RemoveFiles::Delete).await.unwrap();
    let deleted: Vec<Value> = (called(&fake, "torrent-remove").iter())
        .map(|one| one["delete-local-data"].clone())
        .collect();
    assert_eq!(deleted, [json!(false), json!(true)]);
}

/// Naming no torrent must not read them all: Transmission takes a missing list for every one.
#[tokio::test]
async fn no_download_asks_for_none_and_an_unknown_one_is_left_out() {
    let (fake, client, _secrets) = start().await;
    fake.lock().unwrap().torrents = vec![recorded("torrent_get_downloading")];
    assert_eq!(client.downloads(&[]).await.unwrap(), []);
    assert_eq!(client.downloads(&[id()]).await.unwrap(), []);
    let error = client.files(&id()).await.unwrap_err();
    assert_eq!(error.kind, ErrorKind::NotFound, "{error:?}");
    let error = client.remove(&id(), RemoveFiles::Keep).await.unwrap_err();
    assert_eq!(error.kind, ErrorKind::NotFound, "{error:?}");
}

/// Files wait in the incomplete folder until the torrent is finished.
#[tokio::test]
async fn files_are_where_transmission_keeps_them_now() {
    let (fake, client, _secrets) = start().await;
    let files = with(recorded("torrent_get_files"), json!({"hashString": HASH}));
    let finished = with(files.clone(), json!({"status": 6, "leftUntilDone": 0}));
    // Every byte there, and not yet moved.
    let moving = with(files.clone(), json!({"leftUntilDone": 0}));
    for (torrent, incomplete, folder) in [
        (&files, false, "done"),
        (&files, true, "incomplete"),
        (&moving, true, "incomplete"),
        (&finished, true, "done"),
    ] {
        {
            let mut fake = fake.lock().unwrap();
            fake.torrents = vec![torrent.clone()];
            fake.incomplete = incomplete;
        }
        let read = client.files(&id()).await.unwrap();
        let root = Path::new(DOWNLOADS).join(folder);
        let paths: Vec<PathBuf> = read.files.into_iter().map(|file| file.path).collect();
        assert_eq!(
            paths,
            [root.join("Move.new/a.mkv"), root.join("Move.new/Sub/b.srt")]
        );
    }
}

/// Its incomplete folder takes every unfinished torrent, whatever folder it was given.
#[tokio::test]
async fn partial_is_refused_while_the_incomplete_folder_is_on() {
    let (fake, client, _secrets) = start().await;
    assert_eq!(client.refuses_partial().await.unwrap(), None);
    fake.lock().unwrap().incomplete = true;
    assert!(client.refuses_partial().await.unwrap().is_some());
}

/// Another torrent's data goes with a removal that deletes a file it uses.
#[tokio::test]
async fn another_torrent_over_the_same_file_is_found() {
    let (fake, client, _secrets) = start().await;
    let done = json!({"hashString": HASH, "status": 6, "leftUntilDone": 0});
    let own = with(recorded("torrent_get_files"), done);
    let other = |more: Value| with(with(own.clone(), json!({"hashString": "aa"})), more);
    let files = |names: &[&str]| -> Vec<Value> {
        (names.iter())
            .map(|name| json!({"name": name, "length": 1}))
            .collect()
    };
    let last = "Move.new/Sub/b.srt";
    for (case, torrent, shared) in [
        ("the same files", other(json!({})), true),
        (
            "one of ours among others",
            other(json!({"files": files(&["c.mkv", last])})),
            true,
        ),
        (
            "finished, and verified again",
            other(json!({"status": 2, "leftUntilDone": 5})),
            true,
        ),
        (
            "the same names in another folder",
            other(json!({"downloadDir": "/downloads/tv"})),
            false,
        ),
        (
            "other names in the same folder",
            other(json!({"files": files(&["c.mkv"])})),
            false,
        ),
    ] {
        // More than one request holds, with the one that matters last.
        let mut torrents: Vec<Value> = (0..150)
            .map(|n| other(json!({"hashString": format!("b{n}"), "downloadDir": "/downloads/tv"})))
            .collect();
        torrents.extend([own.clone(), torrent]);
        {
            let mut fake = fake.lock().unwrap();
            fake.torrents = torrents;
            fake.incomplete = true;
        }
        assert_eq!(client.shares_files(&id()).await.unwrap(), shared, "{case}");
    }
    // Both on the way, in the incomplete folder, to different ones.
    let going = json!({"status": 4, "leftUntilDone": 5});
    let theirs = with(going.clone(), json!({"downloadDir": "/downloads/tv"}));
    fake.lock().unwrap().torrents = vec![with(own.clone(), going), other(theirs)];
    assert!(client.shares_files(&id()).await.unwrap(), "unfinished");
    fake.lock().unwrap().refuses = Some(StatusCode::INTERNAL_SERVER_ERROR);
    client.shares_files(&id()).await.unwrap_err();
}

#[tokio::test]
async fn a_restart_of_transmission_costs_one_more_request() {
    let (fake, client, _secrets) = start().await;
    client.list().await.unwrap();
    // The session id, the version, the list.
    assert_eq!(fake.lock().unwrap().requests, 3);
    {
        let mut fake = fake.lock().unwrap();
        fake.session += 1;
        fake.requests = 0;
    }
    client.list().await.unwrap();
    assert_eq!(fake.lock().unwrap().requests, 2);
}

/// Transmission can lock an address out after many wrong passwords.
#[tokio::test]
async fn a_refused_password_is_tried_once_and_a_refused_address_each_time() {
    let (fake, client, _secrets) = start_with("wrong").await;
    for _ in 0..3 {
        let error = client.list().await.unwrap_err();
        assert_eq!(error.message, UNAUTHORIZED);
        assert_eq!(error.client_state, Some(ClientState::Refused));
    }
    assert_eq!(fake.lock().unwrap().requests, 1);

    let (fake, client, _secrets) = start().await;
    fake.lock().unwrap().refuses = Some(StatusCode::FORBIDDEN);
    let error = client.list().await.unwrap_err();
    assert_eq!(error.client_state, Some(ClientState::Refused));
    fake.lock().unwrap().refuses = None;
    client.list().await.unwrap();
}

/// One before 4.0 drops the label unsaid.
#[tokio::test]
async fn a_transmission_without_labels_is_given_nothing() {
    let (fake, client, _secrets) = start().await;
    fake.lock().unwrap().rpc_version = 16;
    let link = magnet(&format!("magnet:?xt=urn:btih:{HASH}"));
    let error = add(&client, link).await.unwrap_err();
    assert_eq!(error.client_state, Some(ClientState::Down), "{error:?}");
    assert_eq!(called(&fake, "torrent-add"), [] as [Value; 0]);
}

#[tokio::test]
async fn the_default_folder_and_another_programs_are_read_here() {
    let (_fake, client, _secrets) = start().await;
    let folder = client.default_folder().await.unwrap();
    assert_eq!(folder, Some(DOWNLOADS.into()));
    for (name, folder) in [("films", "films"), ("/downloads/tv", "tv")] {
        let read = client.category_folder(name).await.unwrap();
        assert_eq!(read, Some(Path::new(DOWNLOADS).join(folder)), "{name}");
    }
}

#[tokio::test]
async fn a_recorded_torrent_carries_its_state_and_figures() {
    let (fake, client, _secrets) = start().await;
    let read = async |torrent: Value| {
        fake.lock().unwrap().torrents = vec![with(torrent, json!({"hashString": HASH}))];
        client.downloads(&[id()]).await.unwrap().remove(0)
    };
    let downloading = recorded("torrent_get_downloading");
    let one = read(downloading.clone()).await;
    assert_eq!(one.state, DownloadState::Downloading);
    let figures = &one.figures;
    assert_eq!(figures.bytes, Some(6_000_000));
    assert_eq!(figures.bytes_done, Some(2_084_224));
    assert_eq!((figures.seeders, figures.leechers), (Some(1), Some(0)));
    assert_eq!(figures.seconds_left, Some(14));

    let one = read(recorded("torrent_get_seeding")).await;
    assert_eq!(one.state, DownloadState::Completed);
    assert_eq!(one.figures.seconds_left, None);

    // Its files are gone: Transmission still says stopped with nothing left.
    let one = read(recorded("torrent_get_missing")).await;
    assert_eq!(one.state, DownloadState::Error);
    assert!(one.message.is_some());

    // No file list yet: nothing left to fetch is not finished.
    let bare = json!({"metadataPercentComplete": 0, "leftUntilDone": 0, "sizeWhenDone": 0});
    for (status, state) in [(0, DownloadState::Paused), (4, DownloadState::Downloading)] {
        let one = with(downloading.clone(), bare.clone());
        let one = read(with(one, json!({"status": status}))).await;
        assert_eq!(one.state, state);
    }
    // Every byte there, and the files not yet moved.
    let one = read(with(downloading.clone(), json!({"leftUntilDone": 0}))).await;
    assert_eq!(one.state, DownloadState::Downloading);
    for (more, state) in [
        (
            json!({"status": 0, "leftUntilDone": 0}),
            DownloadState::Completed,
        ),
        (json!({"status": 0}), DownloadState::Paused),
        (json!({"status": 2}), DownloadState::Queued),
        (json!({"status": 3}), DownloadState::Queued),
        (json!({"status": 5}), DownloadState::Completed),
        // A Tracker's trouble stops no download.
        (
            json!({"error": 2, "errorString": "x"}),
            DownloadState::Downloading,
        ),
        (json!({"status": 9}), DownloadState::Queued),
    ] {
        let one = read(with(downloading.clone(), more.clone())).await;
        assert_eq!(one.state, state, "{more}");
    }
}

#[tokio::test]
async fn a_stuck_download_says_what_its_tracker_said() {
    let (fake, client, _secrets) = start().await;
    let why = async |trackers: Value| {
        fake.lock().unwrap().torrents = vec![json!({"hashString": HASH, "trackerStats": trackers})];
        client.why_stuck(&id()).await.unwrap()
    };
    let one = |name: &str| recorded(name)["trackerStats"][0].take();
    let (empty, dead) = (
        one("tracker_stats_no_seeders"),
        one("tracker_stats_unreachable"),
    );
    let said = |text: &str| Some(format!("Tracker: {text}"));
    assert_eq!(why(json!([empty])).await, said("no seeders"));
    let failing = "Could not connect to tracker";
    assert_eq!(why(json!([dead])).await, said(failing));
    // One answering says more than one that fails.
    assert_eq!(why(json!([dead, empty])).await, said("no seeders"));
    let seeded = with(empty, json!({"seederCount": 3}));
    assert_eq!(why(json!([dead, seeded])).await, None);
    // Not asked yet; and words that quote the address, with its passkey.
    let fresh = with(dead.clone(), json!({"hasAnnounced": false}));
    assert_eq!(why(json!([fresh])).await, None);
    let quoted = "failed: https://tracker.example/key123/announce";
    let quotes = with(dead, json!({"lastAnnounceResult": quoted}));
    let told = why(json!([quotes])).await.unwrap();
    assert!(!told.contains("key123"), "{told}");
}

/// Paused, then checked whole; only `start` starts it, and one that is gone is not found.
#[tokio::test]
async fn a_torrent_goes_over_files_paused_and_checked() {
    let (fake, client, _secrets) = start().await;
    let torrent = TorrentFile(torrent("a.mkv", &bytes("a", 100), false));
    let folder = Path::new(DOWNLOADS).join("films");
    let added = client.add_over_files(&release(), &torrent, &folder).await;
    assert_eq!(added.unwrap(), id());
    let adds = called(&fake, "torrent-add");
    assert_eq!(adds[0]["paused"], true);
    assert_eq!(adds[0]["download-dir"], "/downloads/films");
    assert_eq!(called(&fake, "torrent-verify"), [json!({"ids": [HASH]})]);
    assert_eq!(called(&fake, "torrent-start"), Vec::<Value>::new());
    client.check_again(&id()).await.unwrap();
    assert_eq!(called(&fake, "torrent-verify").len(), 2);

    let gone = client.start(&id()).await.unwrap_err();
    assert_eq!(gone.kind, ErrorKind::NotFound, "{gone:?}");
    fake.lock().unwrap().torrents = vec![json!({"hashString": HASH, "labels": ["bowerbird"]})];
    client.start(&id()).await.unwrap();
    assert_eq!(called(&fake, "torrent-start"), [json!({"ids": [HASH]})]);
}
