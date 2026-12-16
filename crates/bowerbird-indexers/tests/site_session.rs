//! A form Tracker's Site session across a restart (#1799): the stand-in site counts its
//! sign-ins, and each restart builds the Indexers again on the same Store and key.
#![allow(clippy::unwrap_used, reason = "test helpers; a failure should be loud")]
#![allow(clippy::disallowed_methods, reason = "the test reads the Store's file")]

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{AppendHeaders, IntoResponse};
use axum::routing::{get, post};
use bowerbird_core::id::{IndexerId, TrackerScriptId, UserId};
use bowerbird_core::plugin::FeedPage;
use bowerbird_core::{CallContext, Caller, EventBus, OperationError, Registry};
use bowerbird_http::HttpClient;
use bowerbird_indexers::{
    IndexerScripts, Indexers, SIGN_INS_PER_DAY, TABLES, Tracker, TrackerScript,
};
use bowerbird_script::{ScriptHost, ScriptLimits};
use bowerbird_secrets::{Plaintext, SecretName, Secrets};
use bowerbird_store::Store;
use serde_json::{Value, json};
use tokio::sync::watch;

const SCRIPT: &str = r#"
sign_in: [form]
session_cookie: sid
source: |
  fn login(sign_in) {
      if sign_in.response == () {
          return #{ method: "POST", url: url(sign_in.url, "login"),
                    form: #{ user: access("username"), pass: access("password") } };
      }
      ()
  }
  fn feed_request(feed) { #{ url: url(feed.url, "feed") } }
  fn parse(response) {
      if response.status == 403 { throw signed_out("the session ended"); }
      #{ listings: [] }
  }
"#;

/// The sessions the site issued and still accepts, and its sign-ins so far.
#[derive(Default)]
struct Site {
    live: BTreeSet<String>,
    sign_ins: usize,
    /// Accepts no session it issues.
    ends_every_session: bool,
}

type Shared = Arc<Mutex<Site>>;

async fn stand_in() -> (String, Shared) {
    let site = Shared::default();
    let signs_in = Arc::clone(&site);
    let feeds = Arc::clone(&site);
    let app = Router::new()
        .route(
            "/login",
            post(move || async move {
                let mut site = signs_in.lock().unwrap();
                site.sign_ins += 1;
                let sid = format!("made-up-session-{:04}", site.sign_ins);
                if !site.ends_every_session {
                    site.live.insert(sid.clone());
                }
                AppendHeaders([("set-cookie", format!("sid={sid}; Path=/"))]).into_response()
            }),
        )
        .route(
            "/feed",
            get(move |headers: HeaderMap| async move {
                let sid = (headers.get("cookie").and_then(|v| v.to_str().ok()))
                    .and_then(|cookie| cookie.strip_prefix("sid="))
                    .map(str::to_owned);
                let live = sid.is_some_and(|sid| feeds.lock().unwrap().live.contains(&sid));
                let status = if live {
                    StatusCode::OK
                } else {
                    StatusCode::FORBIDDEN
                };
                (status, "[]").into_response()
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await });
    (url, site)
}

/// One instance's folders: its Store and its Secrets with their key.
struct Folders {
    _dir: tempfile::TempDir,
    db: PathBuf,
    key: PathBuf,
    secrets: PathBuf,
}

impl Folders {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let (key, secrets) = (dir.path().join("key"), dir.path().join("secrets"));
        std::fs::create_dir(&key).unwrap();
        std::fs::create_dir(&secrets).unwrap();
        let folders = Self {
            db: dir.path().join("bowerbird.db"),
            key,
            secrets,
            _dir: dir,
        };
        folders.set("username", "ada");
        folders.set("password", "correct horse");
        folders
    }

    fn set(&self, name: &str, value: &str) {
        let secrets = Secrets::open(&self.key, &self.secrets).unwrap();
        let name = SecretName::try_new(name).unwrap();
        secrets
            .set_blocking(&name, &Plaintext::new(value.to_owned()))
            .unwrap();
    }

    /// Kept sessions in the Store.
    fn kept(&self) -> i64 {
        let connection = rusqlite::Connection::open(&self.db).unwrap();
        connection
            .query_row("SELECT count(*) FROM indexer_site_session", [], |row| {
                row.get(0)
            })
            .unwrap()
    }
}

/// A started instance: the Indexers, with Tracker `td` in Config unless `removed`.
struct Instance {
    indexers: Arc<Indexers>,
    _config: watch::Sender<Arc<BTreeMap<IndexerId, Tracker>>>,
}

impl Instance {
    fn start(folders: &Folders, url: &str, with_td: bool) -> Self {
        let mut host = ScriptHost::new(ScriptLimits::default());
        bowerbird_indexers::register_host_functions(host.engine_mut());
        let script: TrackerScript = serde_saphyr::from_str(SCRIPT).unwrap();
        let scripts = BTreeMap::from([(TrackerScriptId::new("form"), script)]);
        let scripts = IndexerScripts::new(watch::channel(Arc::new(scripts)).1);
        let tracker: Tracker = serde_json::from_value(json!({
            "script": "form",
            "url": url,
            "rate_limit": {"calls": "6000/m", "burst": 100},
            "access": {"username": "username", "password": "password"},
        }))
        .unwrap();
        let items = if with_td {
            BTreeMap::from([(IndexerId::new("two"), tracker)])
        } else {
            BTreeMap::new()
        };
        let (config, receiver) = watch::channel(Arc::new(items));
        let indexers = Indexers::new(
            receiver,
            scripts,
            Arc::new(host),
            HttpClient::new().unwrap(),
            Secrets::open(&folders.key, &folders.secrets).unwrap(),
            Store::open(folders.db.clone(), &[TABLES]).unwrap(),
        );
        Self {
            indexers: Arc::new(indexers),
            _config: config,
        }
    }

    async fn poll(&self) {
        self.feed().await.unwrap();
    }

    async fn feed(&self) -> Result<FeedPage, OperationError> {
        let id = IndexerId::new("two");
        let tracker = self.indexers.get(&id).unwrap();
        let indexer = self.indexers.script_indexer(&id, &tracker).unwrap();
        bowerbird_core::plugin::IndexerProtocol::feed_page(&indexer, None).await
    }

    async fn standing(&self) -> String {
        let mut registry = Registry::default();
        bowerbird_indexers::register(&mut registry, &self.indexers, &EventBus::default(), 10)
            .unwrap();
        let context = CallContext {
            caller: Caller::User(UserId::generate()),
        };
        let answer: Value = registry
            .call(context, "tracker_list", json!({}))
            .await
            .unwrap();
        answer["trackers"][0]["standing"]
            .as_str()
            .unwrap()
            .to_owned()
    }
}

fn sign_ins(site: &Shared) -> usize {
    site.lock().unwrap().sign_ins
}

/// Waits for the start's cleanup, which runs beside the first calls.
async fn until_kept(folders: &Folders, kept: i64) {
    let settled = tokio::time::timeout(Duration::from_secs(5), async {
        while folders.kept() != kept {
            tokio::task::yield_now().await;
        }
    })
    .await;
    assert!(settled.is_ok(), "kept sessions: {}", folders.kept());
}

#[tokio::test]
async fn a_restart_with_a_live_session_costs_no_sign_in() {
    let (url, site) = stand_in().await;
    let folders = Folders::new();
    let first = Instance::start(&folders, &url, true);
    first.poll().await;
    first.poll().await;
    assert_eq!(sign_ins(&site), 1);
    drop(first);

    let restarted = Instance::start(&folders, &url, true);
    assert_eq!(restarted.standing().await, "signed_in", "before any call");
    restarted.poll().await;
    assert_eq!(sign_ins(&site), 1, "the kept session was used");
}

#[tokio::test]
async fn a_kept_session_the_site_ended_costs_one_sign_in() {
    let (url, site) = stand_in().await;
    let folders = Folders::new();
    Instance::start(&folders, &url, true).poll().await;
    site.lock().unwrap().live.clear();

    let restarted = Instance::start(&folders, &url, true);
    restarted.poll().await;
    restarted.poll().await;
    assert_eq!(sign_ins(&site), 2);
}

#[tokio::test]
async fn a_kept_session_made_with_another_password_is_dropped() {
    let (url, site) = stand_in().await;
    let folders = Folders::new();
    Instance::start(&folders, &url, true).poll().await;
    folders.set("password", "another horse");

    let restarted = Instance::start(&folders, &url, true);
    assert_eq!(restarted.standing().await, "none");
    restarted.poll().await;
    assert_eq!(sign_ins(&site), 2);
}

/// Config leaves a Tracker out when it is removed, and when a Secret it names is no
/// longer set.
#[tokio::test]
async fn a_tracker_left_out_of_config_loses_its_kept_session() {
    let (url, site) = stand_in().await;
    let folders = Folders::new();
    Instance::start(&folders, &url, true).poll().await;
    assert_eq!(folders.kept(), 1);

    let without = Instance::start(&folders, &url, false);
    until_kept(&folders, 0).await;
    drop(without);

    let back = Instance::start(&folders, &url, true);
    assert_eq!(back.standing().await, "none");
    back.poll().await;
    assert_eq!(sign_ins(&site), 2);
}

#[tokio::test]
async fn a_kept_session_is_unreadable_without_the_key() {
    let (url, site) = stand_in().await;
    let folders = Folders::new();
    Instance::start(&folders, &url, true).poll().await;
    assert_eq!(folders.kept(), 1);
    let plain = b"made-up-session-0001";
    for entry in std::fs::read_dir(folders.db.parent().unwrap()).unwrap() {
        let path = entry.unwrap().path();
        if path.is_file() {
            let bytes = std::fs::read(&path).unwrap();
            let found = bytes.windows(plain.len()).any(|window| window == plain);
            assert!(!found, "the session in plain text in {}", path.display());
        }
    }

    let mut new_key = Folders::new();
    new_key.db.clone_from(&folders.db);
    let restarted = Instance::start(&new_key, &url, true);
    assert_eq!(restarted.standing().await, "none");
    restarted.poll().await;
    assert_eq!(sign_ins(&site), 2);
}

/// A site that ends every session gets its day's sign-ins once, however often Bowerbird
/// restarts. Not on the paused clock: idle on the stand-in's socket, it fires the HTTP
/// timeouts.
#[tokio::test]
async fn a_restart_keeps_the_days_sign_ins() {
    let (url, site) = stand_in().await;
    site.lock().unwrap().ends_every_session = true;
    let folders = Folders::new();
    for _ in 0..3 {
        let instance = Instance::start(&folders, &url, true);
        for _ in 0..3 {
            let refused = instance.feed().await.unwrap_err();
            assert!(refused.message.starts_with("signed out"), "{refused}");
        }
    }
    assert_eq!(sign_ins(&site), usize::try_from(SIGN_INS_PER_DAY).unwrap());
}
