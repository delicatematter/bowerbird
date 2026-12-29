//! The client against a fake Deluge that serves the answers in `tests/fixtures/deluge` (README
//! there), and enforces its password, its session and the connection to its daemon.
#![allow(
    clippy::unwrap_used,
    reason = "the fake's handlers and setup are test code outside #[test] functions"
)]

use std::path::Path;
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
use bowerbird_indexers::deluge::{Deluge, DelugeSettings};
use serde_json::{Map, Value, json};

use crate::common::made_torrent::{bytes, release, torrent};

/// The torrent of the recorded answers.
const HASH: &str = "62ede1d39467145a7f21ed4fd6eabdfc0ebd9af7";
/// A folder here the path mappings give Deluge.
const DOWNLOADS: &str = "/data/torrents";

struct Fake {
    session: usize,
    sign_ins: usize,
    /// The web page is connected to its daemon.
    connected: bool,
    /// How many daemons it knows, and whether they answer.
    hosts: usize,
    reachable: bool,
    /// `None` for a Deluge from before the method.
    version: Option<&'static str>,
    /// The Label plugin is on. Off, it still answers until the daemon restarts.
    plugin: bool,
    labels: Vec<String>,
    label_options: Value,
    /// Every torrent it has, by id.
    torrents: Map<String, Value>,
    /// What an add answers in place of adding.
    refuses_add: Option<Value>,
    /// The folders it can see.
    folders: Vec<String>,
    /// Answers this call with an error.
    fails: Option<&'static str>,
    /// Every call for the daemon, and its parameters.
    calls: Vec<(String, Value)>,
    refuses: Option<StatusCode>,
}

type Shared = Arc<Mutex<Fake>>;

fn recorded(name: &str) -> Value {
    let text = std::fs::read_to_string(format!(
        "{}/tests/fixtures/deluge/recorded-2.2.0/{name}.json",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    serde_json::from_str(&text).unwrap()
}

/// The one torrent of a recorded answer.
fn recorded_torrent(name: &str) -> Value {
    let mut answer = recorded(name);
    let (_, torrent) = answer["result"]
        .as_object_mut()
        .unwrap()
        .iter_mut()
        .next()
        .unwrap();
    torrent.take()
}

/// `torrent` with the fields of `more`.
fn with(mut torrent: Value, more: Value) -> Value {
    let Value::Object(more) = more else {
        panic!("an object")
    };
    torrent.as_object_mut().unwrap().extend(more);
    torrent
}

fn result(result: impl Into<Value>) -> Value {
    json!({"result": result.into(), "error": null, "id": 1})
}

impl Fake {
    fn has_label(&self, label: &Value) -> bool {
        self.labels.iter().any(|one| label == one.as_str())
    }

    /// Those `filter` leaves: by `id` or by `label`, an unknown one unsaid; all with neither.
    fn listed(&self, filter: &Value) -> Value {
        let left = |(id, torrent): &(&String, &Value)| match filter["id"].as_array() {
            Some(ids) => ids.iter().any(|one| one == id.as_str()),
            None if filter.get("label").is_none() => true,
            None => self.plugin && torrent["label"] == filter["label"],
        };
        let left = self.torrents.iter().filter(left);
        Value::Object(left.map(|(id, one)| (id.clone(), one.clone())).collect())
    }

    fn daemon(&mut self, method: &str, params: &Value) -> Value {
        if self.fails == Some(method) {
            return json!({"result": null, "error": {"code": 4, "message": "Failure: x"}});
        }
        match method {
            "core.get_enabled_plugins" => result(if self.plugin { vec!["Label"] } else { vec![] }),
            "daemon.get_version" if self.version.is_some() => result(self.version),
            "core.get_config_value" => result("/downloads"),
            "core.get_free_space" => {
                let there = self.folders.iter().any(|folder| params[0] == *folder);
                result(if there { 227_665_772_544_i64 } else { -1 })
            }
            "core.get_torrents_status" => result(self.listed(&params[0])),
            "core.add_torrent_file" | "core.add_torrent_magnet" => {
                if let Some(refused) = &self.refuses_add {
                    return refused.clone();
                }
                let options = &params[params.as_array().unwrap().len() - 1];
                if self.torrents.contains_key(HASH) {
                    return recorded("add_held");
                }
                let torrent = with(
                    recorded_torrent("torrents_magnet"),
                    json!({"name": options["name"], "label": ""}),
                );
                self.torrents.insert(HASH.into(), torrent);
                result(HASH)
            }
            "core.set_torrent_options" => {
                let id = params[0][0].as_str().unwrap();
                let torrent = self.torrents[id].take();
                self.torrents[id] = with(torrent, params[1].clone());
                result(Value::Null)
            }
            "core.force_recheck" | "core.resume_torrent" => result(Value::Null),
            "core.remove_torrent" => {
                result(self.torrents.remove(params[0].as_str().unwrap()).is_some())
            }
            "label.get_labels" => result(self.labels.clone()),
            "label.add" => {
                let label = params[0].as_str().unwrap().to_owned();
                self.labels.push(label);
                result(Value::Null)
            }
            "label.get_options" => result(self.label_options.clone()),
            "label.set_torrent" => {
                assert!(self.has_label(&params[1]), "Deluge: Unknown Label");
                self.torrents[params[0].as_str().unwrap()]["label"] = params[1].clone();
                result(Value::Null)
            }
            _ => recorded("unknown_method"),
        }
    }
}

async fn answer(
    State(fake): State<Shared>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Response {
    let mut fake = fake.lock().unwrap();
    if let Some(status) = fake.refuses {
        return status.into_response();
    }
    let method = body["method"].as_str().unwrap().to_owned();
    let params = body["params"].clone();
    let cookie = format!("_session_id=session{}", fake.session);
    if method == "auth.login" {
        fake.sign_ins += 1;
        if params[0] != "hunter2" {
            return Json(result(false)).into_response();
        }
        let cookie = [(header::SET_COOKIE, format!("{cookie}; Path=/json"))];
        return (cookie, Json(result(true))).into_response();
    }
    if (headers.get(header::COOKIE)).is_none_or(|sent| *sent != cookie) {
        return Json(recorded("not_signed_in")).into_response();
    }
    Json(match method.as_str() {
        "web.connected" => result(fake.connected),
        "web.get_hosts" => {
            let hosts = (0..fake.hosts).map(|id| json!([format!("{id}"), "::1", 58846, "a"]));
            result(hosts.collect::<Vec<_>>())
        }
        "web.connect" => {
            assert_eq!(params, json!(["0"]), "the id it listed");
            fake.connected = fake.reachable;
            result(Value::Null)
        }
        _ => {
            // The real one never answers then.
            assert!(fake.connected, "{method} with no daemon");
            fake.calls.push((method.clone(), params.clone()));
            fake.daemon(&method, &params)
        }
    })
    .into_response()
}

async fn start_with(password: &str) -> (Shared, Deluge, tempfile::TempDir) {
    let fake = Shared::new(Mutex::new(Fake {
        session: 1,
        sign_ins: 0,
        connected: true,
        hosts: 1,
        reachable: true,
        version: Some("2.2.0"),
        plugin: true,
        labels: vec!["films".into()],
        label_options: json!({"apply_move_completed": false, "move_completed": false,
            "move_completed_path": ""}),
        torrents: Map::new(),
        refuses_add: None,
        folders: Vec::new(),
        fails: None,
        calls: Vec::new(),
        refuses: None,
    }));
    let app = Router::new()
        .route("/json", post(answer))
        .with_state(fake.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await });
    let name = "deluge.password";
    let (dir, secrets) = bowerbird_secrets::testing::secrets_with(&[(name, password)]);
    let settings: DelugeSettings = serde_json::from_value(json!({
        "url": url, "password": name,
        "path_mappings": [
            {"path_in_client": "/downloads", "path_in_bowerbird": DOWNLOADS},
            {"path_in_client": "/made", "path_in_bowerbird": dir.path()},
        ],
    }))
    .unwrap();
    let http = HttpClient::new().unwrap();
    let client = Deluge::new(settings, http, secrets).unwrap().unwrap();
    (fake, client, dir)
}

async fn start() -> (Shared, Deluge, tempfile::TempDir) {
    start_with("hunter2").await
}

fn magnet(text: &str) -> FetchedLink {
    FetchedLink::Magnet(FilledLink::received(text))
}

fn link() -> FetchedLink {
    magnet(&format!("magnet:?xt=urn:btih:{HASH}"))
}

fn file(bytes: Vec<u8>) -> FetchedLink {
    FetchedLink::Torrent(TorrentFile(bytes))
}

async fn add(client: &Deluge, link: FetchedLink) -> Result<ClientDownloadId, OperationError> {
    (client.add(&release(), link, &Path::new(DOWNLOADS).join("films"))).await
}

fn called(fake: &Shared, method: &str) -> Vec<Value> {
    (fake.lock().unwrap().calls.iter())
        .filter(|(called, _)| called == method)
        .map(|(_, params)| params.clone())
        .collect()
}

fn holds(fake: &Shared, label: &str, name: &str) {
    let torrent = with(
        recorded_torrent("torrents_downloading"),
        json!({"label": label, "name": name}),
    );
    fake.lock().unwrap().torrents.insert(HASH.into(), torrent);
}

fn id() -> ClientDownloadId {
    ClientDownloadId::new(HASH.to_owned())
}

#[tokio::test]
async fn an_added_torrent_gets_the_label_and_the_folder_as_deluge_sees_it() {
    let (fake, client, _secrets) = start().await;
    assert_eq!(add(&client, link()).await.unwrap(), id());
    let labels = fake.lock().unwrap().labels.clone();
    assert_eq!(labels, ["films", "bowerbird"], "made where it is missing");
    let data = torrent("a.mkv", &bytes("a", 100), false);
    fake.lock().unwrap().torrents.clear();
    add(&client, file(data)).await.unwrap();
    assert_eq!(called(&fake, "label.add").len(), 1);
    let held = fake.lock().unwrap().torrents[HASH].clone();
    assert_eq!(held["label"], "bowerbird");
    assert_eq!(held["name"], "", "the torrent's own");
    let adds = [
        called(&fake, "core.add_torrent_magnet"),
        called(&fake, "core.add_torrent_file"),
    ];
    for (adds, options) in adds.iter().zip([1, 2]) {
        assert_eq!(adds[0][options]["download_location"], "/downloads/films");
        // Its files would leave that folder where Deluge moves finished ones.
        assert_eq!(adds[0][options]["move_completed"], false);
    }
}

/// Deluge takes no label with an add. One added before a crash or a fault is known by its name.
#[tokio::test]
async fn a_torrent_left_without_its_label_is_taken_up_by_the_next_add() {
    let (fake, client, _secrets) = start().await;
    for fails in ["label.set_torrent", "core.set_torrent_options"] {
        fake.lock().unwrap().torrents.clear();
        fake.lock().unwrap().fails = Some(fails);
        let error = add(&client, link()).await.unwrap_err();
        assert_eq!(error.kind, ErrorKind::Unavailable, "the release waits");
        fake.lock().unwrap().fails = None;
        assert_eq!(add(&client, link()).await.unwrap(), id());
        let held = fake.lock().unwrap().torrents[HASH].clone();
        assert_eq!(held["label"], "bowerbird", "{fails}");
        assert_eq!(held["name"], release().name, "{fails}");
    }
}

#[tokio::test]
async fn a_torrent_already_held_is_claimed_only_with_the_label() {
    let (fake, client, _secrets) = start().await;
    for (label, outcome) in [
        ("bowerbird", Ok(id())),
        ("films", Err(ErrorKind::Conflict)),
        ("", Err(ErrorKind::Conflict)),
    ] {
        holds(&fake, label, "Move.new");
        let added = add(&client, link()).await.map_err(|error| error.kind);
        assert_eq!(added, outcome, "{label:?}");
        assert_eq!(fake.lock().unwrap().torrents[HASH]["label"], label);
    }
    // Gone between the two calls.
    fake.lock().unwrap().torrents.clear();
    fake.lock().unwrap().refuses_add = Some(recorded("add_held"));
    let error = add(&client, link()).await.unwrap_err();
    assert_eq!(error.client_state, Some(ClientState::Error), "{error:?}");
}

/// A link that is no torrent, and a folder it cannot see.
#[tokio::test]
async fn what_deluge_must_not_get_is_never_sent() {
    let (fake, client, _secrets) = start().await;
    for link in [magnet("magnet:?dn=nameless"), file(b"<html>".to_vec())] {
        let error = add(&client, link).await.unwrap_err();
        assert_eq!(error.kind, ErrorKind::InvalidInput, "{error:?}");
    }
    let error = (client.add(&release(), link(), Path::new("/downloads/films")))
        .await
        .unwrap_err();
    assert_eq!(error.kind, ErrorKind::Unavailable, "{error:?}");
    assert_eq!(fake.lock().unwrap().sign_ins, 0);
}

/// A folder that is here and not there is another folder: Deluge would download nothing and say
/// nothing. One missing on both sides it makes itself.
#[tokio::test]
async fn deluge_takes_no_folder_it_does_not_have() {
    let (fake, client, here) = start().await;
    let error = client.takes_folder(here.path()).await.unwrap_err();
    assert_eq!(ClientState::of(&error), ClientState::Error, "{error:?}");
    let missing = here.path().join("missing");
    client.takes_folder(&missing).await.unwrap();
    fake.lock().unwrap().folders.push("/made".into());
    client.takes_folder(here.path()).await.unwrap();
}

/// Only a file or magnet it cannot read is the Release's fault; any other refusal waits.
#[tokio::test]
async fn a_refused_add_blames_the_release_only_when_it_is_unreadable() {
    let (fake, client, _secrets) = start().await;
    let other = "Failure: [Failure instance: Traceback: <class 'E'>: Unable to add torrent to session: magnet:?tr=key123\n]";
    for (said, kind) in [
        (recorded("add_unreadable_file"), ErrorKind::InvalidInput),
        (recorded("add_unreadable_magnet"), ErrorKind::InvalidInput),
        (
            json!({"result": null, "error": {"code": 4, "message": other}}),
            ErrorKind::Unavailable,
        ),
        (result(Value::Null), ErrorKind::Unavailable),
    ] {
        fake.lock().unwrap().refuses_add = Some(said.clone());
        let error = add(&client, link()).await.unwrap_err();
        assert_eq!(error.kind, kind, "{said}: {error:?}");
        assert!(!error.message.contains("key123"), "{error:?}");
    }
}

#[tokio::test]
async fn the_list_and_a_remove_leave_other_labels_alone() {
    let (fake, client, _secrets) = start().await;
    let other = "0".repeat(40);
    holds(&fake, "bowerbird", "Move.new");
    let theirs = with(
        recorded_torrent("torrents_seeding"),
        json!({"label": "films"}),
    );
    (fake.lock().unwrap().torrents).insert(other.clone(), theirs);
    let listed = client.list().await.unwrap();
    let ids: Vec<&str> = (listed.iter())
        .map(|one| one.client_download_id.as_str())
        .collect();
    assert_eq!(ids, [HASH]);

    let other = ClientDownloadId::new(other);
    let error = (client.remove(&other, RemoveFiles::Delete))
        .await
        .unwrap_err();
    assert_eq!(error.kind, ErrorKind::Conflict, "{error:?}");
    client.remove(&id(), RemoveFiles::Keep).await.unwrap();
    holds(&fake, "bowerbird", "Move.new");
    client.remove(&id(), RemoveFiles::Delete).await.unwrap();
    assert_eq!(
        called(&fake, "core.remove_torrent"),
        [json!([HASH, false]), json!([HASH, true])]
    );
    let error = client.remove(&id(), RemoveFiles::Keep).await.unwrap_err();
    assert_eq!(error.kind, ErrorKind::NotFound, "{error:?}");
}

#[tokio::test]
async fn an_unknown_download_is_left_out() {
    let (fake, client, _secrets) = start().await;
    let other = ClientDownloadId::new("0".repeat(40));
    holds(&fake, "bowerbird", "Move.new");
    assert_eq!(client.downloads(&[]).await.unwrap(), []);
    let read = client.downloads(&[other.clone(), id()]).await.unwrap();
    assert_eq!(read.len(), 1);
    let error = client.files(&other).await.unwrap_err();
    assert_eq!(error.kind, ErrorKind::NotFound, "{error:?}");
    let files = client.files(&id()).await.unwrap();
    let root = Path::new(DOWNLOADS).join("films");
    assert_eq!(files.save_path, root);
    let paths: Vec<_> = files.files.into_iter().map(|file| file.path).collect();
    assert_eq!(
        paths,
        [root.join("Move.new/a.mkv"), root.join("Move.new/Sub/b.srt")]
    );
}

/// With the plugin off or the version too old, no download would seem to be there.
#[tokio::test]
async fn a_deluge_without_labels_is_down_and_is_given_nothing() {
    for break_it in [
        (|fake| fake.plugin = false) as fn(&mut Fake),
        |fake| fake.version = None,
        // Which daemon would be a guess.
        |fake| (fake.connected, fake.hosts) = (false, 2),
        |fake| (fake.connected, fake.reachable) = (false, false),
    ] {
        let (fake, client, _secrets) = start().await;
        break_it(&mut fake.lock().unwrap());
        for error in [
            client.list().await.map(|_| ()).unwrap_err(),
            add(&client, link()).await.map(|_| ()).unwrap_err(),
            // Not another owner's: it has no label to tell by.
            client.remove(&id(), RemoveFiles::Delete).await.unwrap_err(),
        ] {
            assert_eq!(error.client_state, Some(ClientState::Down), "{error:?}");
        }
        assert_eq!(called(&fake, "core.add_torrent_magnet"), [] as [Value; 0]);
    }
}

/// After a restart the web page has forgotten the session, and is connected to nothing.
#[tokio::test]
async fn a_restarted_deluge_is_signed_in_to_and_connected_again() {
    let (fake, client, _secrets) = start().await;
    client.list().await.unwrap();
    client.list().await.unwrap();
    assert_eq!(fake.lock().unwrap().sign_ins, 1);
    {
        let mut fake = fake.lock().unwrap();
        fake.session += 1;
        fake.connected = false;
    }
    client.list().await.unwrap();
    assert_eq!(fake.lock().unwrap().sign_ins, 2);
}

/// Deluge refuses no address, so each call asks again.
#[tokio::test]
async fn a_refused_password_is_refused_each_time() {
    let (fake, client, _secrets) = start_with("wrong").await;
    for _ in 0..2 {
        let error = client.list().await.unwrap_err();
        assert_eq!(error.message, UNAUTHORIZED);
        assert_eq!(error.client_state, Some(ClientState::Refused));
    }
    assert_eq!(fake.lock().unwrap().sign_ins, 2);
    fake.lock().unwrap().refuses = Some(StatusCode::BAD_GATEWAY);
    let error = client.list().await.unwrap_err();
    assert_eq!(ClientState::of(&error), ClientState::Down);
}

#[tokio::test]
async fn the_default_folder_and_another_programs_are_read_here() {
    let (fake, client, _secrets) = start().await;
    let here = |folder: &str| Some(Path::new(DOWNLOADS).join(folder));
    let folder = client.default_folder().await.unwrap();
    assert_eq!(folder, Some(DOWNLOADS.into()));
    let read = async |name: &str| client.category_folder(name).await.unwrap();
    assert_eq!(read("films").await, Some(DOWNLOADS.into()));
    assert_eq!(read("shows").await, None);
    assert_eq!(read("/downloads/tv").await, here("tv"));
    // The label moves what is finished.
    fake.lock().unwrap().label_options = json!({"apply_move_completed": true,
        "move_completed": true, "move_completed_path": "/downloads/done"});
    assert_eq!(read("films").await, here("done"));
}

#[tokio::test]
async fn a_recorded_torrent_carries_its_state_and_figures() {
    let (fake, client, _secrets) = start().await;
    let read = async |torrent: Value| {
        fake.lock().unwrap().torrents.insert(HASH.into(), torrent);
        client.downloads(&[id()]).await.unwrap().remove(0)
    };
    let downloading = recorded_torrent("torrents_downloading");
    let one = read(downloading.clone()).await;
    assert_eq!(one.state, DownloadState::Downloading);
    assert!((one.progress - 0.494_25).abs() < 0.001, "{one:?}");
    let figures = &one.figures;
    assert_eq!(figures.bytes, Some(6_000_000));
    assert_eq!(figures.bytes_done, Some(6_000_000 - 3_034_496));
    assert_eq!((figures.seeders, figures.leechers), (Some(1), Some(0)));
    assert_eq!(figures.seconds_left, Some(13));

    let seeding = recorded_torrent("torrents_seeding");
    let one = read(with(seeding.clone(), json!({"eta": 60}))).await;
    assert_eq!(one.state, DownloadState::Completed);
    assert_eq!(one.figures.seconds_left, None, "that is to its ratio");

    // Its files are gone, and it still says finished.
    let one = read(recorded_torrent("torrents_error")).await;
    assert_eq!(one.state, DownloadState::Error);
    assert!(one.message.is_some());

    // No file list yet: nothing left to fetch is not finished.
    let bare = recorded_torrent("torrents_magnet");
    for (word, state) in [
        ("Downloading", DownloadState::Downloading),
        ("Paused", DownloadState::Paused),
    ] {
        let one = read(with(bare.clone(), json!({"state": word}))).await;
        assert_eq!(one.state, state);
        assert_eq!(one.figures.total_bytes, None);
        assert_eq!(one.figures.ratio, Some(0.0));
    }
    for (torrent, more, state) in [
        (
            &seeding,
            json!({"state": "Paused"}),
            DownloadState::Completed,
        ),
        (
            &seeding,
            json!({"state": "Queued"}),
            DownloadState::Completed,
        ),
        // Seen: a paused torrent on a recheck keeps `is_finished`.
        (
            &seeding,
            json!({"state": "Paused", "progress": 7.08}),
            DownloadState::Paused,
        ),
        (
            &seeding,
            json!({"state": "Checking"}),
            DownloadState::Queued,
        ),
        (
            &seeding,
            json!({"state": "Moving"}),
            DownloadState::Downloading,
        ),
        (
            &downloading,
            json!({"state": "Queued"}),
            DownloadState::Queued,
        ),
        (
            &downloading,
            json!({"state": "Allocating"}),
            DownloadState::Queued,
        ),
        (
            &seeding,
            json!({"state": "Dreaming"}),
            DownloadState::Queued,
        ),
    ] {
        let one = read(with(torrent.clone(), more.clone())).await;
        assert_eq!(one.state, state, "{more}");
    }
}

#[tokio::test]
async fn a_stuck_download_says_what_its_tracker_said() {
    let (fake, client, _secrets) = start().await;
    let why = async |torrent: Value| {
        fake.lock().unwrap().torrents.insert(HASH.into(), torrent);
        client.why_stuck(&id()).await.unwrap()
    };
    let said = |text: &str| Some(format!("Tracker: {text}"));
    for (name, text) in [
        ("tracker_no_seeders", "no seeders"),
        ("tracker_refused", "unregistered torrent"),
        ("tracker_unreachable", "Connection refused"),
    ] {
        assert_eq!(why(recorded_torrent(name)).await, said(text), "{name}");
    }
    let answered = |seeds: i64| json!({"tracker_status": "Announce OK", "total_seeds": seeds});
    assert_eq!(why(answered(3)).await, None);
    // It has not said; and it was not asked yet.
    assert_eq!(why(answered(-1)).await, None);
    let fresh = json!({"tracker_status": "", "total_seeds": -1});
    assert_eq!(why(fresh).await, None);
    // Words that quote the address, with its passkey.
    let quotes = "Error: failed: https://tracker.example/key123/announce";
    let told = why(json!({"tracker_status": quotes, "total_seeds": -1})).await;
    assert_eq!(told, said("not working"));
}

/// Another torrent's data goes with a removal that deletes a file it uses.
#[tokio::test]
async fn another_torrent_over_the_same_file_is_found() {
    let (fake, client, _secrets) = start_with("hunter2").await;
    let torrent = |label: &str, folder: &str, files: &[&str]| {
        let files: Vec<Value> = (files.iter())
            .map(|path| json!({"path": path, "size": 4}))
            .collect();
        json!({"label": label, "download_location": folder, "files": files})
    };
    let own = torrent(
        "bowerbird",
        "/downloads/films",
        &["Film/a.mkv", "Film/b.srt"],
    );
    for (case, other, shared) in [
        (
            "another label",
            torrent("films", "/downloads/films", &["c.mkv", "Film/b.srt"]),
            true,
        ),
        (
            "no label",
            torrent("", "/downloads/films/Film", &["a.mkv"]),
            true,
        ),
        (
            "our label",
            torrent("bowerbird", "/downloads/films", &["Film/a.mkv"]),
            true,
        ),
        (
            "by the other path to it",
            torrent("", &format!("{DOWNLOADS}/films"), &["Film/a.mkv"]),
            true,
        ),
        (
            "another folder",
            torrent("", "/downloads/tv", &["Film/a.mkv"]),
            false,
        ),
        (
            "other files",
            torrent("", "/downloads/films", &["Film/c.mkv"]),
            false,
        ),
    ] {
        {
            let mut fake = fake.lock().unwrap();
            // More than one request holds, with the one that matters last.
            fake.torrents = (0..150)
                .map(|n| {
                    (
                        format!("0{n}"),
                        torrent("", "/downloads/tv", &["Film/a.mkv"]),
                    )
                })
                .collect();
            fake.torrents.insert(HASH.into(), own.clone());
            fake.torrents.insert("ff".into(), other);
        }
        assert_eq!(client.shares_files(&id()).await.unwrap(), shared, "{case}");
    }
    fake.lock().unwrap().fails = Some("core.get_torrents_status");
    client.shares_files(&id()).await.unwrap_err();
}

/// Deluge starts a torrent for its check, and restarted in it goes on by itself: held to a byte a
/// second it fetches nothing over the files. Only `start` lets it go.
#[tokio::test]
async fn a_torrent_goes_over_files_paused_held_back_and_checked() {
    let (fake, client, _secrets) = start().await;
    let torrent = TorrentFile(torrent("a.mkv", &bytes("a", 100), false));
    let folder = Path::new(DOWNLOADS).join("films");
    let added = client.add_over_files(&release(), &torrent, &folder).await;
    assert_eq!(added.unwrap(), id());
    let options = called(&fake, "core.add_torrent_file")[0][2].clone();
    assert_eq!(options["add_paused"], true);
    assert_eq!(options["download_location"], "/downloads/films");
    let last_two = |fake: &Shared| {
        let calls = fake.lock().unwrap().calls.clone();
        let changes = calls.into_iter().filter(|(method, _)| {
            let changes = ["core.set_torrent_options", "core.force_recheck"];
            changes.contains(&method.as_str()) || method == "core.resume_torrent"
        });
        let changes: Vec<_> = changes.collect();
        changes[changes.len() - 2..].to_vec()
    };
    let held = |speed: f64| {
        let options = json!([[HASH], {"max_download_speed": speed}]);
        ("core.set_torrent_options".to_owned(), options)
    };
    let checked = [
        held(1.0 / 1024.0),
        ("core.force_recheck".to_owned(), json!([[HASH]])),
    ];
    assert_eq!(last_two(&fake), checked);
    assert_eq!(called(&fake, "core.resume_torrent"), Vec::<Value>::new());
    client.check_again(&id()).await.unwrap();
    assert_eq!(last_two(&fake), checked);
    assert_eq!(called(&fake, "core.force_recheck").len(), 2);

    client.start(&id()).await.unwrap();
    let started = ("core.resume_torrent".to_owned(), json!([HASH]));
    assert_eq!(last_two(&fake), [held(-1.0), started]);
    fake.lock().unwrap().torrents.clear();
    let gone = client.start(&id()).await.unwrap_err();
    assert_eq!(gone.kind, ErrorKind::NotFound, "{gone:?}");
}
