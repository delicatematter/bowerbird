//! The built binary served against the Stubs, driven over REST: a Want goes from
//! want_add to a placed file with nothing faked inside Bowerbird.
#![allow(clippy::unwrap_used, reason = "test helpers; a failure should be loud")]

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use bowerbird_stubs::{QbittorrentStubSettings, StubSettings, Stubs};
use serde_json::{Value, json};

/// The engine polls each second, so a Want needs a few polls from add to placed.
const PLACED_WITHIN: Duration = Duration::from_secs(20);

struct Bowerbird {
    child: Child,
    url: String,
    http: reqwest::Client,
    dir: PathBuf,
}

impl Drop for Bowerbird {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Bowerbird {
    async fn start(dir: &Path) -> Self {
        let stubs = Stubs::start(StubSettings {
            host: [127, 0, 0, 1].into(),
            tmdb_port: 0,
            torznab_port: 0,
            qbittorrent_port: 0,
            qbittorrent: QbittorrentStubSettings {
                downloads: dir.join("downloads"),
                min_duration: Duration::from_millis(10),
                max_duration: Duration::from_millis(50),
            },
        })
        .await
        .unwrap();
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let write = |path: &str, body: &str| {
            let path = dir.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, body).unwrap();
        };
        write("tmdb_key", "any-key\n");
        let data = dir.display();
        write(
            "settings.yaml",
            &format!(
                "paths: {{data_dir: '{data}'}}
serve: {{listen: '127.0.0.1:{port}'}}
http: {{per_host_interval_ms: 0}}
observability: {{log_level: warn}}
tmdb: {{url: '{tmdb}', api_key: {{file: '{data}/tmdb_key'}}}}
qbittorrent: {{url: '{qbittorrent}', save_path: '{data}/downloads'}}
engine: {{shadow: false, poll_interval_seconds: 1, start_spacing_seconds: 0}}
",
                tmdb = stubs.tmdb_url(),
                qbittorrent = stubs.qbittorrent_url(),
            ),
        );
        write(
            "config/indexers/stubs.yaml",
            &format!("url: '{}'\n", stubs.torznab_url()),
        );
        for library in ["films", "shows"] {
            write(
                &format!("config/libraries/{library}.yaml"),
                &format!("path: '{data}/{library}'\nstorage: {{filesystem: plain}}\n"),
            );
        }
        let child = Command::new(env!("CARGO_BIN_EXE_bowerbird"))
            .args(["serve", "--settings"])
            .arg(dir.join("settings.yaml"))
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let bowerbird = Self {
            child,
            url: format!("http://127.0.0.1:{port}"),
            http: reqwest::Client::new(),
            dir: dir.to_owned(),
        };
        let started = Instant::now();
        while bowerbird
            .http
            .get(format!("{}/livez", bowerbird.url))
            .send()
            .await
            .is_err()
        {
            assert!(started.elapsed() < Duration::from_secs(10), "never served");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        bowerbird
    }

    async fn call(&self, name: &str, input: Value) -> Value {
        let response = self
            .http
            .post(format!("{}/api/v1/operations/{name}", self.url))
            .json(&input)
            .send()
            .await
            .unwrap();
        let status = response.status();
        let body: Value = response.json().await.unwrap();
        assert!(status.is_success(), "{name}: {status} {body}");
        body
    }

    /// The Want once every Part it covers is `available`.
    async fn placed(&self, want_id: &Value) -> Value {
        let started = Instant::now();
        loop {
            let got = self.call("want_get", json!({"want_id": want_id})).await;
            let parts: Vec<&Value> = got["seasons"]
                .as_array()
                .unwrap()
                .iter()
                .flat_map(|season| season["parts"].as_array().unwrap())
                .filter(|part| part["state"] != "skipped")
                .collect();
            if !parts.is_empty() && parts.iter().all(|part| part["state"] == "available") {
                return got;
            }
            assert!(
                started.elapsed() < PLACED_WITHIN,
                "not placed in time: {got:#}"
            );
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    async fn media_files(&self, title_id: &Value) -> Vec<String> {
        let title = self.call("title_get", json!({"title_id": title_id})).await;
        let files = title["media_files"].as_array().unwrap();
        files
            .iter()
            .map(|file| file["path"].as_str().unwrap().to_owned())
            .collect()
    }
}

#[tokio::test]
async fn a_film_want_is_placed_from_the_stubs() {
    let dir = tempfile::tempdir().unwrap();
    let bowerbird = Bowerbird::start(dir.path()).await;
    let add = json!({"kind": "film", "name": "Dune", "year": 2021,
                     "profile_id": "1080p", "library_id": "films"});
    let want = bowerbird.call("want_add", add).await;
    assert_eq!(want["state"], "pending", "{want}");

    let placed = bowerbird.placed(&want["id"]).await;
    assert_eq!(placed["want"]["state"], "fulfilled", "{placed:#}");
    let files = bowerbird.media_files(&placed["want"]["title"]["id"]).await;
    // The built-in 1080p Profile takes the BluRay over the WEB-DLs and the HC WEBRip.
    assert_eq!(files, ["Dune (2021)/Dune (2021) [Bluray-1080p].mkv"]);
    assert!(bowerbird.dir.join("films").join(&files[0]).is_file());
}

#[tokio::test]
async fn a_show_episode_want_is_placed_from_the_stubs() {
    let dir = tempfile::tempdir().unwrap();
    let bowerbird = Bowerbird::start(dir.path()).await;
    let add = json!({"kind": "series", "name": "Breaking Bad",
                     "scope": {"selection": {"parts": [{"season": 1, "number": 1}]}, "future": false},
                     "profile_id": "1080p", "library_id": "shows"});
    let want = bowerbird.call("want_add", add).await;

    let placed = bowerbird.placed(&want["id"]).await;
    assert_eq!(placed["want"]["state"], "fulfilled", "{placed:#}");
    let files = bowerbird.media_files(&placed["want"]["title"]["id"]).await;
    assert_eq!(files.len(), 1, "{files:?}");
    assert!(files[0].contains("S01E01"), "{files:?}");
    assert!(bowerbird.dir.join("shows").join(&files[0]).is_file());
}

#[tokio::test]
async fn an_anime_episode_is_searched_by_its_absolute_number() {
    let dir = tempfile::tempdir().unwrap();
    let bowerbird = Bowerbird::start(dir.path()).await;
    // S02E03 follows season 1's 25 episodes: the Indexer is asked for `Attack on Titan 28`.
    let add = json!({"kind": "anime", "name": "Attack on Titan",
                     "scope": {"selection": {"parts": [{"season": 2, "number": 3}]}, "future": false},
                     "profile_id": "1080p", "library_id": "shows"});
    let want = bowerbird.call("want_add", add).await;

    let placed = bowerbird.placed(&want["id"]).await;
    let files = bowerbird.media_files(&placed["want"]["title"]["id"]).await;
    assert_eq!(files.len(), 1, "{files:?}");
    assert!(files[0].contains("S02E03"), "{files:?}");
}
