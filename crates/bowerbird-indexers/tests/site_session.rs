//! A form Tracker's Site session, kept in memory alone, and its day's sign-ins across
//! a restart: the stand-in site counts its sign-ins, and each restart builds the
//! Indexers again on the same Store and key.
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
use base64::Engine as _;
use bowerbird_core::id::{AdapterId, IndexerId, UserId};
use bowerbird_core::plugin::FeedPage;
use bowerbird_core::store::Store;
use bowerbird_core::words::UNAUTHORIZED;
use bowerbird_core::{Access, CallContext, Caller, EventBus, OperationError, Registry};
use bowerbird_http::HttpClient;
use bowerbird_indexers::script::{ScriptHost, ScriptLimits};
use bowerbird_indexers::{Adapter, Adapters, Indexers, SIGN_INS_PER_DAY, TABLES, Tracker};
use bowerbird_secrets::{Plaintext, SecretName, Secrets};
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
    /// Answers a sign-in without the `sid` cookie, as a wrong password does.
    refuses_sign_ins: bool,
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
                if site.refuses_sign_ins {
                    return AppendHeaders([("set-cookie", "uid=made-up-user; Path=/".to_owned())])
                        .into_response();
                }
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

    /// Rows of the day's sign-ins in the Store.
    fn sign_in_rows(&self) -> i64 {
        let connection = rusqlite::Connection::open(&self.db).unwrap();
        connection
            .query_row("SELECT count(*) FROM indexer_site_session", [], |row| {
                row.get(0)
            })
            .unwrap()
    }

    /// What Tracker `id`'s row seals, opened as `DaysSignIns::seal` binds it.
    fn sealed_of(&self, id: &str) -> String {
        let connection = rusqlite::Connection::open(&self.db).unwrap();
        let body: String = connection
            .query_row(
                "SELECT body FROM indexer_site_session WHERE indexer_id = ?1",
                [id],
                |row| row.get(0),
            )
            .unwrap();
        let body: Value = serde_json::from_str(&body).unwrap();
        let sealed = base64::engine::general_purpose::STANDARD
            .decode(body["sealed"].as_str().unwrap())
            .unwrap();
        let access = Access::default()
            .with("password", "correct horse")
            .with("username", "ada");
        let associated = format!("indexer_site_session\0{id}\0{}", access.hash_input());
        let secrets = Secrets::open(&self.key, &self.secrets).unwrap();
        let opened = secrets.open_value(associated.as_bytes(), &sealed).unwrap();
        opened.expose().to_owned()
    }

    /// Whether Tracker `id` has a row of sign-ins in the Store.
    fn has_sign_ins(&self, id: &str) -> bool {
        let connection = rusqlite::Connection::open(&self.db).unwrap();
        connection
            .query_row(
                "SELECT count(*) FROM indexer_site_session WHERE indexer_id = ?1",
                [id],
                |row| row.get::<_, i64>(0),
            )
            .unwrap()
            == 1
    }
}

type Files = Arc<Mutex<BTreeSet<IndexerId>>>;

/// A started instance: the Indexers over a Config the test sets.
struct Instance {
    indexers: Arc<Indexers>,
    url: String,
    config: watch::Sender<Arc<BTreeMap<IndexerId, Tracker>>>,
    adapters: watch::Sender<Arc<BTreeMap<AdapterId, Adapter>>>,
    files: Files,
}

fn ids(ids: &[&str]) -> BTreeSet<IndexerId> {
    ids.iter().map(|id| IndexerId::new(*id)).collect()
}

/// A form Tracker at `url` for each of `loaded`.
fn items(url: &str, loaded: &[&str]) -> Arc<BTreeMap<IndexerId, Tracker>> {
    items_on(url, loaded, "form")
}

/// A Tracker at `url` on `adapter` for each of `loaded`.
fn items_on(url: &str, loaded: &[&str], adapter: &str) -> Arc<BTreeMap<IndexerId, Tracker>> {
    let tracker: Tracker = serde_json::from_value(json!({
        "adapter": adapter,
        "url": url, "username": "username", "password": "password",
        "rate_limit": {"calls": "6000/m", "at_once": 100},
    }))
    .unwrap();
    let items = ids(loaded).into_iter().map(|id| (id, tracker.clone()));
    Arc::new(items.collect())
}

impl Instance {
    /// With Tracker `site` in Config, or none.
    fn start(folders: &Folders, url: &str, with_site: bool) -> Self {
        let site: &[&str] = if with_site { &["site"] } else { &[] };
        Self::with(folders, url, site, site)
    }

    /// The Trackers `loaded`, and those with a file in Config: a file that fails to load is
    /// in `files` alone.
    fn with(folders: &Folders, url: &str, loaded: &[&str], files: &[&str]) -> Self {
        let mut host = ScriptHost::new(ScriptLimits::default());
        bowerbird_indexers::register_host_functions(host.engine_mut());
        let adapter: Adapter = serde_saphyr::from_str(SCRIPT).unwrap();
        // `form-copy` is a duplicate: the same code under another id.
        let adapters = BTreeMap::from([
            (AdapterId::new("form"), adapter.clone()),
            (AdapterId::new("form-copy"), adapter),
        ]);
        let (adapter_config, adapters) = watch::channel(Arc::new(adapters));
        let adapters = Adapters::new(adapters);
        let (config, receiver) = watch::channel(items(url, loaded));
        let files: Files = Arc::new(Mutex::new(ids(files)));
        let on_disk = Arc::clone(&files);
        let indexers = Indexers::new(
            receiver,
            adapters,
            Arc::new(host),
            HttpClient::new().unwrap(),
            Secrets::open(&folders.key, &folders.secrets).unwrap(),
            Store::open(folders.db.clone(), &[TABLES]).unwrap(),
            Arc::new(move || Some(on_disk.lock().unwrap().clone())),
        );
        Self {
            indexers: Arc::new(indexers),
            url: url.to_owned(),
            config,
            adapters: adapter_config,
            files,
        }
    }

    /// A save: Config now loads `loaded`, and holds a file for each of `files`.
    fn save(&self, loaded: &[&str], files: &[&str]) {
        *self.files.lock().unwrap() = ids(files);
        self.config.send_replace(items(&self.url, loaded));
    }

    /// A save of `form` with other code.
    fn edit_form(&self) {
        let edited = SCRIPT.replace("#{ listings: [] }", "#{ listings: [], next: () }");
        let adapter: Adapter = serde_saphyr::from_str(&edited).unwrap();
        self.adapters.send_modify(|adapters| {
            Arc::make_mut(adapters).insert(AdapterId::new("form"), adapter);
        });
    }

    /// A save that switches `site` to `adapter`, keeping its Access.
    fn switch(&self, adapter: &str) {
        self.config
            .send_replace(items_on(&self.url, &["site"], adapter));
    }

    async fn poll(&self) {
        self.feed().await.unwrap();
    }

    async fn feed(&self) -> Result<FeedPage, OperationError> {
        self.feed_of("site").await
    }

    async fn feed_of(&self, id: &str) -> Result<FeedPage, OperationError> {
        let id = IndexerId::new(id);
        let tracker = self.indexers.get(&id).unwrap();
        let indexer = self.indexers.adapter_indexer(&id, &tracker).unwrap();
        bowerbird_core::plugin::IndexerProtocol::feed_page(&indexer, None).await
    }

    async fn standing(&self) -> String {
        let mut registry = Registry::default();
        bowerbird_indexers::register(
            &mut registry,
            &self.indexers,
            &EventBus::default(),
            10,
            Arc::new(|_| Box::pin(async {})),
            bowerbird_settings::config::no_source(),
        )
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
async fn until_sign_in_rows(folders: &Folders, rows: i64) {
    let settled = tokio::time::timeout(Duration::from_secs(5), async {
        while folders.sign_in_rows() != rows {
            tokio::task::yield_now().await;
        }
    })
    .await;
    assert!(settled.is_ok(), "sign-in rows: {}", folders.sign_in_rows());
}

/// A sign-in's session is never stored. A restart signs in at the first call that
/// needs the Tracker, not at start, and once for ten calls waiting on it.
#[tokio::test]
async fn a_restart_signs_in_once_at_first_need_however_many_wait() {
    let (url, site) = stand_in().await;
    let folders = Folders::new();
    let first = Instance::start(&folders, &url, true);
    first.poll().await;
    first.poll().await;
    assert_eq!(sign_ins(&site), 1);
    assert_eq!(
        folders.sealed_of("site"),
        "{}",
        "the Store keeps no session"
    );
    drop(first);

    let restarted = Arc::new(Instance::start(&folders, &url, true));
    assert_eq!(restarted.standing().await, "none", "before any call");
    assert_eq!(sign_ins(&site), 1, "no sign-in at start");
    let mut waiting = tokio::task::JoinSet::new();
    for _ in 0..10 {
        let restarted = Arc::clone(&restarted);
        waiting.spawn(async move { restarted.poll().await });
    }
    waiting.join_all().await;
    assert_eq!(sign_ins(&site), 2);
    assert_eq!(restarted.standing().await, "signed_in");
}

#[tokio::test]
async fn a_session_the_site_ended_costs_one_sign_in() {
    let (url, site) = stand_in().await;
    let folders = Folders::new();
    let instance = Instance::start(&folders, &url, true);
    instance.poll().await;
    site.lock().unwrap().live.clear();

    instance.poll().await;
    instance.poll().await;
    assert_eq!(sign_ins(&site), 2);
}

#[tokio::test]
async fn a_session_made_with_another_password_is_dropped() {
    let (url, site) = stand_in().await;
    let folders = Folders::new();
    let instance = Instance::start(&folders, &url, true);
    instance.poll().await;
    folders.set("password", "another horse");

    assert_eq!(instance.standing().await, "none");
    instance.poll().await;
    assert_eq!(sign_ins(&site), 2);
}

/// Its file removed while Bowerbird was stopped.
#[tokio::test]
async fn a_tracker_left_out_of_config_loses_its_days_sign_ins() {
    let (url, site) = stand_in().await;
    let folders = Folders::new();
    Instance::start(&folders, &url, true).poll().await;
    assert_eq!(folders.sign_in_rows(), 1);

    let without = Instance::start(&folders, &url, false);
    until_sign_in_rows(&folders, 0).await;
    drop(without);

    let back = Instance::start(&folders, &url, true);
    assert_eq!(back.standing().await, "none");
    back.poll().await;
    assert_eq!(sign_ins(&site), 2);
}

/// `gone`'s file is removed and `site`'s fails to load. Fixing `site` costs no sign-in.
#[tokio::test]
async fn a_tracker_file_that_fails_to_load_keeps_its_session() {
    let (url, site) = stand_in().await;
    let folders = Folders::new();
    let both = &["gone", "site"];
    let instance = Instance::with(&folders, &url, both, both);
    instance.poll().await;
    instance.feed_of("gone").await.unwrap();
    assert_eq!(sign_ins(&site), 2);

    instance.save(&[], &["site"]);
    // One delete drops every forgotten row: `gone`'s going proves the cleanup ran.
    let cleaned = tokio::time::timeout(Duration::from_secs(5), async {
        while folders.has_sign_ins("gone") {
            tokio::task::yield_now().await;
        }
    });
    assert!(cleaned.await.is_ok(), "gone's row was kept");
    assert!(folders.has_sign_ins("site"), "site's row was forgotten");

    instance.save(&["site"], &["site"]);
    assert_eq!(instance.standing().await, "signed_in");
    instance.poll().await;
    assert_eq!(sign_ins(&site), 2, "fixing the file cost a sign-in");
}

#[tokio::test]
async fn a_tracker_deleted_by_a_save_loses_its_session() {
    let (url, _site) = stand_in().await;
    let folders = Folders::new();
    let instance = Instance::start(&folders, &url, true);
    instance.poll().await;
    assert_eq!(folders.sign_in_rows(), 1);

    instance.save(&[], &[]);
    until_sign_in_rows(&folders, 0).await;
}

/// A site that ends every session gets its day's sign-ins once, and the first start's,
/// however often Bowerbird restarts. Not on the paused clock: idle on the stand-in's socket,
/// it fires the HTTP timeouts.
#[tokio::test]
async fn a_restart_keeps_the_days_sign_ins() {
    let (url, site) = stand_in().await;
    site.lock().unwrap().ends_every_session = true;
    let folders = Folders::new();
    for _ in 0..3 {
        let instance = Instance::start(&folders, &url, true);
        for _ in 0..3 {
            let refused = instance.feed().await.unwrap_err();
            assert!(
                [UNAUTHORIZED, SPENT].contains(&refused.message.as_str()),
                "{refused}"
            );
        }
    }
    assert_eq!(
        sign_ins(&site),
        usize::try_from(SIGN_INS_PER_DAY).unwrap() + 1
    );
}

const SPENT: &str = "signed out: today's 3 sign-ins are spent";

/// The site ends the session while Bowerbird runs; the next poll signs in again.
async fn ended_and_polled(instance: &Instance, site: &Shared) -> Result<FeedPage, OperationError> {
    site.lock().unwrap().live.clear();
    instance.feed().await
}

/// A start's sign-in uses none of the day's. Five starts, then the day's three.
#[tokio::test]
async fn a_starts_sign_in_is_free() {
    let (url, site) = stand_in().await;
    let folders = Folders::new();
    for _ in 0..5 {
        Instance::start(&folders, &url, true).poll().await;
    }
    let instance = Instance::start(&folders, &url, true);
    instance.poll().await;
    for _ in 0..SIGN_INS_PER_DAY {
        ended_and_polled(&instance, &site).await.unwrap();
    }
    assert_eq!(
        sign_ins(&site),
        6 + usize::try_from(SIGN_INS_PER_DAY).unwrap()
    );
}

/// Every sign-in after the start's counts. The Warning says the day's are spent, never
/// why: the site did not end the start's session.
#[tokio::test]
async fn three_counted_sign_ins_hold() {
    let (url, site) = stand_in().await;
    let folders = Folders::new();
    let instance = Instance::start(&folders, &url, true);
    instance.poll().await;
    for _ in 0..SIGN_INS_PER_DAY {
        ended_and_polled(&instance, &site).await.unwrap();
    }
    let spent = ended_and_polled(&instance, &site).await.unwrap_err();
    assert_eq!(spent.message, SPENT);
    let before = sign_ins(&site);
    let spent = instance.feed().await.unwrap_err();
    assert_eq!(spent.message, SPENT);
    let hint = spent.hint.unwrap_or_default();
    assert!(
        hint.contains("00:00 UTC") && !hint.contains("ended"),
        "{hint}"
    );
    assert_eq!(sign_ins(&site), before, "a held tracker signed in");
}

/// A start after the day's are spent signs in nothing, not even its own sign-in.
#[tokio::test]
async fn a_hold_stands_across_a_start() {
    let (url, site) = stand_in().await;
    let folders = Folders::new();
    let instance = Instance::start(&folders, &url, true);
    instance.poll().await;
    for _ in 0..=SIGN_INS_PER_DAY {
        let _ = ended_and_polled(&instance, &site).await;
    }
    drop(instance);
    let before = sign_ins(&site);

    let restarted = Instance::start(&folders, &url, true);
    restarted.feed().await.unwrap_err();
    assert_eq!(sign_ins(&site), before);
}

/// One counted in the first run leaves two after a start.
#[tokio::test]
async fn the_count_survives_a_start() {
    let (url, site) = stand_in().await;
    let folders = Folders::new();
    let first = Instance::start(&folders, &url, true);
    first.poll().await;
    ended_and_polled(&first, &site).await.unwrap();
    drop(first);

    let restarted = Instance::start(&folders, &url, true);
    restarted.poll().await;
    for _ in 1..SIGN_INS_PER_DAY {
        ended_and_polled(&restarted, &site).await.unwrap();
    }
    let spent = ended_and_polled(&restarted, &site).await.unwrap_err();
    assert_eq!(spent.message, SPENT);
}

/// BEHAVIORS 3.8: the old Adapter's session is not the new one's.
#[tokio::test]
async fn switching_a_trackers_adapter_signs_in_once_at_the_next_poll() {
    let (url, site) = stand_in().await;
    let folders = Folders::new();
    let instance = Instance::start(&folders, &url, true);
    instance.poll().await;
    assert_eq!(sign_ins(&site), 1);

    instance.switch("form-copy");
    assert_eq!(instance.standing().await, "none", "the session ended");
    instance.poll().await;
    instance.poll().await;
    assert_eq!(sign_ins(&site), 2);
}

/// BEHAVIORS 3.8: the hold is about the account, which a switch keeps.
#[tokio::test]
async fn a_switch_keeps_the_sign_in_hold() {
    let (url, site) = stand_in().await;
    site.lock().unwrap().refuses_sign_ins = true;
    let folders = Folders::new();
    let instance = Instance::start(&folders, &url, true);
    instance.feed().await.unwrap_err();
    assert_eq!(instance.standing().await, "sign_in_held");

    instance.switch("form-copy");
    assert_eq!(instance.standing().await, "sign_in_held");
    instance.feed().await.unwrap_err();
    assert_eq!(sign_ins(&site), 1, "the held password was posted again");
}

/// BEHAVIORS 3.8: new code under the same Adapter is no switch.
#[tokio::test]
async fn changing_an_adapters_code_keeps_the_session() {
    let (url, site) = stand_in().await;
    let folders = Folders::new();
    let instance = Instance::start(&folders, &url, true);
    instance.poll().await;

    instance.edit_form();
    assert_eq!(instance.standing().await, "signed_in");
    instance.poll().await;
    assert_eq!(sign_ins(&site), 1);
}
