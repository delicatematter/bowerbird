//! The client against a fake rTorrent that holds the torrents recorded in
//! `tests/fixtures/rtorrent` (README there), behind a web server that asks for a password.
#![allow(
    clippy::unwrap_used,
    reason = "the fake's handlers and setup are test code outside #[test] functions"
)]
#![allow(clippy::disallowed_methods, reason = "a temporary folder's own files")]

use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use bowerbird_core::plugin::{
    ClientDownloadId, ClientState, DownloadClient, DownloadState, FetchedLink, RemoveFiles,
    TorrentFile,
};
use bowerbird_core::words::UNAUTHORIZED;
use bowerbird_core::{ErrorKind, FilledLink, OperationError, TorrentHashes};
use bowerbird_download_clients::rtorrent::{RTorrent, RTorrentSettings};
use bowerbird_http::HttpClient;
use serde_json::{Map, Value, json};

use crate::made_torrent::{bytes, release, torrent};

const HASH: &str = "abababababababababababababababababababab";
/// 0.9.8's limit unless told otherwise, and its words; then those of 0.16.
const TOO_LARGE: [&str; 2] = [
    "XML-RPC request too large. Max allowed is 524288 bytes",
    "Content size exceeds maximum XML-RPC limit",
];
const VERSIONS: [&str; 2] = ["0.16.29", "0.9.8"];

struct Fake {
    /// Every torrent it has: what each command answers for it, by its id in upper case.
    torrents: BTreeMap<String, Map<String, Value>>,
    /// Whether an add of a torrent leaves anything.
    reads_adds: bool,
    /// Answers this command with a fault.
    fails: Option<(&'static str, &'static str)>,
    /// Every call but a read of `d.*`: the method and its texts.
    calls: Vec<(String, Vec<String>)>,
    /// What `method.get` answers for each event and method of a person's.
    methods: Map<String, Value>,
    refuses: Option<StatusCode>,
    /// The bytes it takes in one call, and what it says to more.
    limit: (usize, &'static str),
}

type Shared = Arc<Mutex<Fake>>;

fn recorded(version: &str, file: &str) -> Map<String, Value> {
    let text = fs::read_to_string(format!(
        "{}/tests/fixtures/rtorrent/recorded-{version}/{file}.json",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    serde_json::from_str(&text).unwrap()
}

/// What stands between each `<tag>` and its end.
fn texts(xml: &str, tag: &str) -> Vec<String> {
    let (open, close) = (format!("<{tag}>"), format!("</{tag}>"));
    let parts = xml.split(&open).skip(1);
    let inside = parts.map(|part| part.split_once(&close).unwrap().0);
    inside.map(|text| text.replace("&amp;", "&")).collect()
}

fn xml(value: &Value) -> String {
    match value {
        Value::Array(values) => {
            let values: String = values.iter().map(xml).collect();
            format!("<value><array><data>{values}</data></array></value>")
        }
        Value::Number(number) => format!("<value><i8>{number}</i8></value>"),
        Value::Object(members) => {
            let member =
                |(name, value)| format!("<member><name>{name}</name>{}</member>", xml(value));
            let members: String = members.iter().map(member).collect();
            format!("<value><struct>{members}</struct></value>")
        }
        text => {
            let text = text.as_str().unwrap().replace('&', "&amp;");
            let text = text.replace('<', "&lt;").replace('>', "&gt;");
            format!("<value><string>{text}</string></value>")
        }
    }
}

fn fault(said: &str) -> String {
    format!(
        "<value><struct><member><name>faultCode</name><value><i4>-500</i4></value></member>\
         <member><name>faultString</name><value><string>{said}</string></value></member>\
         </struct></value>"
    )
}

impl Fake {
    fn answer(&mut self, method: &str, params: &[String]) -> Result<Value, String> {
        if let Some((_, said)) = self.fails.filter(|(fails, _)| *fails == method) {
            return Err(said.into());
        }
        let held = params.first().and_then(|id| self.torrents.get(id));
        let read = held.and_then(|held| held.get(method)).cloned();
        if method.starts_with("d.") && read.is_some() {
            return read.ok_or_else(String::new);
        }
        self.calls.push((method.to_owned(), params.to_vec()));
        let no_torrent = || "invalid parameters: info-hash not found".to_owned();
        match method {
            "directory.default" => Ok(json!("/downloads")),
            "method.get" => {
                let method = self.methods.get(&params[1]).cloned();
                method.ok_or("Key not found.".into())
            }
            "load.start" | "load.raw_start" | "load.raw" => {
                if self.reads_adds {
                    let set = |command: &str| {
                        let set = params.iter().find_map(|one| one.strip_prefix(command));
                        json!(set.unwrap().trim_matches('"'))
                    };
                    let one = self.torrents.entry(HASH.to_uppercase()).or_default();
                    one.insert("d.custom1".into(), set("d.custom1.set="));
                    one.insert("d.directory".into(), set("d.directory.set="));
                }
                Ok(json!(0))
            }
            "d.multicall2" => {
                let ids = self.torrents.iter();
                let row = |(id, one): (&String, &Map<String, Value>)| {
                    let asked = params[2..].iter().map(|field| match field.as_str() {
                        "d.hash=" => json!(id),
                        field => one[field.trim_end_matches('=')].clone(),
                    });
                    asked.collect::<Value>()
                };
                Ok(ids.map(row).collect())
            }
            "f.multicall" | "t.multicall" => {
                let held = held.ok_or_else(no_torrent)?;
                let answer = held.get(&format!("{method} {}", params[2]));
                answer
                    .cloned()
                    .ok_or(format!("Command {:?} does not exist.", params[2]))
            }
            "d.close" | "d.check_hash" | "d.start" => held.map(|_| json!(0)).ok_or_else(no_torrent),
            "d.erase" => {
                let gone = self.torrents.remove(&params[0]);
                gone.map(|_| json!(0)).ok_or_else(no_torrent)
            }
            _ if method.starts_with("d.") => Err(no_torrent()),
            _ => Err(format!("Method '{method}' not defined")),
        }
    }
}

async fn answer(State(fake): State<Shared>, headers: HeaderMap, body: String) -> Response {
    let mut fake = fake.lock().unwrap();
    if let Some(status) = fake.refuses {
        return (status, "<html></html>").into_response();
    }
    // `me:hunter2`
    if (headers.get(header::AUTHORIZATION)).is_none_or(|sent| *sent != "Basic bWU6aHVudGVyMg==") {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let sent = &headers[header::CONTENT_TYPE];
    assert_eq!(sent, "text/xml", "0.16 answers nothing else");
    let (limit, said) = fake.limit;
    if body.len() > limit {
        let answer = format!(
            "<methodResponse><fault>{}</fault></methodResponse>",
            fault(said)
        );
        return answer.into_response();
    }
    let method = texts(&body, "methodName").remove(0);
    let texts = texts(&body, "string");
    let answered = if method == "system.multicall" {
        let calls = self::texts(&body, "struct");
        let answers = calls.iter().map(|call| {
            let call = self::texts(call, "string");
            match fake.answer(&call[0], &call[1..]) {
                Ok(value) => xml(&json!([value])),
                Err(said) => fault(&said),
            }
        });
        Ok(format!(
            "<value><array><data>{}</data></array></value>",
            answers.collect::<String>()
        ))
    } else {
        fake.answer(&method, &texts).map(|value| xml(&value))
    };
    let answer = match answered {
        Ok(value) => format!("<params><param>{value}</param></params>"),
        Err(said) => format!("<fault>{}</fault>", fault(&said)),
    };
    format!("<?xml version=\"1.0\"?><methodResponse>{answer}</methodResponse>").into_response()
}

struct Start {
    fake: Shared,
    client: RTorrent,
    /// `/downloads` in rTorrent.
    downloads: PathBuf,
    _dirs: (tempfile::TempDir, tempfile::TempDir),
}

async fn start_with(password: &str) -> Start {
    let fake = Shared::new(Mutex::new(Fake {
        torrents: BTreeMap::new(),
        reads_adds: true,
        fails: None,
        calls: Vec::new(),
        methods: Map::new(),
        refuses: None,
        limit: (524_288, TOO_LARGE[0]),
    }));
    let app = Router::new()
        .route("/RPC2", post(answer))
        .with_state(fake.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await });
    let name = "rtorrent.password";
    let (secrets_dir, secrets) = bowerbird_secrets::testing::secrets_with(&[(name, password)]);
    let dir = tempfile::tempdir().unwrap();
    let downloads = dir.path().canonicalize().unwrap().join("downloads");
    fs::create_dir_all(downloads.join("films")).unwrap();
    let settings: RTorrentSettings = serde_json::from_value(json!({
        "url": url, "username": "me", "password": name,
        "path_mappings": [{"path_in_client": "/downloads", "path_in_bowerbird": downloads}],
    }))
    .unwrap();
    let http = HttpClient::new().unwrap();
    let client = RTorrent::new(settings, http, secrets).unwrap().unwrap();
    Start {
        fake,
        client,
        downloads,
        _dirs: (secrets_dir, dir),
    }
}

impl Start {
    async fn add(&self, link: FetchedLink) -> Result<ClientDownloadId, OperationError> {
        let folder = self.downloads.join("films");
        self.client.add(&release(), link, &folder).await
    }

    fn called(&self, method: &str) -> usize {
        let fake = self.fake.lock().unwrap();
        fake.calls
            .iter()
            .filter(|(called, _)| called == method)
            .count()
    }

    /// rTorrent has [`HASH`] with these answers.
    fn holds(&self, answers: Value) {
        let Value::Object(answers) = answers else {
            panic!("an object")
        };
        let mut fake = self.fake.lock().unwrap();
        fake.torrents.insert(HASH.to_uppercase(), answers);
    }

    fn has(&self) -> bool {
        !self.fake.lock().unwrap().torrents.is_empty()
    }

    /// rTorrent has [`HASH`], with these files in a folder `Film`, on disk too.
    fn holds_files(&self, label: &str, files: &[&str]) {
        for file in files {
            let path = self.downloads.join("films/Film").join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, b"four").unwrap();
        }
        let listed: Vec<_> = files.iter().map(|file| json!([file, 4])).collect();
        self.holds(json!({
            "d.custom1": label, "d.directory": "/downloads/films/Film", "d.is_multi_file": 1,
            "d.is_meta": 0, "f.multicall f.path=": listed,
        }));
    }
}

fn magnet(text: &str) -> FetchedLink {
    FetchedLink::Magnet(FilledLink::received(text))
}

fn link() -> FetchedLink {
    magnet(&format!("magnet:?xt=urn:btih:{HASH}"))
}

fn id() -> ClientDownloadId {
    ClientDownloadId::new(HASH.to_owned())
}

#[tokio::test]
async fn rtorrent_takes_no_folder_that_is_missing() {
    let start = start_with("hunter2").await;
    let missing = start.downloads.join("shows");
    let error = start.client.takes_folder(&missing).await.unwrap_err();
    assert_eq!(ClientState::of(&error), ClientState::Error, "{error:?}");
    let films = start.downloads.join("films");
    start.client.takes_folder(&films).await.unwrap();
}

#[tokio::test]
async fn an_add_carries_its_label_and_the_folder_as_rtorrent_sees_it() {
    let start = start_with("hunter2").await;
    assert_eq!(start.add(link()).await.unwrap(), id());
    let fake = start.fake.lock().unwrap();
    let held = &fake.torrents[&HASH.to_uppercase()];
    assert_eq!(held["d.custom1"], "bowerbird");
    assert_eq!(held["d.directory"], "/downloads/films");
}

/// rTorrent makes none above the one a torrent names.
#[tokio::test]
async fn an_add_makes_the_downloads_own_folder_as_open_as_the_one_it_is_in() {
    let start = start_with("hunter2").await;
    let films = start.downloads.join("films");
    fs::set_permissions(&films, fs::Permissions::from_mode(0o775)).unwrap();
    let own = films.join(HASH);
    for case in ["made", "there"] {
        start.client.add(&release(), link(), &own).await.unwrap();
        let mode = fs::metadata(&own).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o775, "{case}");
        start.fake.lock().unwrap().torrents.clear();
    }

    let nowhere = start.downloads.join("shows").join(HASH);
    let error = (start.client.add(&release(), link(), &nowhere).await).unwrap_err();
    assert_eq!(ClientState::of(&error), ClientState::Error, "{error:?}");
    assert_eq!(start.called("load.start"), 2, "not added");
}

/// An add of a torrent rTorrent has changes nothing there, and answers as any other.
#[tokio::test]
async fn a_torrent_already_held_is_claimed_only_with_the_label() {
    let start = start_with("hunter2").await;
    for (label, outcome) in [
        ("bowerbird", Ok(id())),
        ("films", Err(ErrorKind::Conflict)),
        ("", Err(ErrorKind::Conflict)),
    ] {
        start.holds(json!({"d.custom1": label}));
        let added = start.add(link()).await.map_err(|error| error.kind);
        assert_eq!(added, outcome, "{label:?}");
    }
    assert_eq!(start.called("load.start"), 0);
}

#[tokio::test]
async fn only_what_rtorrent_cannot_read_refuses_the_release() {
    let start = start_with("hunter2").await;
    let v2 = magnet(&format!("magnet:?xt=urn:btmh:1220{}", "ab".repeat(32)));
    let page = FetchedLink::Torrent(TorrentFile(b"<html>".to_vec()));
    for link in [v2, page] {
        let error = start.add(link).await.unwrap_err();
        assert_eq!(error.kind, ErrorKind::InvalidInput, "{error:?}");
    }
    let calls = start.fake.lock().unwrap().calls.len();
    assert_eq!(calls, 0, "one with only a v2 hash ends an older rTorrent");

    // Its own limit, or the web server's. Smaller ones are still added.
    let of = |size| {
        let file = torrent("a.mkv", &bytes("a", size), false);
        FetchedLink::Torrent(TorrentFile(file))
    };
    for said in TOO_LARGE {
        start.fake.lock().unwrap().limit = (2_000, said);
        let error = start.add(of(2_000_000)).await.unwrap_err();
        assert_eq!(error.kind, ErrorKind::InvalidInput, "{error:?}");
        start.add(link()).await.unwrap();
        start.fake.lock().unwrap().torrents.clear();
    }
    start.fake.lock().unwrap().limit.0 = 524_288;

    // It answers an add it cannot use like any other.
    start.fake.lock().unwrap().reads_adds = false;
    let error = start.add(of(100)).await.unwrap_err();
    assert_eq!(error.kind, ErrorKind::InvalidInput, "{error:?}");
}

#[tokio::test]
async fn a_removal_with_files_deletes_what_the_torrent_names_and_nothing_else() {
    let start = start_with("hunter2").await;
    let films = start.downloads.join("films");
    start.holds_files("bowerbird", &["film.mkv", "Sub/film.srt", "Bonus/a.mkv"]);
    // Placed in the Library, as a hard link.
    let library = start.downloads.with_file_name("library.mkv");
    fs::hard_link(films.join("Film/film.mkv"), &library).unwrap();
    fs::write(films.join("Film/Bonus/mine.txt"), b"mine").unwrap();
    fs::write(films.join("other.mkv"), b"other").unwrap();
    start
        .client
        .remove(&id(), RemoveFiles::Delete)
        .await
        .unwrap();
    assert!(!start.has());
    for gone in ["Film/film.mkv", "Film/Sub", "Film/Bonus/a.mkv"] {
        assert!(!films.join(gone).exists(), "{gone}");
    }
    assert_eq!(fs::read(&library).unwrap(), b"four");
    assert_eq!(
        fs::read(films.join("Film/Bonus/mine.txt")).unwrap(),
        b"mine"
    );
    assert!(films.join("other.mkv").exists());

    start.holds_files("bowerbird", &["film.mkv"]);
    start.client.remove(&id(), RemoveFiles::Keep).await.unwrap();
    assert!(!start.has() && films.join("Film/film.mkv").exists());
}

#[tokio::test]
async fn a_removal_leaves_a_foreign_torrent_and_a_path_out_of_the_download() {
    let start = start_with("hunter2").await;
    let film = start.downloads.join("films/Film/film.mkv");
    for label in ["films", ""] {
        start.holds_files(label, &["film.mkv"]);
        let error = start
            .client
            .remove(&id(), RemoveFiles::Delete)
            .await
            .unwrap_err();
        assert_eq!(error.kind, ErrorKind::Conflict, "{error:?}");
        assert!(start.has() && film.exists(), "{label:?}");
    }
    let outside = start.downloads.with_file_name("library");
    fs::create_dir(&outside).unwrap();
    fs::write(outside.join("film.mkv"), b"held").unwrap();
    std::os::unix::fs::symlink(&outside, start.downloads.join("films/Film/link")).unwrap();
    for name in ["link/film.mkv", "../../../library/film.mkv"] {
        start.holds_files("bowerbird", &["film.mkv", name]);
        fs::write(outside.join("film.mkv"), b"held").unwrap();
        start
            .client
            .remove(&id(), RemoveFiles::Delete)
            .await
            .unwrap_err();
        assert!(start.has() && film.exists(), "{name}");
        assert_eq!(
            fs::read(outside.join("film.mkv")).unwrap(),
            b"held",
            "{name}"
        );
    }
}

/// Cut short or refused, a removal is asked for again: the torrent goes last.
#[tokio::test]
async fn a_removal_that_cannot_delete_keeps_the_torrent() {
    let start = start_with("hunter2").await;
    start.holds_files("bowerbird", &["a.mkv", "film.mkv"]);
    let film = start.downloads.join("films/Film/film.mkv");
    // No file, so it is not deleted as one.
    fs::remove_file(&film).unwrap();
    fs::create_dir(&film).unwrap();
    let error = start
        .client
        .remove(&id(), RemoveFiles::Delete)
        .await
        .unwrap_err();
    assert_eq!(error.kind, ErrorKind::Unavailable, "{error:?}");
    assert!(start.has());
    fs::remove_dir(&film).unwrap();
    start
        .client
        .remove(&id(), RemoveFiles::Delete)
        .await
        .unwrap();
    assert!(!start.has() && !film.parent().unwrap().exists());
}

#[tokio::test]
async fn a_magnet_without_its_file_list_has_no_files_and_leaves_none() {
    let start = start_with("hunter2").await;
    let name = format!("{}.meta", HASH.to_uppercase());
    let file = start.downloads.join("films").join(&name);
    fs::write(&file, b"").unwrap();
    start.holds(json!({
        "d.custom1": "bowerbird", "d.directory": "/downloads/films", "d.is_multi_file": 0,
        "d.is_meta": 1, "f.multicall f.path=": [[name, 1]],
    }));
    assert_eq!(start.client.files(&id()).await.unwrap().files, []);
    start
        .client
        .remove(&id(), RemoveFiles::Delete)
        .await
        .unwrap();
    assert!(!start.has() && !file.exists());
}

#[tokio::test]
async fn each_state_of_either_version_reads_as_what_it_is() {
    use DownloadState::{Completed, Downloading, Error, Paused, Queued};
    let start = start_with("hunter2").await;
    for version in VERSIONS {
        let torrents = recorded(version, "torrents");
        for (name, state) in [
            ("magnet", Downloading),
            ("downloading", Downloading),
            ("paused", Paused),
            ("stopped", Paused),
            ("checked", Queued),
            ("seeding", Completed),
            ("finished, stopped", Completed),
            // An older one does not say why it stopped.
            ("no folder", if version == "0.9.8" { Paused } else { Error }),
        ] {
            start.holds(torrents[name].clone());
            let one = start.client.downloads(&[id()]).await.unwrap().remove(0);
            assert_eq!(one.state, state, "{version} {name}: {one:?}");
            assert_eq!(one.client_download_id, id());
            let whole = (one.progress - 1.0).abs() < f32::EPSILON;
            assert_eq!(whole, state == Completed, "{version} {name}: {one:?}");
            // 1 byte is not its size.
            let size = (name != "magnet").then_some(());
            assert_eq!(
                one.figures.total_bytes.map(|_| ()),
                size,
                "{version} {name}"
            );
        }
        let mut paused = torrents["paused"].clone();
        paused["d.message"] = json!("Tracker: [unregistered torrent]");
        start.holds(paused);
        let one = start.client.downloads(&[id()]).await.unwrap().remove(0);
        assert_eq!(one.state, Paused, "{version}: {one:?}");
    }
}

#[tokio::test]
async fn a_stuck_torrent_says_what_its_tracker_said_and_not_the_search_without_one() {
    let start = start_with("hunter2").await;
    for (version, unreachable) in [
        ("0.16.29", "Tracker: Could not connect to server"),
        ("0.9.8", "Tracker: Couldn't connect to server"),
    ] {
        let trackers = recorded(version, "trackers");
        for (name, said) in [
            ("no seeders", "Tracker: no seeders"),
            ("refused", "Tracker: unregistered torrent"),
            ("unreachable", unreachable),
        ] {
            let one = &trackers[name];
            let mut answers = json!({
                "t.multicall t.is_enabled=": one["trackers"], "d.message": one["message"],
            });
            if !one["errors"].is_null() {
                answers["t.multicall t.error_message="] = one["errors"].clone();
            }
            start.holds(answers);
            let why = start.client.why_stuck(&id()).await.unwrap();
            assert_eq!(why.as_deref(), Some(said), "{version} {name}");
        }
    }
}

#[tokio::test]
async fn only_its_own_are_listed_and_only_a_missing_one_reads_as_gone() {
    let start = start_with("hunter2").await;
    let one = |label: &str| {
        let mut one = recorded("0.16.29", "torrents")["seeding"].take();
        one["d.custom1"] = json!(label);
        one
    };
    start.holds(one("films"));
    assert_eq!(start.client.list().await.unwrap(), []);
    start.holds(one("bowerbird"));
    let listed = start.client.list().await.unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].client_download_id, id());
    let other = ClientDownloadId::new("cd".repeat(20));
    let found = start
        .client
        .downloads(&[other.clone(), id()])
        .await
        .unwrap();
    assert_eq!(found, listed);
    let error = start.client.files(&other).await.unwrap_err();
    assert_eq!(error.kind, ErrorKind::NotFound);

    // More than one call carries.
    let many = (0..350).map(|n| {
        let one = one("bowerbird").as_object().unwrap().clone();
        (format!("{n:040X}"), one)
    });
    start.fake.lock().unwrap().torrents.extend(many);
    assert_eq!(start.client.list().await.unwrap().len(), 351);

    // A command it refuses would else read as a torrent that is gone, and be fetched again.
    start.fake.lock().unwrap().fails = Some(("d.ratio", "Command \"d.ratio\" does not exist."));
    let error = start.client.downloads(&[id()]).await.unwrap_err();
    assert_eq!(error.kind, ErrorKind::Unavailable, "{error:?}");
}

#[tokio::test]
async fn a_wrong_password_and_a_page_that_is_no_rtorrent_read_apart() {
    let wrong = start_with("wrong").await;
    let error = wrong.client.list().await.unwrap_err();
    assert_eq!(error.message, UNAUTHORIZED);
    assert_eq!(error.client_state, Some(ClientState::Refused));

    let start = start_with("hunter2").await;
    // nginx with no rTorrent behind it, and some other page.
    let statuses = [
        StatusCode::BAD_GATEWAY,
        StatusCode::PAYLOAD_TOO_LARGE,
        StatusCode::OK,
    ];
    for status in statuses {
        start.fake.lock().unwrap().refuses = Some(status);
        let error = start.client.list().await.unwrap_err();
        assert_eq!(error.kind, ErrorKind::Unavailable, "{error:?}");
        assert_ne!(error.client_state, Some(ClientState::Refused), "{status}");
    }
}

#[tokio::test]
async fn a_label_files_in_the_default_folder_unless_one_is_named() {
    let start = start_with("hunter2").await;
    let downloads = &start.downloads;
    assert_eq!(
        start.client.default_folder().await.unwrap().as_ref(),
        Some(downloads)
    );
    for (name, folder) in [("radarr", ""), ("/downloads/films", "films")] {
        let found = start.client.category_folder(name).await.unwrap();
        assert_eq!(
            found.as_deref(),
            Some(Path::new(&downloads.join(folder))),
            "{name}"
        );
    }
}

/// Another torrent's data goes with a removal that deletes a file it uses.
#[tokio::test]
async fn another_torrent_over_the_same_file_is_found() {
    let start = start_with("hunter2").await;
    let torrent = |label: &str, folder: &str, files: &[&str]| {
        let files: Vec<Value> = files.iter().map(|file| json!([file])).collect();
        let one = json!({"d.custom1": label, "d.directory": folder, "f.multicall f.path=": files});
        one.as_object().unwrap().clone()
    };
    let own = torrent("bowerbird", "/downloads/films/Film", &["a.mkv", "b.srt"]);
    let here = start.downloads.join("films/Film");
    for (case, other, shared) in [
        (
            "another label",
            torrent("films", "/downloads/films/Film", &["c.mkv", "b.srt"]),
            true,
        ),
        (
            "no label",
            torrent("", "/downloads/films", &["Film/a.mkv"]),
            true,
        ),
        (
            "our label",
            torrent("bowerbird", "/downloads/films/Film", &["a.mkv"]),
            true,
        ),
        (
            "by the other path to it",
            torrent("", here.to_str().unwrap(), &["a.mkv"]),
            true,
        ),
        (
            "another folder",
            torrent("", "/downloads/tv/Film", &["a.mkv"]),
            false,
        ),
        (
            "other files",
            torrent("", "/downloads/films/Film", &["c.mkv"]),
            false,
        ),
    ] {
        {
            let mut fake = start.fake.lock().unwrap();
            // More than one request holds, with the one that matters last.
            fake.torrents = (0..150)
                .map(|n| {
                    (
                        format!("0{n}"),
                        torrent("", "/downloads/tv/Film", &["a.mkv"]),
                    )
                })
                .collect();
            fake.torrents.insert(HASH.to_uppercase(), own.clone());
            fake.torrents.insert("FF".into(), other);
        }
        let shares = start.client.shares_files(&id()).await.unwrap();
        assert_eq!(shares, shared, "{case}");
    }
    start.fake.lock().unwrap().fails = Some(("f.multicall", "no such command"));
    start.client.shares_files(&id()).await.unwrap_err();
}

/// As crazymax/rtorrent-rutorrent has them, on 0.16.29 and 0.9.8.
#[tokio::test]
async fn partial_is_refused_while_rtorrent_moves_finished_downloads() {
    let start = start_with("hunter2").await;
    let own = json!({
        "!_timestamp": ["d.timestamp.finished.set_if_z", ["system.time", 0]],
        "!view.complete": "view.filter_download=complete",
        "automovertorrent": "cat=",
        "seedingtimertorrent": "d.custom.set=seedingtime,\"$execute.capture={date,+%s}\"",
        "thistoryrtorrent": "execute.nothrow={sh,-c,\\\"$0\\\" </dev/null >/dev/null 2>&1 &,php,\
            /plugins/history/update.php,2,$d.name=,$d.custom1=,rtorrent}",
    });
    let set = |event: &Value, more: &[(&str, &str)]| {
        let mut fake = start.fake.lock().unwrap();
        fake.methods = Map::new();
        fake.methods
            .insert("event.download.finished".into(), event.clone());
        for (name, text) in more {
            fake.methods.insert((*name).into(), json!(text));
        }
    };
    let with = |key: &str, command: &str| {
        let mut event = own.clone();
        event[key] = json!(command);
        event
    };
    let refuses = async || start.client.refuses_partial().await.unwrap().is_some();
    // A method that moves, called by nothing.
    let mover = "d.directory.set=$argument.1=; execute=mkdir,-p,$argument.1=; \
        execute=mv,-u,$argument.0=,$argument.1=; d.save_full_session=";
    let method = ("d.move_to_complete", mover);
    set(&own, &[method, ("d.loop", "d.loop=")]);
    assert!(!refuses().await);
    set(&with("round", "d.loop="), &[method, ("d.loop", "d.loop=")]);
    assert!(!refuses().await);

    let called = "d.move_to_complete=$d.data_path=,$d.get_finished_dir=";
    set(&with("move_complete", called), &[method]);
    assert!(refuses().await);
    set(&with("mine", "after="), &[("after", called), method]);
    assert!(refuses().await, "two methods deep");
    let autotools = "d.directory_base.set=\"$execute.capture={php,/plugins/autotools/check.php,\
        $d.base_path=}\" ; execute={php,/plugins/autotools/move.php,$d.hash=}";
    set(&with("automovertorrent", autotools), &[]);
    assert!(refuses().await, "ruTorrent's own");

    start.fake.lock().unwrap().fails = Some(("method.get", "not allowed"));
    start.client.refuses_partial().await.unwrap_err();
}

/// Stopped, then checked; only `start` starts it, and one that is gone is not found.
#[tokio::test]
async fn a_torrent_goes_over_files_stopped_and_checked() {
    let start = start_with("hunter2").await;
    let made = TorrentFile(torrent("a.mkv", &bytes("a", 100), false));
    let folder = start.downloads.join("films");
    // The fake adds every torrent under one id, so this one is not found.
    let refused = (start.client.add_over_files(&release(), &made, &folder)).await;
    assert_eq!(refused.unwrap_err().kind, ErrorKind::InvalidInput);
    assert_eq!(
        (start.called("load.raw"), start.called("load.raw_start")),
        (1, 0)
    );
    assert_eq!(start.called("d.check_hash"), 0, "none to check");

    let Some(TorrentHashes::V1(hash)) = TorrentHashes::of(&made.0) else {
        panic!("a v1 torrent")
    };
    let mut held = Map::new();
    held.insert("d.custom1".into(), json!("bowerbird"));
    let own = hash.as_str().to_uppercase();
    start.fake.lock().unwrap().torrents.insert(own, held);
    let added = (start.client.add_over_files(&release(), &made, &folder)).await;
    assert_eq!(added.unwrap().as_str(), hash.as_str());
    assert_eq!(start.called("load.raw"), 1, "held already");
    assert_eq!(start.called("d.check_hash"), 1);

    start.client.check_again(&id()).await.unwrap();
    assert_eq!(start.called("d.check_hash"), 2);
    assert_eq!(start.called("d.start"), 0);
    start.client.start(&id()).await.unwrap();
    assert_eq!(start.called("d.start"), 1);
    start.fake.lock().unwrap().torrents.clear();
    for gone in [
        start.client.start(&id()).await,
        start.client.check_again(&id()).await,
    ] {
        assert_eq!(gone.unwrap_err().kind, ErrorKind::NotFound);
    }
}
