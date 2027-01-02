//! A form Tracker's Site session, kept sealed in the Store and used for as long as the site
//! takes it: the stand-in site counts its sign-ins, and each restart builds the Trackers
//! again on the same Store and key.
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
use bowerbird_core::id::{AdapterId, TrackerId, UserId};
use bowerbird_core::plugin::FeedPage;
use bowerbird_core::store::Store;
use bowerbird_core::words::UNAUTHORIZED;
use bowerbird_core::{CallContext, Caller, EventBus, OperationError, Registry};
use bowerbird_http::HttpClient;
use bowerbird_secrets::{Plaintext, SecretName, Secrets};
use bowerbird_trackers::script::{ScriptHost, ScriptLimits};
use bowerbird_trackers::{Adapter, Adapters, TABLES, Tracker, Trackers};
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
    /// Gives a new session with each page and ends the one it was asked with.
    renews: bool,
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
                let mut site = feeds.lock().unwrap();
                let Some(sid) = sid.filter(|sid| site.live.contains(sid)) else {
                    return StatusCode::FORBIDDEN.into_response();
                };
                if !site.renews {
                    return "[]".into_response();
                }
                let next = format!("{sid}+");
                site.live = BTreeSet::from([next.clone()]);
                (
                    AppendHeaders([("set-cookie", format!("sid={next}; Path=/"))]),
                    "[]",
                )
                    .into_response()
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

    /// The Site sessions in the Store: each Tracker's id and row.
    fn sessions(&self) -> BTreeMap<String, String> {
        let connection = rusqlite::Connection::open(&self.db).unwrap();
        let mut select = connection
            .prepare("SELECT tracker_id, body FROM tracker_site_session")
            .unwrap();
        let rows = select.query_map([], |row| Ok((row.get(0)?, row.get(1)?)));
        rows.unwrap().map(Result::unwrap).collect()
    }
}

type Files = Arc<Mutex<BTreeSet<TrackerId>>>;

/// A started instance: the Trackers over a Config the test sets.
struct Instance {
    trackers: Arc<Trackers>,
    url: String,
    config: watch::Sender<Arc<BTreeMap<TrackerId, Tracker>>>,
    adapters: watch::Sender<Arc<BTreeMap<AdapterId, Adapter>>>,
    files: Files,
}

fn ids(ids: &[&str]) -> BTreeSet<TrackerId> {
    ids.iter().map(|id| TrackerId::new(*id)).collect()
}

/// A form Tracker at `url` for each of `loaded`.
fn items(url: &str, loaded: &[&str]) -> Arc<BTreeMap<TrackerId, Tracker>> {
    items_on(url, loaded, "form")
}

/// A Tracker at `url` on `adapter` for each of `loaded`.
fn items_on(url: &str, loaded: &[&str], adapter: &str) -> Arc<BTreeMap<TrackerId, Tracker>> {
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
        bowerbird_trackers::register_host_functions(host.engine_mut());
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
        let trackers = Trackers::new(
            receiver,
            adapters,
            Arc::new(host),
            HttpClient::new().unwrap(),
            Secrets::open(&folders.key, &folders.secrets).unwrap(),
            Store::open(folders.db.clone(), &[TABLES]).unwrap(),
            Arc::new(move || Some(on_disk.lock().unwrap().clone())),
        );
        Self {
            trackers: Arc::new(trackers),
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
        let id = TrackerId::new(id);
        let tracker = self.trackers.get(&id).unwrap();
        let tracker = self.trackers.adapter_tracker(&id, &tracker).unwrap();
        bowerbird_core::plugin::TrackerProtocol::feed_page(&tracker, None).await
    }

    async fn standing(&self) -> String {
        let answer = self.call("tracker_list", json!({})).await;
        answer.unwrap()["trackers"][0]["standing"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    async fn call(&self, name: &str, input: Value) -> Result<Value, OperationError> {
        let mut registry = Registry::default();
        bowerbird_trackers::register(
            &mut registry,
            &self.trackers,
            &EventBus::default(),
            10,
            Arc::new(|_| Box::pin(async {})),
            bowerbird_config::config::no_source(),
        )
        .unwrap();
        let context = CallContext {
            caller: Caller::User(UserId::generate()),
        };
        registry.call(context, name, input).await
    }

    /// A person's Test of the Tracker.
    async fn test(&self) {
        let input = json!({"tracker_id": "site", "feed": true});
        let _ = self.call("tracker_test", input).await;
    }
}

fn sign_ins(site: &Shared) -> usize {
    site.lock().unwrap().sign_ins
}

/// Waits for the start's cleanup, which runs beside the first calls.
async fn until_sessions(folders: &Folders, of: &[&str]) {
    let stored = || folders.sessions().into_keys().collect::<Vec<_>>();
    let settled = tokio::time::timeout(Duration::from_secs(5), async {
        while stored() != of {
            tokio::task::yield_now().await;
        }
    })
    .await;
    assert!(settled.is_ok(), "stored sessions: {:?}", stored());
}

#[tokio::test]
async fn a_restart_goes_on_with_the_stored_session() {
    let (url, site) = stand_in().await;
    let folders = Folders::new();
    for _ in 0..3 {
        let started = Instance::start(&folders, &url, true);
        if sign_ins(&site) > 0 {
            assert_eq!(started.standing().await, "signed_in", "before any call");
        }
        started.poll().await;
        started.poll().await;
    }
    assert_eq!(sign_ins(&site), 1);
    let stored = &folders.sessions()["site"];
    for clear in ["sid", "made-up-session", "ada", "horse"] {
        assert!(!stored.contains(clear), "{clear}: {stored}");
    }
}

/// The site ended it while Bowerbird was stopped.
#[tokio::test]
async fn a_stored_session_the_site_refuses_costs_one_sign_in_however_many_wait() {
    let (url, site) = stand_in().await;
    let folders = Folders::new();
    Instance::start(&folders, &url, true).poll().await;
    site.lock().unwrap().live.clear();

    let restarted = Arc::new(Instance::start(&folders, &url, true));
    let mut waiting = tokio::task::JoinSet::new();
    for _ in 0..10 {
        let restarted = Arc::clone(&restarted);
        waiting.spawn(async move { restarted.poll().await });
    }
    waiting.join_all().await;
    assert_eq!(sign_ins(&site), 2);
}

/// A site that gives a new session with every page: a restart goes on with the last one.
#[tokio::test]
async fn a_session_the_site_renews_is_stored_as_renewed() {
    let (url, site) = stand_in().await;
    site.lock().unwrap().renews = true;
    let folders = Folders::new();
    for _ in 0..3 {
        let started = Instance::start(&folders, &url, true);
        started.poll().await;
        started.poll().await;
    }
    assert_eq!(sign_ins(&site), 1);
}

/// A site that refuses the session it just gave: signing in again at every call would not
/// help, so the next one waits, or comes at once by a person's Test.
#[tokio::test]
async fn a_session_refused_at_once_is_a_failed_sign_in_that_waits() {
    let (url, site) = stand_in().await;
    site.lock().unwrap().ends_every_session = true;
    let folders = Folders::new();
    let instance = Instance::start(&folders, &url, true);
    for _ in 0..3 {
        let refused = instance.feed().await.unwrap_err();
        assert_eq!(refused.message, UNAUTHORIZED, "{refused}");
    }
    assert_eq!(sign_ins(&site), 1);
    assert_eq!(instance.standing().await, "none", "no hold");

    instance.test().await;
    assert_eq!(sign_ins(&site), 2);
    instance.feed().await.unwrap_err();
    assert_eq!(sign_ins(&site), 2);

    site.lock().unwrap().ends_every_session = false;
    instance.test().await;
    instance.poll().await;
    assert_eq!(sign_ins(&site), 3);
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

/// Changed while Bowerbird runs, and while it is stopped.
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
    drop(instance);

    folders.set("password", "a third horse");
    let restarted = Instance::start(&folders, &url, true);
    assert_eq!(restarted.standing().await, "none");
    assert_eq!(folders.sessions().len(), 0, "the old one is gone");
    restarted.poll().await;
    assert_eq!(sign_ins(&site), 3);
}

/// Its file removed while Bowerbird was stopped.
#[tokio::test]
async fn a_tracker_left_out_of_config_loses_its_session() {
    let (url, site) = stand_in().await;
    let folders = Folders::new();
    Instance::start(&folders, &url, true).poll().await;
    assert_eq!(folders.sessions().len(), 1);

    let without = Instance::start(&folders, &url, false);
    until_sessions(&folders, &[]).await;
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
    until_sessions(&folders, &["site"]).await;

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
    assert_eq!(folders.sessions().len(), 1);

    instance.save(&[], &[]);
    until_sessions(&folders, &[]).await;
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
