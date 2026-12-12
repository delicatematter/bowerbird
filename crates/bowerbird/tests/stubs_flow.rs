//! The built binary served against the Stubs, driven over REST: a Want goes from
//! want_add to a placed file with nothing faked inside Bowerbird.
#![allow(
    clippy::disallowed_methods,
    reason = "tests set up and remove their own files"
)]
#![allow(clippy::unwrap_used, reason = "test helpers; a failure should be loud")]

use std::io::BufRead;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use bowerbird_core::id::{IndexerId, ReleaseId};
use bowerbird_engine::AfterPlacing;
use bowerbird_stubs::{
    GeneratedCatalogue, JELLYFIN_CALLS_PATH, OUT_TODAY, OUT_TODAY_SEQUENCE, PACK_SEQUENCE,
    QbittorrentStubSettings, REQUESTS_PATH, SITE_API_KEY, SITE_COOKIE, SITE_PASSKEY, SITE_PASSWORD,
    SITE_USER, StubSettings, Stubs, wait,
};
use serde_json::{Value, json};

/// The engine polls each second, so a Want needs a few polls from add to placed. Every
/// wait gets as long, so only something that never happens fails one.
const WITHIN: Duration = Duration::from_secs(20);
const QUICK: Range<Duration> = Duration::from_millis(10)..Duration::from_millis(50);

/// The Playground clock for tests that start on one: two minutes pass each second.
const CLOCK_RATE: u32 = 120;

/// A round of the Stub's Feed through its catalogue takes about four seconds.
const FEED_EVERY: Duration = Duration::from_millis(100);

/// The Token `auth.seed` gives the test user; every call sends it.
const SEED_TOKEN: &str = "bbt_stubs-flow-test-token";

/// How Bowerbird is to reach the Torznab Stub.
enum Indexer {
    /// Searched, Feed off.
    Searched,
    /// Searched, and its Feed followed.
    SearchedAndFollowed,
    /// `/quiet/`: every search finds nothing, so only its Feed can bring a Release.
    QuietFeed,
    /// `/packs/`: as `/quiet/`, with the season-pack sequence for its Feed.
    PacksFeed,
    /// Searched and followed at `path` after the Torznab Stub's address, as `refused/401/`.
    FollowedAt { path: &'static str },
    /// Searched with [`INDEXER_KEY`], which its download links carry. Logs at debug, so a
    /// leak there shows.
    Keyed(KeyedLinks),
    /// A built-in Indexer script against a Stub site at `site` (`sites/rss/`, or with a
    /// `fault/<fault>/` or `links/torrent/` before it), searched and followed under
    /// [`SITE_RATE_LIMIT`], with the site's key. Logs at debug.
    Script {
        script: &'static str,
        site: &'static str,
    },
    /// As `Script`, followed alone under `rate_limit` (YAML), and a call that would queue
    /// for its turn fails at once, so a held call shows as a failed poll.
    Limited {
        script: &'static str,
        site: &'static str,
        rate_limit: &'static str,
    },
}

/// Where a [`Indexer::Keyed`] Torznab Stub puts the key in its links.
#[derive(Clone, Copy)]
enum KeyedLinks {
    /// `/linked/`: in the query, redirecting to the magnet.
    Query,
    /// `/passkey/`: as a path segment, redirecting to the magnet.
    Path,
    /// `/files/`: in the query, answering with a torrent file.
    TorrentFile,
}

/// Which Metadata sources Bowerbird asks.
#[derive(Clone, Copy)]
enum Sources {
    Tmdb,
    /// Shows from Skyhook, films from Radarr's metadata service, and no TMDB key at all.
    SkyhookAndRadarr,
}

/// Whether Bowerbird starts set up: a seeded User and a Library with its Roots.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Setup {
    Done,
    /// No User and no Library: a person sets it up.
    Fresh,
}

/// A script Indexer's Rate limit: `(per_minute, burst)`, under what its Feed alone would ask.
const SITE_RATE_LIMIT: (u32, u32) = (45, 2);

/// Secrets no answer, Event, row, log line or metric may hold: each distinct enough that
/// finding it is never a coincidence.
const INDEXER_KEY: &str = "idx-key-Q7vR2mZ9";
const TMDB_KEY: &str = "tmdb-key-K4pX8wL1";
const JELLYFIN_KEY: &str = "jf-key-B6nT3sY5";
const ARR_KEY: &str = "arr-key-H2cJ9dF4";

struct Bowerbird {
    child: Child,
    url: String,
    http: reqwest::Client,
    dir: PathBuf,
    jellyfin: String,
    bystanders: Vec<(PathBuf, Vec<u8>)>,
    /// Releases in a round of the Stub's Feed.
    feed_len: usize,
    stubs: Stubs,
    /// Every line Bowerbird logged, and every operation answer this test saw.
    log: Arc<Mutex<Vec<String>>>,
    answers: Mutex<Vec<(String, String)>>,
    feed_poller: tokio::task::JoinHandle<()>,
}

/// Files in every Root before Bowerbird starts that no scenario names, some beside where
/// it places films: each must be there unchanged when the scenario ends (#279).
const BYSTANDERS: &[&str] = &[
    "README.txt",
    "Zz Bystander (1990)/notes.txt",
    "Zz Bystander (1990)/Zz Bystander (1990).en.srt",
    "Zz Bystander (1990)/folder.jpg",
    "Dune (2021)/Dune (2021).en.srt",
    "Dune (2021)/poster.jpg",
];

impl Drop for Bowerbird {
    fn drop(&mut self) {
        self.feed_poller.abort();
        let _ = self.child.kill();
        let _ = self.child.wait();
        if std::thread::panicking() {
            return;
        }
        for (path, bytes) in &self.bystanders {
            match std::fs::read(path) {
                Ok(now) => assert!(now == *bytes, "{} changed", path.display()),
                Err(error) => panic!("{}: {error}", path.display()),
            }
        }
        for root in ["films", "shows", "standup"] {
            let empty = self.dir.join(root).join("Empty folder");
            assert!(empty.is_dir(), "{} went", empty.display());
        }
    }
}

impl Bowerbird {
    async fn start(dir: &Path) -> Self {
        Self::start_downloading_for(dir, QUICK).await
    }

    /// The qBittorrent Stub takes between `takes.start` and `takes.end` for each Download.
    /// The Indexer is searched, not followed, so no Feed Release races a search.
    async fn start_downloading_for(dir: &Path, takes: Range<Duration>) -> Self {
        Self::start_with(
            dir,
            takes,
            Indexer::Searched,
            AfterPlacing::Keep,
            false,
            false,
        )
        .await
    }

    async fn start_with(
        dir: &Path,
        takes: Range<Duration>,
        indexer: Indexer,
        after_placing: AfterPlacing,
        // The comb runs at every poll and searches a Part again at once.
        comb_always: bool,
        shadow: bool,
    ) -> Self {
        let stubs = Stubs::start(stub_settings(dir, takes)).await.unwrap();
        Self::start_against(dir, stubs, indexer, after_placing, comb_always, shadow).await
    }

    /// Over a generated catalogue, in shadow mode, searched not followed.
    async fn start_generated(dir: &Path, generated: &GeneratedCatalogue) -> Self {
        let settings = stub_settings(dir, QUICK);
        let stubs = Stubs::start_generated(settings, generated).await.unwrap();
        Self::start_against(
            dir,
            stubs,
            Indexer::Searched,
            AfterPlacing::Keep,
            false,
            true,
        )
        .await
    }

    async fn start_against(
        dir: &Path,
        stubs: Stubs,
        indexer: Indexer,
        after_placing: AfterPlacing,
        comb_always: bool,
        shadow: bool,
    ) -> Self {
        let options = (indexer, after_placing, comb_always, shadow);
        Self::launch(dir, stubs, options, None, Sources::Tmdb, Setup::Done).await
    }

    /// Searched and followed, on the Playground clock [`CLOCK_RATE`] times real time from
    /// `since`, Unix seconds: the Stubs keep step by `hold_feed_at`.
    async fn start_on_clock(dir: &Path, stubs: Stubs, since: i64) -> Self {
        let options = (
            Indexer::SearchedAndFollowed,
            AfterPlacing::Keep,
            false,
            false,
        );
        Self::launch(dir, stubs, options, Some(since), Sources::Tmdb, Setup::Done).await
    }

    /// As [`Bowerbird::start`], with shows from Skyhook and films from Radarr's metadata
    /// service, and no TMDB key.
    async fn start_on_keyless_sources(dir: &Path) -> Self {
        let stubs = Stubs::start(stub_settings(dir, QUICK)).await.unwrap();
        let options = (Indexer::Searched, AfterPlacing::Keep, false, false);
        Self::launch(
            dir,
            stubs,
            options,
            None,
            Sources::SkyhookAndRadarr,
            Setup::Done,
        )
        .await
    }

    async fn launch(
        dir: &Path,
        stubs: Stubs,
        (indexer, after_placing, comb_always, shadow): (Indexer, AfterPlacing, bool, bool),
        clock_since: Option<i64>,
        sources: Sources,
        setup: Setup,
    ) -> Self {
        let write = |path: &str, body: &str| {
            let path = dir.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, body).unwrap();
        };
        write("tmdb_key", &format!("{TMDB_KEY}\n"));
        write("jellyfin_key", &format!("{JELLYFIN_KEY}\n"));
        write("arr_key", &format!("{ARR_KEY}\n"));
        write("indexer_key", &format!("{INDEXER_KEY}\n"));
        write("site_api_key", &format!("{SITE_API_KEY}\n"));
        write("site_passkey", &format!("{SITE_PASSKEY}\n"));
        write("site_user", &format!("{SITE_USER}\n"));
        write("site_password", &format!("{SITE_PASSWORD}\n"));
        write("site_cookie", &format!("{SITE_COOKIE}\n"));
        let log_level = match indexer {
            Indexer::Keyed(_) | Indexer::Script { .. } | Indexer::Limited { .. } => "debug",
            _ => "warn,bowerbird::serve=info",
        };
        write("seed_token", SEED_TOKEN);
        let data = dir.display();
        write(
            "settings.yaml",
            &format!(
                "paths: {{data_dir: '{data}'}}
serve: {{listen: '127.0.0.1:0'}}
http: {{per_host_interval_ms: 0, indexer_rate_limit: {{per_minute: 6000, burst: 100}}{max_wait}}}
observability: {{log_level: '{log_level}'}}
auth: {{seed: {{{seed_email}token: {{file: '{data}/seed_token'}}}}}}
{metadata}
qbittorrent: {{url: '{qbittorrent}', save_path: '{data}/downloads'}}
engine: {{shadow: {shadow}, poll_interval_seconds: 1, start_spacing_seconds: 0}}
downloads: {{give_up_after_minutes: {give_up}, after_placing: {after_placing}}}
indexers: {{feed_max_pages: 10{comb}}}
",
                metadata = match sources {
                    Sources::Tmdb => format!(
                        "tmdb: {{url: '{}', image_url: '{}', api_key: {{file: '{data}/tmdb_key'}},
       rate_limit: {{per_minute: 6000, burst: 100}}}}",
                        stubs.tmdb_url(),
                        stubs.tmdb_image_url(),
                    ),
                    Sources::SkyhookAndRadarr => format!(
                        "metadata: {{films: radarr_metadata, shows: skyhook}}
skyhook: {{url: '{}', rate_limit: {{per_minute: 6000, burst: 100}}}}
radarr_metadata: {{url: '{}', rate_limit: {{per_minute: 6000, burst: 100}}}}",
                        stubs.skyhook_url(),
                        stubs.radarr_metadata_url(),
                    ),
                },
                max_wait = if matches!(indexer, Indexer::Limited { .. }) {
                    ", rate_limit_max_wait_seconds: 0"
                } else {
                    ""
                },
                qbittorrent = stubs.qbittorrent_url(),
                seed_email = match setup {
                    Setup::Done => "email: test@example.com, ",
                    Setup::Fresh => "",
                },
                after_placing = after_placing.as_str(),
                // A fast clock would give up on a Download in milliseconds.
                give_up = if clock_since.is_some() { 60.0 } else { 0.03 },
                comb = if comb_always {
                    ", comb_per_hour: 3600, comb_min_interval_hours: 0"
                } else {
                    ""
                },
            ),
        );
        let indexer = match indexer {
            Indexer::Searched => format!("url: '{}'\nfeed: false\n", stubs.torznab_url()),
            Indexer::SearchedAndFollowed => format!("url: '{}'\n", stubs.torznab_url()),
            Indexer::QuietFeed => format!("url: '{}quiet/'\n", stubs.torznab_url()),
            Indexer::PacksFeed => format!("url: '{}packs/'\n", stubs.torznab_url()),
            Indexer::FollowedAt { path } => format!("url: '{}{path}'\n", stubs.torznab_url()),
            Indexer::Keyed(links) => format!(
                "url: '{}{}/'\nfeed: false\napi_key: {{file: '{data}/indexer_key'}}\n",
                stubs.torznab_url(),
                match links {
                    KeyedLinks::Query => "linked",
                    KeyedLinks::Path => "passkey",
                    KeyedLinks::TorrentFile => "files",
                },
            ),
            Indexer::Script { script, site } => {
                let (per_minute, burst) = SITE_RATE_LIMIT;
                let rate_limit = format!("{{per_minute: {per_minute}, burst: {burst}}}");
                script_indexer(&stubs, dir, script, site, &rate_limit)
            }
            Indexer::Limited {
                script,
                site,
                rate_limit,
            } => script_indexer(&stubs, dir, script, site, rate_limit),
        };
        write("config/indexers/stubs.yaml", &indexer);
        write(
            "config/jellyfin_sinks/jellyfin.yaml",
            &format!(
                "url: '{}'\napi_key: {{file: '{data}/jellyfin_key'}}\nbatch_seconds: 1\n",
                stubs.jellyfin_url()
            ),
        );
        if setup == Setup::Done {
            write(
                "config/library/library.yaml",
                &format!(
                    "roots:
  films: {{path: '{data}/films', storage: {{filesystem: plain}}}}
  shows: {{path: '{data}/shows', storage: {{filesystem: plain}}}}
  standup: {{path: '{data}/standup', storage: {{filesystem: plain}}}}
default_root: films
placement_script: |
  if tags.contains(\"standup\") {{ \"standup\" }} else if tags.contains(\"show\") {{ \"shows\" }}
"
                ),
            );
        }
        let mut bystanders = Vec::new();
        for root in ["films", "shows", "standup"] {
            std::fs::create_dir_all(dir.join(root).join("Empty folder")).unwrap();
            for name in BYSTANDERS {
                let path = format!("{root}/{name}");
                write(&path, &path);
                bystanders.push((dir.join(&path), path.into_bytes()));
            }
        }
        let clock = clock_since.map(|since| format!("--playground-clock={CLOCK_RATE}@{since}"));
        let log: Arc<Mutex<Vec<String>>> = Arc::default();
        let (child, address) = serve(dir, clock, &log).await;
        let url = format!("http://{address}");
        let http = reqwest::Client::new();
        let bowerbird = Self {
            child,
            feed_poller: poll_feeds(http.clone(), url.clone()),
            url,
            http,
            dir: dir.to_owned(),
            jellyfin: stubs.jellyfin_url(),
            bystanders,
            feed_len: stubs.feed_len(),
            stubs,
            log,
            answers: Mutex::default(),
        };
        if setup == Setup::Done {
            bowerbird.startup_scan_finished().await;
        }
        bowerbird
    }

    /// Kills Bowerbird and starts it again on the same files, its log kept in the same
    /// place. Only for a test started without a Playground clock.
    async fn restart(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let (child, address) = serve(&self.dir, None, &self.log).await;
        self.child = child;
        self.url = format!("http://{address}");
        self.feed_poller.abort();
        self.feed_poller = poll_feeds(self.http.clone(), self.url.clone());
        self.startup_scan_finished().await;
    }

    /// The worker scans every Root as it starts. Waiting for that here means no test races
    /// it: a file written after `start` is found only by a scan the test asks for.
    async fn startup_scan_finished(&self) {
        self.until("the startup scan", async || {
            let listed = self.call("root_list", json!({})).await;
            let roots = listed["roots"].as_object().unwrap();
            let done = roots
                .values()
                .all(|root| !root["last_scan"].is_null() || !root["refused"].is_null());
            if done {
                Ok(())
            } else {
                Err(format!("{listed:#}"))
            }
        })
        .await;
    }

    /// Waits until `check` answers `Ok`. On timeout it fails with what it waited for, what
    /// `check` saw last, and the Wants, Jobs and Events as they are.
    async fn until<T>(&self, what: &str, check: impl AsyncFnMut() -> Result<T, String>) -> T {
        match wait::until(what, WITHIN, check).await {
            Ok(done) => done,
            Err(timed_out) => {
                let wants = self.call("want_list", json!({})).await;
                let jobs = self.call("job_list", json!({"limit": 10})).await;
                let events = self.call("event_list", json!({"limit": 30})).await;
                panic!(
                    "{timed_out}\nwant_list: {wants:#}\njob_list: {jobs:#}\nevent_list: {events:#}"
                )
            }
        }
    }

    async fn scrape(&self) -> String {
        self.http
            .get(format!("{}/metrics", self.url))
            .send()
            .await
            .unwrap()
            .text()
            .await
            .unwrap()
    }

    /// A series' value in `/metrics`, 0 until it is there.
    async fn metric(&self, series: &str) -> f64 {
        series_value(&self.scrape().await, series).unwrap_or(0.0)
    }

    /// Waits for the worker to go round `n` more times: whatever it would do with the state
    /// as it is now, it has done. How a test shows that something does not happen.
    async fn rounds(&self, n: u32) {
        const ROUNDS: &str = "bowerbird_worker_rounds_total";
        let from = self.metric(ROUNDS).await;
        self.until(&format!("{n} rounds of the worker"), async || {
            let now = self.metric(ROUNDS).await;
            if now >= from + f64::from(n) {
                Ok(())
            } else {
                Err(format!("{now} rounds, from {from}"))
            }
        })
        .await;
    }

    async fn call(&self, name: &str, input: Value) -> Value {
        let response = self
            .http
            .post(format!("{}/api/v1/operations/{name}", self.url))
            .bearer_auth(SEED_TOKEN)
            .json(&input)
            .send()
            .await
            .unwrap();
        no_cookie(&response);
        let status = response.status();
        let body: Value = response.json().await.unwrap();
        assert!(status.is_success(), "{name}: {status} {body}");
        let seen = (name.to_owned(), body.to_string());
        self.answers.lock().unwrap().push(seen);
        body
    }

    /// A new Session's JWT for the seeded user.
    async fn sign_in(&self, password: &str) -> String {
        let response = self
            .http
            .post(format!("{}/auth/sign-in", self.url))
            .json(&json!({"email": "test@example.com", "password": password}))
            .send()
            .await
            .unwrap();
        no_cookie(&response);
        let body: Value = response.json().await.unwrap();
        body["session"]
            .as_str()
            .unwrap_or_else(|| panic!("{body}"))
            .to_owned()
    }

    async fn sign_out(&self, session: &str) {
        let response = self
            .http
            .post(format!("{}/auth/sign-out", self.url))
            .bearer_auth(session)
            .send()
            .await
            .unwrap();
        no_cookie(&response);
        assert_eq!(
            response.status(),
            reqwest::StatusCode::NO_CONTENT,
            "sign-out"
        );
    }

    /// How an operation answers a Session.
    async fn as_session(&self, session: &str) -> reqwest::StatusCode {
        let response = self
            .http
            .post(format!("{}/api/v1/operations/system_info", self.url))
            .bearer_auth(session)
            .json(&json!({}))
            .send()
            .await
            .unwrap();
        no_cookie(&response);
        response.status()
    }

    /// Points the `stubs` Indexer at `path` after the Stubs' address, its Feed followed or
    /// not, keeping the rest of its Config.
    async fn repoint(&self, path: &str, feed: bool) {
        let got = self
            .call("config_get", json!({"kind": "indexer", "id": "stubs"}))
            .await;
        let mut item = got["item"].clone();
        item["url"] = json!(format!("{}{path}", self.stubs.torznab_url()));
        item["feed"] = json!(feed);
        self.config_apply(json!([{"kind": "indexer", "id": "stubs", "item": item}]))
            .await;
    }

    /// The open `indexer_failing` Warnings.
    async fn indexer_warnings(&self) -> Vec<Value> {
        let listed = self.call("warning_list", json!({})).await;
        let items = listed["items"].as_array().unwrap().iter();
        items
            .filter(|warning| warning["kind"] == "indexer_failing")
            .cloned()
            .collect()
    }

    /// Waits for the `stubs` Indexer's one `indexer_failing` Warning to say `words`.
    async fn failing_warning(&self, words: &str) -> Value {
        let starts = format!("stubs: {words} since ");
        self.until(
            &format!("an indexer_failing Warning: {words}"),
            async || match self.indexer_warnings().await.as_slice() {
                [warning] if warning["message"].as_str().unwrap().starts_with(&starts) => {
                    Ok(warning.clone())
                }
                other => Err(format!("{other:#?}")),
            },
        )
        .await
    }

    async fn no_failing_warning(&self) {
        self.until("no indexer_failing Warning", async || {
            match self.indexer_warnings().await.as_slice() {
                [] => Ok(()),
                other => Err(format!("{other:#?}")),
            }
        })
        .await;
    }

    /// Replaces the built-in `1080p` with one that chooses at once and leaves size out:
    /// a stub Feed publishes as it is polled, and the files a test writes are tiny.
    async fn plain_1080p(&self) {
        let profile = json!({"levels": [{"resolution": "1080p"}, {"resolution": "720p"}],
                             "choose_after_hours": 0});
        self.config_apply(json!([{"kind": "profile", "id": "1080p", "item": profile}]))
            .await;
    }

    /// Previews `changes` with config_plan, then applies them with its base, as an agent
    /// does.
    async fn config_apply(&self, changes: Value) -> Value {
        let plan = self.call("config_plan", json!({"changes": changes})).await;
        assert_eq!(plan["errors"], json!([]), "{plan:#}");
        self.call(
            "config_apply",
            json!({"changes": changes, "base": plan["base"]}),
        )
        .await
    }

    /// The `want_fulfilled` Event of the Want: `want` as it went and the `parts` it got.
    /// A fulfilled Want is gone; only the event log still has it.
    async fn placed(&self, want_id: &Value) -> Value {
        self.until(&format!("{want_id} placed"), async || {
            let listed = self
                .call(
                    "event_list",
                    json!({"name": "want_fulfilled", "limit": 500}),
                )
                .await;
            let fulfilled = listed["items"]
                .as_array()
                .unwrap()
                .iter()
                .find(|event| event["want"]["id"] == *want_id);
            fulfilled
                .cloned()
                .ok_or_else(|| "no want_fulfilled".to_owned())
        })
        .await
    }

    /// The names of the Events about the Want, oldest first.
    async fn events_of(&self, want_id: &Value) -> Vec<String> {
        let listed = self.call("event_list", json!({"limit": 500})).await;
        let mut names: Vec<String> = listed["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|event| event["want"]["id"] == *want_id || event["want_id"] == *want_id)
            .map(|event| event["name"].as_str().unwrap().to_owned())
            .collect();
        names.reverse();
        names
    }

    /// The names of the Downloads the qBittorrent Stub holds.
    async fn in_client(&self) -> Vec<String> {
        let listed = self.call("qbittorrent_list", json!({})).await;
        let downloads = listed["downloads"].as_array().unwrap();
        downloads
            .iter()
            .map(|download| download["name"].as_str().unwrap().to_owned())
            .collect()
    }

    /// The Title's files once it holds one file, whose name contains `quality`.
    async fn upgraded(&self, title_id: &Value, quality: &str) -> Vec<String> {
        self.until(&format!("one {quality} file"), async || {
            let files = self.media_files(title_id).await;
            if files.len() == 1 && files[0].contains(quality) {
                Ok(files)
            } else {
                Err(format!("{files:?}"))
            }
        })
        .await
    }

    /// Waits until Bowerbird has read and judged a whole round of the Stub's Feed from now.
    /// The counter counts only unseen Releases; this works because the Torznab Stub renames
    /// each Release on later rounds.
    async fn feed_round(&self) {
        const SEEN: &str = r#"bowerbird_feed_releases_seen_total{indexer="stubs"}"#;
        let from = self.metric(SEEN).await;
        let round = self.feed_len as f64;
        self.until("a round of the Feed", async || {
            let seen = self.metric(SEEN).await;
            if seen >= from + round {
                Ok(())
            } else {
                Err(format!("{seen} seen, from {from}, a round is {round}"))
            }
        })
        .await;
    }

    /// Waits until no file taken in from disk waits for its metadata.
    async fn adopted_matched(&self) {
        self.until("adopted files matched", async || {
            let waiting = self.call("match_attempt_list", json!({})).await;
            if waiting["adopted_waiting"] == 0 {
                Ok(())
            } else {
                Err(format!("{waiting:#}"))
            }
        })
        .await;
    }

    async fn media_files(&self, title_id: &Value) -> Vec<String> {
        let title = self.call("title_get", json!({"title_id": title_id})).await;
        let files = title["media_files"].as_array().unwrap();
        files
            .iter()
            .map(|file| file["path"].as_str().unwrap().to_owned())
            .collect()
    }

    /// What the Jellyfin Stub was told, once it has `count` calls.
    async fn jellyfin_calls(&self, count: usize) -> Vec<Value> {
        self.until(&format!("{count} calls to Jellyfin"), async || {
            let calls: Vec<Value> = self
                .http
                .get(format!("{}{JELLYFIN_CALLS_PATH}", self.jellyfin))
                .send()
                .await
                .unwrap()
                .json()
                .await
                .unwrap();
            if calls.len() >= count {
                Ok(calls)
            } else {
                Err(format!("{calls:#?}"))
            }
        })
        .await
    }

    /// A `tools/call` over MCP's HTTP transport: the tool's structured output.
    async fn mcp(&self, tool: &str, arguments: Value) -> Value {
        let request = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
                             "params": {"name": tool, "arguments": arguments}});
        let response = self
            .http
            .post(format!("{}/mcp", self.url))
            .header("accept", "application/json, text/event-stream")
            .bearer_auth(SEED_TOKEN)
            .json(&request)
            .send()
            .await
            .unwrap();
        let body: Value = response.json().await.unwrap();
        let seen = (format!("mcp {tool}"), body.to_string());
        self.answers.lock().unwrap().push(seen);
        let result = &body["result"];
        assert_ne!(result["isError"], true, "{tool}: {body}");
        assert!(result["structuredContent"].is_object(), "{tool}: {body}");
        result["structuredContent"].clone()
    }

    /// Fails naming each place it finds one of `secrets`: an operation answer this test
    /// saw, an Event, a row of any table, a file under the data dir but the secrets' own,
    /// a log line, or `/metrics`.
    async fn assert_nowhere(&self, secrets: &[&str]) {
        assert!(!self.log.lock().unwrap().is_empty(), "no log was captured");
        self.call("event_list", json!({"limit": 500})).await;
        let metrics = self.scrape().await;
        let mut found: Vec<String> = Vec::new();
        let mut check = |place: &dyn Fn() -> String, text: &str| {
            for secret in secrets {
                if text.contains(secret) {
                    found.push(format!("{secret} in {}", place()));
                }
            }
        };
        for (name, body) in self.answers.lock().unwrap().iter() {
            check(&|| format!("the answer to {name}"), body);
        }
        for line in self.log.lock().unwrap().iter() {
            check(&|| format!("the log line {line}"), line);
        }
        check(&|| "/metrics".to_owned(), &metrics);
        let db = rusqlite::Connection::open_with_flags(
            self.dir.join("bowerbird.db"),
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )
        .unwrap();
        let tables: Vec<String> = db
            .prepare("SELECT name FROM sqlite_master WHERE type = 'table'")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        for table in tables {
            let mut select = db.prepare(&format!("SELECT * FROM \"{table}\"")).unwrap();
            let columns = select.column_count();
            let mut rows = select.query([]).unwrap();
            while let Some(row) = rows.next().unwrap() {
                for column in 0..columns {
                    let text = match row.get_ref(column).unwrap() {
                        rusqlite::types::ValueRef::Text(bytes)
                        | rusqlite::types::ValueRef::Blob(bytes) => {
                            String::from_utf8_lossy(bytes).into_owned()
                        }
                        _ => continue,
                    };
                    check(&|| format!("table {table}"), &text);
                }
            }
        }
        const SECRET_FILES: &[&str] = &[
            "tmdb_key",
            "jellyfin_key",
            "arr_key",
            "indexer_key",
            "site_api_key",
            "site_passkey",
            "site_password",
            "site_cookie",
            "seed_token",
            KEY_FILE,
        ];
        let mut dirs = vec![self.dir.clone()];
        while let Some(dir) = dirs.pop() {
            for entry in std::fs::read_dir(&dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    dirs.push(path);
                } else if !SECRET_FILES.iter().any(|name| path.ends_with(name)) {
                    // A file can go between listing and reading, as a placing file does.
                    if let Ok(bytes) = std::fs::read(&path) {
                        let text = String::from_utf8_lossy(&bytes);
                        check(&|| path.display().to_string(), &text);
                    }
                }
            }
        }
        assert!(found.is_empty(), "{found:#?}");
    }

    /// Calls the Torznab Stub's port has taken: its Stub sites' too.
    /// Every Stub site secret, and every session the form site gave out: what
    /// [`Bowerbird::assert_nowhere`] looks for after a script Indexer ran.
    async fn assert_no_site_secret(&self) {
        let cookie_values = SITE_COOKIE
            .split("; ")
            .filter_map(|pair| pair.split_once('='));
        let mut secrets: Vec<String> = [SITE_API_KEY, SITE_PASSKEY, SITE_PASSWORD, SITE_COOKIE]
            .map(str::to_owned)
            .into();
        secrets.extend(
            cookie_values
                .map(|(_, value)| value.to_owned())
                .filter(|value| value.len() >= 8),
        );
        secrets.extend(self.stubs.site_sessions());
        let secrets: Vec<&str> = secrets.iter().map(String::as_str).collect();
        self.assert_nowhere(&secrets).await;
    }

    async fn torznab_requests(&self) -> u64 {
        let url = format!("http://{}{REQUESTS_PATH}", self.stubs.torznab);
        let answer: Value = self
            .http
            .get(url)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        answer["requests"].as_u64().unwrap()
    }

    async fn mcp_tools(&self) -> Vec<Value> {
        let request = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"});
        let response = self
            .http
            .post(format!("{}/mcp", self.url))
            .header("accept", "application/json, text/event-stream")
            .bearer_auth(SEED_TOKEN)
            .json(&request)
            .send()
            .await
            .unwrap();
        let body: Value = response.json().await.unwrap();
        body["result"]["tools"].as_array().unwrap().clone()
    }
}

/// The address in Bowerbird's `serving` log line.
/// A listed Profile's Levels as config writes them, without the two-hour sizes.
fn levels(listed: &Value, id: &str) -> Vec<Value> {
    let profiles = listed["profiles"].as_array().unwrap();
    let profile = profiles.iter().find(|p| p["id"] == id).unwrap();
    let mut levels = profile["levels"].as_array().unwrap().clone();
    for level in &mut levels {
        level.as_object_mut().unwrap().remove("two_hours");
    }
    levels
}

/// Starts `bowerbird serve` on `dir`'s settings; every line it logs goes to `log`.
/// Runs `feed_poll` every second: its Schedule's shortest cadence, a minute, is too slow
/// for a flow. A run refused as overlapping one already going is no matter.
fn poll_feeds(http: reqwest::Client, url: String) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let call = |name: &str, input: Value| {
            http.post(format!("{url}/api/v1/operations/{name}"))
                .bearer_auth(SEED_TOKEN)
                .json(&input)
                .send()
        };
        let mut second = tokio::time::interval(Duration::from_secs(1));
        loop {
            second.tick().await;
            if let Ok(response) = call("schedule_list", json!({})).await
                && let Ok(listed) = response.json::<Value>().await
                && let Some(feed_poll) = listed["schedules"]
                    .as_array()
                    .and_then(|all| all.iter().find(|s| s["name"] == "feed_poll"))
            {
                let _ = call("schedule_run", json!({"schedule_id": feed_poll["id"]})).await;
            }
        }
    })
}

async fn serve(
    dir: &Path,
    clock: Option<String>,
    log: &Arc<Mutex<Vec<String>>>,
) -> (Child, String) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_bowerbird"))
        .args(["serve", "--settings"])
        .arg(dir.join("settings.yaml"))
        .args(clock)
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // Port 0, and the port it got read from its log: a free port picked here could be
    // taken before Bowerbird binds it, by another test's server this test would then call.
    let (listening, listen) = tokio::sync::oneshot::channel();
    let stderr = std::io::BufReader::new(child.stderr.take().unwrap());
    let kept = Arc::clone(log);
    std::thread::spawn(move || {
        let mut listening = Some(listening);
        for line in stderr.lines().map_while(Result::ok) {
            match serving_address(&line) {
                Some(address) if listening.is_some() => {
                    let _ = listening.take().unwrap().send(address);
                }
                _ => eprintln!("{line}"),
            }
            kept.lock().unwrap().push(line);
        }
    });
    let address = match tokio::time::timeout(WITHIN, listen).await {
        Ok(Ok(address)) => address,
        Ok(Err(_)) => panic!("Bowerbird exited before serving; its log is above"),
        Err(_) => panic!("Bowerbird not serving after {WITHIN:?}"),
    };
    (child, address)
}

/// A built-in script's Indexer Config file against the Stub site at `site`, with its key.
fn script_indexer(stubs: &Stubs, dir: &Path, script: &str, site: &str, rate_limit: &str) -> String {
    let data = dir.display();
    let access = match script {
        "json-rpc-tracker" => format!("access: {{api_key: {{file: '{data}/site_api_key'}}}}\n"),
        "rss-passkey" => format!("access: {{passkey: {{file: '{data}/site_passkey'}}}}\n"),
        "html-form" => format!(
            "access: {{username: {{file: '{data}/site_user'}}, password: {{file: '{data}/site_password'}}}}\n"
        ),
        "json-cookie" => format!("access: {{cookie: {{file: '{data}/site_cookie'}}}}\n"),
        _ => String::new(),
    };
    format!(
        "protocol: script\nscript: {script}\nurl: '{}{site}'\n{access}rate_limit: {rate_limit}\n",
        stubs.torznab_url()
    )
}

/// The Session signing key, beside the database.
const KEY_FILE: &str = "bowerbird.db-session.key";

/// Sessions travel as bearer JWTs: no answer anywhere sets a cookie.
fn no_cookie(response: &reqwest::Response) {
    let cookie = response.headers().get(reqwest::header::SET_COOKIE);
    assert!(cookie.is_none(), "{} set a cookie", response.url());
}

fn serving_address(line: &str) -> Option<String> {
    let logged: Value = serde_json::from_str(line).ok()?;
    if logged["fields"]["message"] != "serving" {
        return None;
    }
    logged["fields"]["listen"].as_str().map(str::to_owned)
}

fn stub_settings(dir: &Path, takes: Range<Duration>) -> StubSettings {
    StubSettings {
        host: [127, 0, 0, 1].into(),
        tmdb_port: 0,
        torznab_port: 0,
        qbittorrent_port: 0,
        jellyfin_port: 0,
        radarr_port: 0,
        sonarr_port: 0,
        qbittorrent: QbittorrentStubSettings {
            downloads: dir.join("downloads"),
            min_duration: takes.start,
            max_duration: takes.end,
        },
        feed_every: FEED_EVERY,
        arr_files: None,
    }
}

/// Every label `/metrics` may carry: each a bounded set, never a Title or a path.
const METRIC_LABELS: &[&str] = &[
    "operation",
    "outcome",
    "method",
    "status",
    "event",
    "cause",
    "state",
    "kind",
    "stage",
    "indexer",
    "root",
    "sink",
    "source",
    // The exporter's own, on durations.
    "quantile",
    "le",
];

/// The value of `series`, labels included, in a `/metrics` scrape.
fn series_value(scraped: &str, series: &str) -> Option<f64> {
    scraped.lines().find_map(|line| {
        let rest = line.strip_prefix(series)?.strip_prefix(' ')?;
        rest.parse().ok()
    })
}

/// The label names of one sample line, e.g. `a{x="1",y="2"} 3` gives `x`, `y`.
fn label_names(line: &str) -> Vec<String> {
    let Some((_, labels)) = line.split_once('{') else {
        return Vec::new();
    };
    let mut names = Vec::new();
    let mut chars = labels.chars();
    loop {
        let name: String = chars.by_ref().take_while(|c| *c != '=').collect();
        if name.is_empty() {
            return names;
        }
        names.push(name.trim_start_matches(',').to_owned());
        assert_eq!(chars.next(), Some('"'), "{line}");
        let mut escaped = false;
        for c in chars.by_ref() {
            match (escaped, c) {
                (false, '\\') => escaped = true,
                (false, '"') => break,
                _ => escaped = false,
            }
        }
        if chars.clone().next() == Some('}') {
            return names;
        }
    }
}

#[tokio::test]
async fn metrics_show_a_placed_film_with_only_bounded_labels() {
    let dir = tempfile::tempdir().unwrap();
    let bowerbird = Bowerbird::start(dir.path()).await;
    let add = json!({"kind": "film", "name": "Dune", "year": 2021, "profile_id": "1080p"});
    let want = bowerbird.call("want_add", add).await;
    bowerbird.placed(&want["id"]).await;

    let scraped = bowerbird.scrape().await;
    let value = |series: &str| -> f64 {
        series_value(&scraped, series).unwrap_or_else(|| panic!("no {series} in\n{scraped}"))
    };
    assert_eq!(value(r#"bowerbird_library_titles{kind="film"}"#), 1.0);
    assert_eq!(value(r#"bowerbird_parts{state="available"}"#), 1.0);
    assert_eq!(value(r#"bowerbird_wants{state="matched"}"#), 0.0);
    assert_eq!(
        value(r#"bowerbird_events_total{event="want_fulfilled"}"#),
        1.0
    );
    assert_eq!(value("bowerbird_jobs_started_total"), 1.0);
    assert_eq!(
        value(r#"bowerbird_jobs_finished_total{state="succeeded"}"#),
        1.0
    );
    assert_eq!(value(r#"bowerbird_indexer_failing{indexer="stubs"}"#), 0.0);
    assert_eq!(
        value(r#"bowerbird_feed_poll_failing{indexer="stubs"}"#),
        0.0
    );
    assert!(value("bowerbird_library_bytes") > 0.0, "{scraped}");

    assert_eq!(label_names(r#"a{x="1,\"}",y="2"} 3"#), ["x", "y"]);
    let mut seen = Vec::new();
    for line in scraped.lines().filter(|line| !line.starts_with('#')) {
        for name in label_names(line) {
            assert!(
                METRIC_LABELS.contains(&name.as_str()),
                "label {name} is not in METRIC_LABELS: {line}"
            );
            seen.push(name);
        }
    }
    for name in ["event", "state", "indexer", "outcome"] {
        assert!(seen.iter().any(|seen| seen == name), "no {name} label seen");
    }
}

#[tokio::test]
async fn a_session_outlives_a_restart_and_ends_at_sign_out_or_a_new_password() {
    use base64::Engine as _;
    use reqwest::StatusCode;
    let dir = tempfile::tempdir().unwrap();
    let mut bowerbird = Bowerbird::start(dir.path()).await;
    let reset = json!({"email": "test@example.com", "password": "first horse"});
    bowerbird.call("user_set", reset).await;
    let one = bowerbird.sign_in("first horse").await;
    let two = bowerbird.sign_in("first horse").await;
    assert_eq!(bowerbird.as_session(&one).await, StatusCode::OK);

    bowerbird.restart().await;
    assert_eq!(
        bowerbird.as_session(&one).await,
        StatusCode::OK,
        "restarted"
    );
    bowerbird.sign_out(&one).await;
    assert_eq!(bowerbird.as_session(&one).await, StatusCode::UNAUTHORIZED);
    assert_eq!(
        bowerbird.as_session(&two).await,
        StatusCode::OK,
        "the other"
    );

    // The host's reset, in a process of its own while the server runs.
    let reset = Command::new(env!("CARGO_BIN_EXE_bowerbird"))
        .args(["user-set", "--email", "test@example.com", "--settings"])
        .arg(dir.path().join("settings.yaml"))
        .env("BOWERBIRD_PASSWORD", "second horse")
        .output()
        .unwrap();
    assert!(reset.status.success(), "{reset:?}");
    assert_eq!(bowerbird.as_session(&two).await, StatusCode::UNAUTHORIZED);
    let three = bowerbird.sign_in("second horse").await;
    assert_eq!(bowerbird.as_session(&three).await, StatusCode::OK);

    let key = std::fs::read(dir.path().join(KEY_FILE)).unwrap();
    let base64 = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(&key);
    let hex: String = key.iter().map(|byte| format!("{byte:02x}")).collect();
    bowerbird.assert_nowhere(&[&base64, &hex, &three]).await;
}

#[tokio::test]
async fn a_film_want_is_placed_from_the_stubs() {
    let dir = tempfile::tempdir().unwrap();
    let bowerbird = Bowerbird::start(dir.path()).await;
    let add = json!({"kind": "film", "name": "Dune", "year": 2021,
                     "profile_id": "1080p"});
    let want = bowerbird.call("want_add", add.clone()).await;
    assert_eq!(want["matched"], false, "{want}");

    let placed = bowerbird.placed(&want["id"]).await;
    assert_eq!(placed["parts"][0]["state"], "available", "{placed:#}");
    let wants = bowerbird.call("want_list", json!({})).await;
    assert_eq!(wants["items"], json!([]), "fulfilled, so gone");
    let title_id = &placed["want"]["title"]["id"];
    let files = bowerbird.media_files(title_id).await;
    // The built-in 1080p Profile takes the BluRay over the WEB-DLs and the HC WEBRip.
    assert_eq!(files, ["Dune (2021)/Dune (2021) [Bluray-1080p].mkv"]);
    assert!(bowerbird.dir.join("films").join(&files[0]).is_file());
    let title = bowerbird
        .call("title_get", json!({"title_id": title_id}))
        .await;
    assert_eq!(title["title"]["profile_id"], "1080p", "the Profile stays");

    // Removed: hidden, its file left on disk. Asked for again: back, nothing fetched.
    bowerbird
        .call("title_remove", json!({"title_id": title_id}))
        .await;
    let listed = bowerbird.call("title_list", json!({"name": "Dune"})).await;
    assert_eq!(listed["items"], json!([]), "{listed:#}");
    assert!(bowerbird.dir.join("films").join(&files[0]).is_file());
    let again = bowerbird.call("want_add", add).await;
    assert_eq!(&again["title"]["id"], title_id);
    bowerbird.placed(&again["id"]).await;
    let jobs = bowerbird
        .call("job_list", json!({"want_id": again["id"]}))
        .await;
    assert_eq!(jobs["items"], json!([]), "nothing downloaded twice");
}

/// #328: the Indexer's key, echoed into every download link, is in no answer, Event, row,
/// file, log line or metric after a film is searched, a gone link refused, the next one
/// grabbed, downloaded and placed, and `indexer_test` run.
async fn an_indexer_key_stays_in_the_requests(links: KeyedLinks) {
    let dir = tempfile::tempdir().unwrap();
    let bowerbird = Bowerbird::start_with(
        dir.path(),
        QUICK,
        Indexer::Keyed(links),
        AfterPlacing::Keep,
        false,
        false,
    )
    .await;
    let add = json!({"kind": "film", "name": "Dune", "year": 2021, "profile_id": "1080p"});
    let want = bowerbird.call("want_add", add).await;
    let placed = bowerbird.placed(&want["id"]).await;

    let refused = bowerbird
        .call(
            "refusal_list",
            json!({"title_id": placed["want"]["title"]["id"]}),
        )
        .await;
    let gone = refused["refusals"]
        .as_array()
        .unwrap()
        .iter()
        .find(|refusal| refusal["release_name"] == "Dune.2021.1080p.BluRay.x264-PLUME");
    let reason = gone.map(|refusal| refusal["reason"].as_str().unwrap());
    assert!(
        reason.is_some_and(|reason| reason.starts_with("the Indexer refused the link")),
        "{refused:#}"
    );
    let title_id = &placed["want"]["title"]["id"];
    let files = bowerbird.media_files(title_id).await;
    assert_eq!(files.len(), 1, "the next Release placed: {files:?}");

    let tested = bowerbird
        .call(
            "indexer_test",
            json!({"indexer_id": "stubs", "query": {"kind": "film", "name": "Dune",
                   "year": 2021, "ids": {}}}),
        )
        .await;
    let link = tested["releases"][0]["link"].as_str().unwrap();
    assert!(link.contains("⟦access:api_key⟧"), "{link}");

    let jobs = bowerbird.call("job_list", json!({"limit": 50})).await;
    for job in jobs["items"].as_array().unwrap() {
        bowerbird
            .call("job_get", json!({"job_id": job["id"]}))
            .await;
    }
    bowerbird
        .call("title_get", json!({"title_id": title_id}))
        .await;
    bowerbird.call("feed_list", json!({})).await;
    bowerbird.call("qbittorrent_list", json!({})).await;
    bowerbird.call("would_take_list", json!({})).await;
    bowerbird.assert_nowhere(&[INDEXER_KEY]).await;
}

#[tokio::test]
async fn an_indexer_key_in_a_link_query_stays_in_the_requests() {
    an_indexer_key_stays_in_the_requests(KeyedLinks::Query).await;
}

#[tokio::test]
async fn an_indexer_passkey_in_a_link_path_stays_in_the_requests() {
    an_indexer_key_stays_in_the_requests(KeyedLinks::Path).await;
}

/// #385: links that answer with a torrent file, its announce URL holding the key.
#[tokio::test]
async fn a_torznab_torrent_file_link_is_downloaded_and_its_key_stays_in_the_requests() {
    an_indexer_key_stays_in_the_requests(KeyedLinks::TorrentFile).await;
}

/// #294: two Indexers offer the same Releases; the better seeded one's is taken, though the
/// other is listed first by id and sets a `priority`, since seeders rank above both.
#[tokio::test]
async fn of_two_indexers_offering_the_same_release_the_better_seeded_is_taken() {
    let dir = tempfile::tempdir().unwrap();
    let bowerbird = Bowerbird::start(dir.path()).await;
    let stubs = bowerbird
        .call("config_get", json!({"kind": "indexer", "id": "stubs"}))
        .await;
    let few = format!("{}few/", stubs["item"]["url"].as_str().unwrap());
    bowerbird
        .config_apply(json!([{"kind": "indexer", "id": "a-few",
                              "item": {"url": few, "feed": false, "priority": 1}}]))
        .await;
    let add = json!({"kind": "film", "name": "Dune", "year": 2021, "profile_id": "1080p"});
    let want = bowerbird.call("want_add", add).await;
    bowerbird.placed(&want["id"]).await;

    let jobs = bowerbird
        .call("job_list", json!({"want_id": want["id"]}))
        .await;
    let job = &jobs["items"][0];
    let name = job["release_name"].as_str().unwrap();
    let from = |indexer: &str| ReleaseId::of(&IndexerId::new(indexer), name);
    assert_eq!(job["release_id"], json!(from("stubs")), "{job:#}");
    let got = bowerbird
        .call("job_get", json!({"job_id": job["id"]}))
        .await;
    let steps = got["steps"].as_array().unwrap();
    let seeders = |indexer: &str| {
        let judged = steps
            .iter()
            .find(|step| step["release_name"] == name && step["detail"]["indexer_id"] == indexer);
        judged.map(|step| step["detail"]["seeders"].clone())
    };
    assert_eq!(seeders("stubs"), Some(json!(220)), "{got:#}");
    assert_eq!(seeders("a-few"), Some(json!(2)), "{got:#}");
    // #321: one Release from two Indexers is counted once, as the page counts it.
    let choose = steps.iter().find(|step| step["step"] == "choose").unwrap();
    let distinct = choose["detail"]["distinct"].as_u64().unwrap();
    assert!(
        distinct < choose["detail"]["found"].as_u64().unwrap(),
        "{choose:#}"
    );
    assert!(
        choose["reason"]
            .as_str()
            .unwrap()
            .starts_with(&format!("best of {distinct} Releases: ")),
        "{choose:#}"
    );
}

/// #321: a Want whose search took nothing says why, through `want_get` and `want_list`:
/// how many distinct Releases, grouped causes, and the best that missed, in typed data.
#[tokio::test]
async fn a_want_that_took_nothing_says_why() {
    let dir = tempfile::tempdir().unwrap();
    let bowerbird = Bowerbird::start(dir.path()).await;
    let add = json!({"kind": "film", "name": "Dune", "year": 2021, "profile_id": "4k-bluray"});
    let want = bowerbird.call("want_add", add).await;
    let missed = bowerbird
        .until("the search took nothing", async || {
            let got = bowerbird
                .call("want_get", json!({"want_id": want["id"]}))
                .await;
            let missed = &got["want"]["missed"];
            match missed.as_array().map(Vec::len) {
                Some(1) => Ok(missed[0].clone()),
                _ => Err(format!("{got:#}")),
            }
        })
        .await;
    assert_eq!(missed["profile_id"], "4k-bluray", "{missed:#}");
    let releases = missed["releases"].as_u64().unwrap();
    assert!(releases > 1, "{missed:#}");
    let causes = missed["causes"].as_array().unwrap();
    let counted: u64 = causes
        .iter()
        .map(|cause| cause["releases"].as_u64().unwrap())
        .sum();
    assert_eq!(counted, releases, "each Release in one group: {missed:#}");
    assert!(
        causes.iter().any(|cause| cause["ruled_out"] == "no_level"),
        "{missed:#}"
    );
    let best = &missed["best"];
    assert_eq!(best["quality"]["resolution"], "2160p", "{missed:#}");
    assert_eq!(best["quality"]["modifier"], "remux", "{missed:#}");
    assert_eq!(
        best["lacked"], "32.9 GB/h, max 28.0 GB/h",
        "the numbers for this title: {missed:#}"
    );

    let listed = bowerbird.call("want_list", json!({})).await;
    assert_eq!(listed["items"][0]["missed"][0], missed, "{listed:#}");
    assert_eq!(listed["items"][0]["state"], "missing", "{listed:#}");
    let job = bowerbird
        .call("job_get", json!({"job_id": missed["job_id"]}))
        .await;
    let choose = job["steps"]
        .as_array()
        .unwrap()
        .iter()
        .find(|step| step["step"] == "choose")
        .unwrap();
    let reason = choose["reason"].as_str().unwrap();
    assert!(
        reason.ends_with(" · closest Blu-ray 2160p remux 32.9 GB/h, max 28.0 GB/h"),
        "{reason}"
    );
    assert!(!reason.contains("blu_ray"), "no enum names: {reason}");

    // Each Level says in words why it did or did not take that Release.
    let checked = bowerbird
        .call(
            "profile_check",
            json!({"profile": "4k-bluray", "name": best["release_name"],
                   "bytes": best["quality"]["size"], "running_minutes": 120}),
        )
        .await;
    assert_eq!(checked["level"], Value::Null, "{checked:#}");
    assert_eq!(checked["lacked"], best["lacked"], "{checked:#}");
    for level in checked["levels"].as_array().unwrap() {
        assert_eq!(level["met"], false, "{checked:#}");
        assert!(
            level["why"].as_str().unwrap().contains("over"),
            "{checked:#}"
        );
    }
}

/// Announce: Jellyfin hears of a placed film's folder in one call, and of a whole season
/// pack in one more.
#[tokio::test]
async fn jellyfin_is_told_once_per_film_and_once_per_season_pack() {
    let dir = tempfile::tempdir().unwrap();
    let bowerbird = Bowerbird::start(dir.path()).await;
    let film = json!({"kind": "film", "name": "Dune", "year": 2021, "profile_id": "1080p"});
    let want = bowerbird.call("want_add", film).await;
    bowerbird.placed(&want["id"]).await;
    let calls = bowerbird.jellyfin_calls(1).await;
    let folder = dir.path().join("films").join("Dune (2021)");
    assert_eq!(
        calls[0],
        json!({"path": "/Library/Media/Updated", "body": {"Updates": [
            {"Path": folder.to_str().unwrap(), "UpdateType": "Created"}
        ]}}),
        "{calls:#?}"
    );

    let pack = json!({"kind": "show", "name": "Breaking Bad",
                      "scope": {"selection": {"seasons": [1]}, "future": false},
                      "profile_id": "1080p"});
    let want = bowerbird.call("want_add", pack).await;
    let placed = bowerbird.placed(&want["id"]).await;
    assert_eq!(placed["parts"].as_array().unwrap().len(), 7, "{placed:#}");
    let calls = bowerbird.jellyfin_calls(2).await;
    let updates = calls[1]["body"]["Updates"].as_array().unwrap();
    assert_eq!(updates.len(), 1, "one folder for the pack: {calls:#?}");
    let shows = dir.path().join("shows");
    assert!(
        updates[0]["Path"]
            .as_str()
            .unwrap()
            .starts_with(shows.to_str().unwrap()),
        "{calls:#?}"
    );
    // Once the Sink has passed every Event logged so far, nothing more comes of them.
    let newest = bowerbird.call("event_list", json!({"limit": 1})).await["items"][0]["id"].clone();
    bowerbird
        .until("the Sink past every Event", async || {
            let sinks = bowerbird.call("sink_list", json!({})).await;
            let cursor = &sinks["sinks"][0]["cursor"];
            let events = bowerbird.call("event_list", json!({"limit": 500})).await;
            let ids: Vec<&Value> = events["items"]
                .as_array()
                .unwrap()
                .iter()
                .map(|e| &e["id"])
                .collect();
            let at = |id: &Value| ids.iter().position(|seen| *seen == id);
            match (at(cursor), at(&newest)) {
                (Some(cursor), Some(newest)) if cursor <= newest => Ok(()),
                _ => Err(format!("{sinks:#}")),
            }
        })
        .await;
    assert_eq!(bowerbird.jellyfin_calls(0).await.len(), 2);
}

/// Two films named Dune: by name alone the Want waits for a pick, never the first hit.
#[tokio::test]
async fn an_ambiguous_name_waits_for_a_pick() {
    let dir = tempfile::tempdir().unwrap();
    let bowerbird = Bowerbird::start(dir.path()).await;
    let add = json!({"kind": "film", "name": "Dune", "profile_id": "1080p"});
    let want = bowerbird.call("want_add", add).await;
    let want_id = &want["id"];
    let got = bowerbird
        .until("the Want to ask for a pick", async || {
            let got = bowerbird
                .call("want_get", json!({"want_id": want_id}))
                .await;
            if got["want"]["title"]["needs_pick"] == true {
                Ok(got)
            } else {
                Err(format!("{got:#}"))
            }
        })
        .await;
    assert_eq!(got["want"]["matched"], false);
    let listed = bowerbird.call("want_list", json!({})).await;
    assert_eq!(
        listed["items"][0]["title"]["needs_pick"], true,
        "{listed:#}"
    );
    let attempts = bowerbird.call("match_attempt_list", json!({})).await;
    let years: Vec<&Value> = attempts["items"][0]["candidates"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|candidate| candidate["name"] == "Dune")
        .map(|candidate| &candidate["year"])
        .collect();
    assert_eq!(years, [2021, 1984], "{attempts:#}");

    let unpicked = bowerbird
        .http
        .post(format!("{}/api/v1/operations/want_match", bowerbird.url))
        .bearer_auth(SEED_TOKEN)
        .json(&json!({"want_id": want_id}))
        .send()
        .await
        .unwrap();
    assert_eq!(unpicked.status(), 409, "want_match does not guess either");

    let picked = json!({"want_id": want_id, "tmdb_id": 438_631});
    let matched = bowerbird.call("want_match", picked).await;
    assert_eq!(matched["want"]["title"]["year"], 2021);
    assert_eq!(matched["want"]["title"]["needs_pick"], false);
    bowerbird.placed(want_id).await;
}

/// #280: a scan that changes nothing logs no Event, yet `root_list` still says it ran.
#[tokio::test]
async fn root_list_says_when_a_quiet_scan_ran() {
    let dir = tempfile::tempdir().unwrap();
    let bowerbird = Bowerbird::start(dir.path()).await;
    let folder = bowerbird.dir.join("films").join("The Godfather (1972)");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("The Godfather (1972).mkv"), b"video").unwrap();
    bowerbird.call("library_scan", json!({})).await;
    let listed = bowerbird.call("root_list", json!({})).await;
    let first = listed["roots"]["films"]["last_scan"].clone();
    assert_eq!(
        first["adopted"].as_u64().unwrap() + first["known"].as_u64().unwrap(),
        1,
        "{listed:#}"
    );
    let logged = || bowerbird.call("event_list", json!({"name": "library_scanned"}));
    let events = logged().await["items"].as_array().unwrap().len();

    // Timestamps are whole seconds: scan again until one lands in a later second.
    let quiet = bowerbird
        .until("a quiet scan in a later second", async || {
            bowerbird.call("library_scan", json!({})).await;
            let listed = bowerbird.call("root_list", json!({})).await;
            let quiet = listed["roots"]["films"]["last_scan"].clone();
            if quiet["at"].as_str().unwrap() > first["at"].as_str().unwrap() {
                Ok(quiet)
            } else {
                Err(format!("{first:#} then {quiet:#}"))
            }
        })
        .await;
    assert_eq!((&quiet["adopted"], &quiet["known"]), (&json!(0), &json!(1)));
    assert_eq!(logged().await["items"].as_array().unwrap().len(), events);
}

/// #282: the worker's own scan refuses a Root that lost most of its files and marks nothing
/// gone; root_list and one `scan_refused` Warning say so until a person scans it anyway.
#[tokio::test]
async fn a_scheduled_scan_refuses_a_root_that_lost_most_files_until_a_person_confirms() {
    let dir = tempfile::tempdir().unwrap();
    let bowerbird = Bowerbird::start(dir.path()).await;
    let films = bowerbird.dir.join("films");
    let folders: Vec<String> = (1..=10).map(|n| format!("Film {n} (20{n:02})")).collect();
    for folder in &folders {
        std::fs::create_dir_all(films.join(folder)).unwrap();
        std::fs::write(films.join(folder).join(format!("{folder}.mkv")), b"video").unwrap();
    }
    bowerbird.call("library_scan", json!({})).await;
    for folder in &folders[..8] {
        std::fs::remove_dir_all(films.join(folder)).unwrap();
    }
    let data = bowerbird.dir.display();
    let library = json!({
        "roots": {
            "films": {"path": format!("{data}/films"), "storage": {"filesystem": "plain"}},
            "shows": {"path": format!("{data}/shows"), "storage": {"filesystem": "plain"}},
            "standup": {"path": format!("{data}/standup"), "storage": {"filesystem": "plain"}},
        },
        "default_root": "films",
        "placement_script": "if tags.contains(\"standup\") { \"standup\" } else if tags.contains(\"show\") { \"shows\" }\n",
    });
    bowerbird
        .config_apply(json!([{"kind": "library", "id": "library", "item": library}]))
        .await;
    let schedules = bowerbird.call("schedule_list", json!({})).await;
    let scan = schedules["schedules"]
        .as_array()
        .unwrap()
        .iter()
        .find(|schedule| schedule["name"] == "library_scan")
        .unwrap();
    bowerbird
        .call("schedule_run", json!({"schedule_id": scan["id"]}))
        .await;

    let refused = bowerbird
        .until("the worker's scan to refuse films", async || {
            let listed = bowerbird.call("root_list", json!({})).await;
            let refused = listed["roots"]["films"]["refused"].clone();
            if refused.is_null() {
                Err(format!("{listed:#}"))
            } else {
                Ok(refused)
            }
        })
        .await;
    assert_eq!(refused["cause"], "too_many_gone", "{refused:#}");
    assert_eq!(
        (
            &refused["gone"],
            &refused["recorded"],
            &refused["max_gone_percent"]
        ),
        (&json!(8), &json!(10), &json!(10)),
        "{refused:#}"
    );
    bowerbird
        .until("the worker's scan to refuse films again", async || {
            bowerbird
                .call("schedule_run", json!({"schedule_id": scan["id"]}))
                .await;
            let listed = bowerbird.call("root_list", json!({})).await;
            if listed["roots"]["films"]["refused"]["at"] == refused["at"] {
                Err(format!("{listed:#}"))
            } else {
                Ok(())
            }
        })
        .await;
    let warnings = bowerbird.call("warning_list", json!({})).await;
    let kinds: Vec<&Value> = warnings["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|w| &w["kind"])
        .collect();
    assert_eq!(
        kinds,
        [&json!("scan_refused")],
        "nothing marked gone: {warnings:#}"
    );
    assert_eq!(warnings["items"][0]["root_id"], "films");

    let scanned = bowerbird
        .call(
            "library_scan",
            json!({"root_id": "films", "confirm_gone": true}),
        )
        .await;
    assert_eq!(scanned["roots"]["films"]["gone"], 8, "{scanned:#}");
    let listed = bowerbird.call("root_list", json!({})).await;
    assert!(listed["roots"]["films"]["refused"].is_null(), "{listed:#}");
    let warnings = bowerbird.call("warning_list", json!({})).await;
    let warnings = warnings["items"].as_array().unwrap();
    assert_eq!(warnings.len(), 8, "{warnings:#?}");
    assert!(
        warnings.iter().all(|w| w["kind"] == "file_gone"),
        "{warnings:#?}"
    );
}

/// #159 8.4: a film deleted by hand is a Warning a person answers, never a
/// download; removed, it is not taken in again when it reappears.
#[tokio::test]
async fn a_film_deleted_from_disk_raises_a_warning_and_is_not_downloaded() {
    let dir = tempfile::tempdir().unwrap();
    let bowerbird = Bowerbird::start(dir.path()).await;
    let add = json!({"kind": "film", "name": "Dune", "year": 2021, "profile_id": "1080p"});
    let want = bowerbird.call("want_add", add).await;
    let placed = bowerbird.placed(&want["id"]).await;
    let title_id = &placed["want"]["title"]["id"];
    let files = bowerbird.media_files(title_id).await;
    let library = || bowerbird.call("title_list", json!({"name": "Dune"}));
    assert_eq!(library().await["items"][0]["held"], true, "placed: held");
    let on_disk = bowerbird.dir.join("films").join(&files[0]);
    let film = std::fs::read(&on_disk).unwrap();
    std::fs::remove_file(&on_disk).unwrap();

    // The film is the Root's only file: past max_gone_percent, as an unmounted disk is.
    let scanned = bowerbird
        .call("library_scan", json!({"confirm_gone": true}))
        .await;
    assert_eq!(
        scanned["roots"]["films"]["first_gone"],
        json!(files),
        "{scanned:#}"
    );
    let warnings = bowerbird.call("warning_list", json!({})).await;
    let warning = &warnings["items"][0];
    assert_eq!(warning["kind"], "file_gone", "{warnings:#}");
    assert_eq!(warning["answers"], json!(["want", "remove"]));
    // #340: its last file gone, it leaves the Library; the Warning asks whether to want it.
    assert_eq!(library().await["total"], 0, "gone: not held");
    let gone = bowerbird
        .call("title_list", json!({"name": "Dune", "held": false}))
        .await;
    assert_eq!(&gone["items"][0]["title"]["id"], title_id, "{gone:#}");
    let jobs = || bowerbird.call("job_list", json!({"title_id": title_id}));
    let before = jobs().await["items"].as_array().unwrap().len();
    // A Part put back to missing would be searched in one.
    bowerbird.rounds(3).await;
    assert_eq!(jobs().await["items"].as_array().unwrap().len(), before);
    let title = bowerbird
        .call("title_get", json!({"title_id": title_id}))
        .await;
    assert_eq!(
        title["seasons"][0]["parts"][0]["state"], "skipped",
        "{title:#}"
    );

    bowerbird
        .call(
            "warning_answer",
            json!({"warning_id": warning["id"], "answer": "remove"}),
        )
        .await;
    std::fs::write(&on_disk, film).unwrap();
    bowerbird.call("library_scan", json!({})).await;
    let listed = bowerbird.call("title_list", json!({"name": "Dune"})).await;
    assert_eq!(listed["items"], json!([]), "removed stays removed");
    assert_eq!(
        bowerbird.call("warning_list", json!({})).await["items"],
        json!([])
    );
}

/// #337: dismissing hides a Warning from the top of the Library without answering it; it
/// survives a restart, and the Warning raised again shows again.
#[tokio::test]
async fn a_dismissed_warning_stays_open_and_shows_again_when_raised_again() {
    let dir = tempfile::tempdir().unwrap();
    let bowerbird = Bowerbird::start(dir.path()).await;
    let season = bowerbird.dir.join("shows/Fargo/Season 01");
    std::fs::create_dir_all(&season).unwrap();
    let first = season.join("Fargo.S01E01.1080p.mkv");
    let second = season.join("Fargo.S01E02.1080p.mkv");
    for episode in [&first, &second] {
        std::fs::write(episode, b"video").unwrap();
    }
    bowerbird.call("library_scan", json!({})).await;
    std::fs::remove_file(&first).unwrap();
    let gone = json!({"confirm_gone": true});
    bowerbird.call("library_scan", gone.clone()).await;
    let shown = || bowerbird.call("warning_list", json!({"dismissed": false}));
    let warnings = shown().await;
    assert_eq!(warnings["total"], 1, "{warnings:#}");
    let id = warnings["items"][0]["id"].clone();

    let dismissed = bowerbird
        .call("warning_dismiss", json!({"warning_id": id}))
        .await;
    let by = dismissed["dismissed"]["by"].clone();
    assert!(
        by.as_str().is_some_and(|by| !by.is_empty()),
        "{dismissed:#}"
    );
    assert_eq!(shown().await["items"], json!([]));
    let hidden = bowerbird
        .call("warning_list", json!({"dismissed": true}))
        .await;
    assert_eq!(hidden["items"][0]["id"], id, "still open: {hidden:#}");

    drop(bowerbird);
    let bowerbird = Bowerbird::start(dir.path()).await;
    let kept = bowerbird
        .call("warning_get", json!({"warning_id": id}))
        .await;
    assert_eq!(kept["dismissed"]["by"], by, "{kept:#}");

    // The season's other episode goes too: the show's Warning is raised again.
    std::fs::remove_file(&second).unwrap();
    bowerbird.call("library_scan", gone).await;
    let warnings = bowerbird
        .call(
            "warning_list",
            json!({"dismissed": false, "newest_first": true}),
        )
        .await;
    let ids: Vec<&Value> = warnings["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|w| &w["id"])
        .collect();
    assert_eq!(ids.len(), 2, "{warnings:#}");
    assert_eq!(ids[1], &id, "newest first, the dismissed one back");

    bowerbird
        .call("warning_dismiss", json!({"warning_id": id}))
        .await;
    bowerbird
        .call(
            "warning_answer",
            json!({"warning_id": id, "answer": "want", "profile_id": "1080p"}),
        )
        .await;
    let open = bowerbird.call("warning_list", json!({})).await;
    assert!(
        open["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|w| w["id"] != id),
        "answered while dismissed: {open:#}"
    );
}

/// #338, #340: `title_list` finds a Title by part of its name, wanted or in the Library;
/// a film wanted with nothing on disk is a Want only, not in the Library.
#[tokio::test]
async fn title_list_finds_a_wanted_title_by_part_of_its_name() {
    let dir = tempfile::tempdir().unwrap();
    let bowerbird = Bowerbird::start(dir.path()).await;
    // No Release fits 4k-bluray, so nothing ever arrives.
    let add = json!({"kind": "film", "name": "Dune", "year": 2021, "profile_id": "4k-bluray"});
    let want = bowerbird.call("want_add", add).await;
    for held in [json!(false), Value::Null] {
        let listed = bowerbird
            .call("title_list", json!({"name": "dun", "held": held}))
            .await;
        let summary = &listed["items"][0];
        assert_eq!(summary["title"]["id"], want["title"]["id"], "{listed:#}");
        assert_eq!(summary["want_count"], 1, "{listed:#}");
        assert_eq!(summary["held"], false, "{listed:#}");
    }
    let library = bowerbird.call("title_list", json!({"name": "dun"})).await;
    assert_eq!(library["total"], 0, "held by default: {library:#}");
    let none = bowerbird
        .call("title_list", json!({"name": "zzz", "held": null}))
        .await;
    assert_eq!(none["total"], 0, "{none:#}");
}

/// #346: the Library narrows by Tag, Root and resolution together, and Wants by name.
#[tokio::test]
async fn the_library_narrows_by_tag_root_and_resolution() {
    let dir = tempfile::tempdir().unwrap();
    let bowerbird = Bowerbird::start(dir.path()).await;
    for (root, name) in [
        ("standup", "Bo Burnham - Inside (2021) 1080p"),
        ("films", "The Godfather (1972) 2160p"),
        ("films", "Pulp Fiction (1994) 720p"),
    ] {
        let folder = bowerbird.dir.join(root).join(name);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join(format!("{name}.mkv")), b"video").unwrap();
    }
    bowerbird.call("library_scan", json!({})).await;
    bowerbird.adopted_matched().await;
    let names = async |filter: Value| {
        let listed = bowerbird.call("title_list", filter).await;
        let names: Vec<String> = listed["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|summary| summary["title"]["name"].as_str().unwrap().to_owned())
            .collect();
        assert_eq!(listed["total"], names.len(), "{listed:#}");
        names
    };
    let (inside, godfather) = ("Bo Burnham: Inside", "The Godfather");
    assert_eq!(names(json!({"tags": ["standup"]})).await, [inside]);
    assert_eq!(
        names(json!({"tags": ["drama"], "kinds": ["film"]})).await,
        [godfather]
    );
    assert!(
        names(json!({"tags": ["drama", "standup"]}))
            .await
            .is_empty(),
        "every Tag given"
    );
    assert_eq!(names(json!({"root_id": "standup"})).await, [inside]);
    assert_eq!(
        names(json!({"root_id": "films"})).await,
        [godfather, "Pulp Fiction"]
    );
    assert_eq!(
        names(json!({"min_resolution": "1080p"})).await,
        [inside, godfather]
    );
    assert_eq!(
        names(json!({"min_resolution": "1080p", "root_id": "films", "name": "god"})).await,
        [godfather]
    );

    let add = json!({"kind": "film", "name": "Dune", "year": 2021, "profile_id": "4k-bluray"});
    bowerbird.call("want_add", add).await;
    let wants = bowerbird.call("want_list", json!({"name": "DUN"})).await;
    assert_eq!(wants["total"], 1, "{wants:#}");
    let none = bowerbird.call("want_list", json!({"name": "pulp"})).await;
    assert_eq!(none["total"], 0, "{none:#}");
}

/// #346: `title_search` with `local` answers from Bowerbird's Titles, held or wanted, and
/// then from what the metadata source answered before, each title once.
#[tokio::test]
async fn a_local_title_search_answers_from_what_bowerbird_knows() {
    let dir = tempfile::tempdir().unwrap();
    let bowerbird = Bowerbird::start(dir.path()).await;
    let folder = bowerbird.dir.join("films").join("The Godfather (1972)");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("The Godfather (1972).mkv"), b"video").unwrap();
    bowerbird.call("library_scan", json!({})).await;
    // No Release fits 4k-bluray, so nothing ever arrives.
    let add = json!({"kind": "film", "name": "Dune", "year": 2021, "profile_id": "4k-bluray"});
    let want = bowerbird.call("want_add", add).await;
    let local = async |input: Value| {
        let found = bowerbird.call("title_search", input).await;
        found["titles"].as_array().unwrap().clone()
    };
    let named = |found: &[Value]| -> Vec<String> {
        found
            .iter()
            .map(|f| format!("{} ({})", f["title"]["name"], f["title"]["year"]))
            .collect()
    };

    let godfather = local(json!({"local": true, "name": "the god"})).await;
    assert_eq!(named(&godfather), [r#""The Godfather" (1972)"#]);
    assert_eq!(godfather[0]["known"]["held"], true, "{godfather:#?}");
    let dune = local(json!({"local": true, "name": "dune"})).await;
    assert_eq!(named(&dune), [r#""Dune" (2021)"#], "the source not asked");
    assert_eq!(dune[0]["known"]["want_id"], want["id"], "{dune:#?}");
    assert_eq!(dune[0]["known"]["held"], false, "{dune:#?}");

    let source = local(json!({"kind": "film", "name": "Dune"})).await;
    assert!(source.len() >= 2, "{source:#?}");
    let dune = local(json!({"local": true, "name": "dune"})).await;
    assert_eq!(
        named(&dune),
        [
            r#""Dune" (2021)"#,
            r#""Dune" (1984)"#,
            r#""Dune: Part Two" (2024)"#
        ],
        "the whole name first, the Title before the source's; the Title's Dune once"
    );
    assert_eq!(dune[1]["known"], Value::Null, "{dune:#?}");
    assert!(dune[1]["title"]["ids"]["tmdb_id"].is_u64(), "{dune:#?}");
    let older = local(json!({"local": true, "name": "dune", "year": 1984})).await;
    assert_eq!(named(&older), [r#""Dune" (1984)"#]);
    let shows = local(json!({"local": true, "kind": "show", "name": "dune"})).await;
    assert!(shows.is_empty(), "{shows:#?}");
}

/// #181: a film held in 1080p is replaced once its Profile prefers
/// 4K and a 4K release is out, and the 4K file then stays.
#[tokio::test]
async fn a_film_held_in_1080p_is_replaced_by_4k_once_its_profile_prefers_it() {
    let dir = tempfile::tempdir().unwrap();
    // Upgrades come from the comb.
    let bowerbird = Bowerbird::start_with(
        dir.path(),
        QUICK,
        Indexer::Searched,
        AfterPlacing::Keep,
        true,
        false,
    )
    .await;
    let apply = |profile: Value| {
        bowerbird.config_apply(json!([{"kind": "profile", "id": "mine", "item": profile}]))
    };
    // Sizes left out of 1080p: the stub's downloads are tiny files.
    apply(json!({"levels": [{"resolution": "1080p"}]})).await;
    let add = json!({"kind": "film", "name": "Dune", "year": 2021,
                     "profile_id": "mine"});
    let want = bowerbird.call("want_add", add).await;
    let placed = bowerbird.placed(&want["id"]).await;
    let title_id = &placed["want"]["title"]["id"];
    let hd = ["Dune (2021)/Dune (2021) [Bluray-1080p].mkv"];
    assert_eq!(bowerbird.media_files(title_id).await, hd);

    // Aimed at a remux, so the one on offer is on target.
    apply(json!({"levels": [
        {"resolution": "2160p", "target_gb_per_hour": 32},
        {"resolution": "1080p"},
    ]}))
    .await;
    let checked = bowerbird
        .call(
            "profile_check",
            json!({"profile": "mine", "name": "Dune.2021.2160p.UHD.BluRay.REMUX.HDR.HEVC-BOWER",
                   "bytes": 65_820_000_000_u64}),
        )
        .await;
    assert_eq!(
        (&checked["level"], &checked["on_target"]),
        (&json!(1), &json!(true)),
        "{checked:#}"
    );
    let files = bowerbird.upgraded(title_id, "2160p").await;
    assert!(bowerbird.dir.join("films").join(&files[0]).is_file());
    assert!(!bowerbird.dir.join("films").join(hd[0]).exists(), "retired");

    let jobs = || bowerbird.call("job_list", json!({"title_id": title_id}));
    let upgraded = jobs().await["items"].as_array().unwrap().len();
    bowerbird.rounds(3).await;
    assert_eq!(
        jobs().await["items"].as_array().unwrap().len(),
        upgraded,
        "nothing better is searched for once 4K is held"
    );
}

fn real_seconds() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs_f64()
}

/// Now on a Bowerbird started on the Playground clock from `since`, Unix seconds.
#[allow(clippy::cast_possible_truncation, reason = "Unix seconds")]
fn clock_now(since: i64) -> i64 {
    #[allow(clippy::cast_precision_loss, reason = "Unix seconds fit an f64")]
    let since_f = since as f64;
    (since_f + (real_seconds() - since_f) * f64::from(CLOCK_RATE)) as i64
}

/// choosing.md through the Stubs' out-today film: collected while its Releases come, chosen
/// at the stated time, and its remux, a higher level, collected and taken once it is out.
#[tokio::test]
async fn a_film_out_today_is_collected_then_chosen_and_its_remux_taken_later() {
    let dir = tempfile::tempdir().unwrap();
    let mut settings = stub_settings(dir.path(), QUICK);
    // The usual Feed then holds still while the test moves the Stub's clock.
    settings.feed_every = Duration::from_secs(3600);
    let stubs = Stubs::start(settings).await.unwrap();
    #[allow(clippy::cast_possible_truncation, reason = "Unix seconds")]
    let since = real_seconds() as i64;
    let bowerbird = Bowerbird::start_on_clock(dir.path(), stubs, since).await;
    // The playground's 4k-in-minutes: a remux level over an unsized web one.
    let profile = json!({"choose_after_hours": 0.1, "levels": [
        {"resolution": "2160p", "min_gb_per_hour": 20, "max_gb_per_hour": 45,
         "target_gb_per_hour": 32},
        {"resolution": "2160p"},
        {"resolution": "1080p"},
    ]});
    let item = json!([{"kind": "profile", "id": "4k-in-minutes", "item": profile}]);
    bowerbird.config_apply(item).await;
    // Ahead of Bowerbird's clock, so the Feed brings the next two before it chooses.
    let first = clock_now(since) + 10 * 60;
    let at = |minutes: u64| first + i64::try_from(minutes * 60).unwrap();
    let timestamp = bowerbird_core::date::timestamp;
    bowerbird.stubs.hold_feed_at(first);
    let add = json!({"kind": "film", "name": OUT_TODAY.0, "profile_id": "4k-in-minutes"});
    let want = bowerbird.call("want_add", add).await;
    let collecting = async |count: usize| {
        bowerbird
            .until(&format!("{count} collected"), async || {
                let got = bowerbird
                    .call("want_get", json!({"want_id": want["id"]}))
                    .await;
                let collecting = &got["want"]["collecting"][0];
                match collecting["collected"].as_array() {
                    Some(collected) if collected.len() == count => Ok(collecting.clone()),
                    _ => Err(format!("{got:#}")),
                }
            })
            .await
    };
    let seen = collecting(1).await;
    let choose_at = timestamp(at(6));
    assert_eq!(seen["choose_at"], json!(choose_at), "{seen:#}");
    assert_eq!(
        seen["collected"][0]["published_at"],
        json!(timestamp(first))
    );
    for (count, &(minutes, ..)) in (2..).zip(&OUT_TODAY_SEQUENCE[1..3]) {
        bowerbird.stubs.hold_feed_at(at(minutes));
        collecting(count).await;
    }
    let seen = collecting(3).await;
    // The name carries the film's year, which moves with the real date: match the tag.
    let proper = OUT_TODAY_SEQUENCE[2].1;
    assert!(
        seen["best"].as_str().unwrap().ends_with(proper) && seen["level"] == json!(2),
        "{seen:#}"
    );
    // #368: one row per name, its Indexers beside it, the best first, with what a page shows.
    let collected = seen["collected"].as_array().unwrap();
    assert_eq!(collected[0]["name"], seen["best"], "{seen:#}");
    let mut names: Vec<&str> = collected
        .iter()
        .map(|r| r["name"].as_str().unwrap())
        .collect();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), collected.len(), "{seen:#}");
    for row in collected {
        assert!(!row["indexers"].as_array().unwrap().is_empty(), "{seen:#}");
        assert!(row["quality"]["resolution"].is_string(), "{seen:#}");
    }
    let got = bowerbird
        .call("want_get", json!({"want_id": want["id"]}))
        .await;
    assert_eq!(got["want"]["state"], "choosing", "{got:#}");

    let placed = bowerbird.placed(&want["id"]).await;
    let title_id = &placed["want"]["title"]["id"];
    let jobs = bowerbird
        .call("job_list", json!({"title_id": title_id}))
        .await;
    let job = &jobs["items"][0];
    assert!(
        job["release_name"].as_str().unwrap().ends_with(proper),
        "{jobs:#}"
    );
    let chose = async |job_id: &Value| {
        let job = bowerbird.call("job_get", json!({"job_id": job_id})).await;
        let steps = job["steps"].as_array().unwrap();
        let choose = steps.iter().find(|step| step["step"] == "choose").unwrap();
        choose["happened_at"].as_str().unwrap().to_owned()
    };
    assert!(
        chose(&job["id"]).await >= choose_at,
        "chosen at the time it said"
    );

    // A higher level: collected from its own publish time, then taken.
    let remux = OUT_TODAY_SEQUENCE[3];
    bowerbird.stubs.hold_feed_at(at(remux.0));
    bowerbird.upgraded(title_id, "Remux").await;
    let jobs = bowerbird
        .call("job_list", json!({"title_id": title_id}))
        .await;
    let job = &jobs["items"][0];
    assert!(
        job["release_name"].as_str().unwrap().ends_with(remux.1),
        "{jobs:#}"
    );
    assert!(chose(&job["id"]).await >= timestamp(at(remux.0 + 6)));
}

#[tokio::test]
async fn a_show_episode_want_is_placed_from_the_stubs() {
    let dir = tempfile::tempdir().unwrap();
    let bowerbird = Bowerbird::start(dir.path()).await;
    let add = json!({"kind": "show", "name": "Breaking Bad",
                     "scope": {"selection": {"parts": [{"season": 1, "number": 1}]}, "future": false},
                     "profile_id": "1080p"});
    let want = bowerbird.call("want_add", add.clone()).await;

    let placed = bowerbird.placed(&want["id"]).await;
    let files = bowerbird.media_files(&placed["want"]["title"]["id"]).await;
    assert_eq!(files.len(), 1, "{files:?}");
    assert!(files[0].contains("S01E01"), "{files:?}");
    assert!(bowerbird.dir.join("shows").join(&files[0]).is_file());

    // Wanted again: the same Title, its episode already in the Library.
    let again = bowerbird.call("want_add", add).await;
    let replaced = bowerbird.placed(&again["id"]).await;
    assert_eq!(
        replaced["want"]["title"]["id"],
        placed["want"]["title"]["id"]
    );
    let jobs = bowerbird
        .call("job_list", json!({"want_id": again["id"]}))
        .await;
    assert_eq!(jobs["items"], json!([]), "nothing downloaded twice");
}

/// #363: shows from Skyhook and films from Radarr's metadata service, with no TMDB key at
/// all: search, want, match, download, place and refresh.
#[tokio::test]
async fn keyless_sources_take_a_show_and_a_film_from_search_to_refresh() {
    let dir = tempfile::tempdir().unwrap();
    let bowerbird = Bowerbird::start_on_keyless_sources(dir.path()).await;

    let shows = bowerbird
        .call(
            "title_search",
            json!({"kind": "show", "name": "Breaking Bad"}),
        )
        .await;
    let show = &shows["titles"][0]["title"];
    assert_eq!(show["ids"]["tvdb_id"], 81189, "{shows:#}");
    let looked = bowerbird
        .call(
            "title_lookup",
            json!({"kind": "show", "tvdb_id": show["ids"]["tvdb_id"]}),
        )
        .await;
    assert_eq!(looked["title"]["parts"].as_array().unwrap().len(), 62);
    let want = bowerbird
        .call(
            "want_add",
            json!({"kind": "show", "name": "Breaking Bad", "ids": show["ids"],
                   "scope": {"selection": {"parts": [{"season": 1, "number": 1}]}, "future": false},
                   "profile_id": "1080p"}),
        )
        .await;
    let placed = bowerbird.placed(&want["id"]).await;
    let show_id = placed["want"]["title"]["id"].clone();
    let files = bowerbird.media_files(&show_id).await;
    assert!(files[0].contains("S01E01"), "{files:?}");

    let films = bowerbird
        .call(
            "title_search",
            json!({"kind": "film", "name": "Dune", "year": 2021}),
        )
        .await;
    assert_eq!(
        films["titles"][0]["title"]["ids"]["tmdb_id"], 438631,
        "{films:#}"
    );
    // Matched by the worker, by name and year, from Radarr's metadata service.
    let film = bowerbird
        .call(
            "want_add",
            json!({"kind": "film", "name": "Dune", "year": 2021, "profile_id": "1080p"}),
        )
        .await;
    let placed = bowerbird.placed(&film["id"]).await;
    let files = bowerbird.media_files(&placed["want"]["title"]["id"]).await;
    assert_eq!(files, ["Dune (2021)/Dune (2021) [Bluray-1080p].mkv"]);

    let refreshed = bowerbird
        .call("title_refresh", json!({"title_id": show_id}))
        .await;
    assert_eq!(refreshed["failed"], json!([]), "{refreshed:#}");
    assert_eq!(refreshed["refreshed"][0]["title_id"], show_id);
    let warnings = bowerbird.call("warning_list", json!({})).await;
    assert_eq!(warnings["items"], json!([]), "{warnings:#}");
}

#[tokio::test]
async fn the_placement_script_puts_a_standup_special_and_a_drama_in_different_roots() {
    let dir = tempfile::tempdir().unwrap();
    let bowerbird = Bowerbird::start(dir.path()).await;
    let mut placed = Vec::new();
    for (name, year) in [("Bo Burnham: Inside", 2021), ("The Godfather", 1972)] {
        let add = json!({"kind": "film", "name": name, "year": year, "profile_id": "1080p"});
        let want = bowerbird.call("want_add", add).await;
        placed.push(bowerbird.placed(&want["id"]).await);
    }
    let [standup, drama] = [&placed[0]["want"]["title"], &placed[1]["want"]["title"]];
    let tags = |title: &Value| title["tags"].as_array().unwrap().clone();
    assert!(tags(standup).contains(&json!("standup")), "{standup:#}");
    assert!(tags(drama).contains(&json!("drama")), "{drama:#}");
    let files = bowerbird.media_files(&standup["id"]).await;
    assert!(
        bowerbird.dir.join("standup").join(&files[0]).is_file(),
        "{files:?}"
    );
    let files = bowerbird.media_files(&drama["id"]).await;
    assert!(
        bowerbird.dir.join("films").join(&files[0]).is_file(),
        "{files:?}"
    );

    // Its file is in standup already, so taking the Tag away moves nothing.
    let removed = bowerbird
        .call(
            "tag_remove",
            json!({"title_id": standup["id"], "tag": "standup"}),
        )
        .await;
    assert!(!tags(&removed).contains(&json!("standup")), "{removed:#}");
    let explained = bowerbird
        .call("placement_explain", json!({"title_id": standup["id"]}))
        .await;
    assert_eq!(explained["choice"]["root_id"], "standup", "{explained:#}");
    assert_eq!(explained["choice"]["already_there"], true, "{explained:#}");

    // Other windows hear of it. Only a change to the Tags a Title shows is logged: removing
    // it again, removing one it never had, or adding a Classifier one is quiet.
    for (operation, title, tag) in [
        ("tag_remove", standup, "standup"),
        ("tag_remove", standup, "western"),
        ("tag_add", drama, "drama"),
        ("tag_add", standup, "standup"),
        ("tag_add", standup, "standup"),
    ] {
        let input = json!({"title_id": title["id"], "tag": tag});
        bowerbird.call(operation, input).await;
    }
    let logged = |name| {
        let bowerbird = &bowerbird;
        async move {
            let events = bowerbird
                .call("event_list", json!({"name": name, "limit": 10}))
                .await;
            events["items"].as_array().unwrap().clone()
        }
    };
    let events = logged("tag_removed").await;
    assert_eq!(events.len(), 1, "{events:#?}");
    assert_eq!(events[0]["tag"], "standup");
    assert_eq!(events[0]["title"]["id"], standup["id"]);
    assert!(events[0]["by"].as_str().unwrap().starts_with("user_"));
    let events = logged("tag_added").await;
    assert_eq!(events.len(), 1, "{events:#?}");
    assert_eq!(events[0]["tag"], "standup");
    assert_eq!(events[0]["title"]["id"], standup["id"]);
}

/// #233: films a person drops into a Root get their metadata with nobody asking, and a
/// Tag that arrives later never moves a file already there.
#[tokio::test]
async fn films_dropped_into_a_root_get_their_metadata_on_their_own() {
    let dir = tempfile::tempdir().unwrap();
    let bowerbird = Bowerbird::start(dir.path()).await;
    for folder in ["Bo Burnham - Inside (2021)", "The Godfather (1972)"] {
        let path = bowerbird.dir.join("films").join(folder);
        std::fs::create_dir_all(&path).unwrap();
        std::fs::write(path.join(format!("{folder}.mkv")), b"video").unwrap();
    }
    let scanned = bowerbird.call("library_scan", json!({})).await;
    let films = &scanned["roots"]["films"];
    assert_eq!(
        (&films["adopted"], &films["known"]),
        (&json!(2), &json!(0)),
        "{scanned:#}"
    );
    bowerbird.adopted_matched().await;
    let listed = bowerbird.call("title_list", json!({})).await;
    let title = |name: &str| {
        listed["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|summary| &summary["title"])
            .find(|title| title["name"] == name)
            .cloned()
            .unwrap_or_else(|| panic!("no {name}: {listed:#}"))
    };
    let (standup, drama) = (title("Bo Burnham: Inside"), title("The Godfather"));
    assert_eq!(standup["ids"]["tmdb_id"], 823_754, "{standup:#}");
    let poster = bowerbird
        .http
        .get(standup["poster"].as_str().unwrap())
        .send()
        .await
        .unwrap();
    assert_eq!(poster.headers()["content-type"], "image/svg+xml");
    assert!(poster.text().await.unwrap().contains("Bo Burnham"));
    let tags = |title: &Value| title["tags"].as_array().unwrap().clone();
    assert!(tags(&standup).contains(&json!("standup")), "{standup:#}");
    assert!(tags(&drama).contains(&json!("drama")), "{drama:#}");

    // The script sends stand-up to its own Root, but this one's file is in films already.
    let explained = bowerbird
        .call("placement_explain", json!({"title_id": standup["id"]}))
        .await;
    assert_eq!(explained["choice"]["root_id"], "films", "{explained:#}");
    assert_eq!(explained["choice"]["already_there"], true, "{explained:#}");
    let path = "Bo Burnham - Inside (2021)/Bo Burnham - Inside (2021).mkv";
    assert_eq!(bowerbird.media_files(&standup["id"]).await, [path]);
    assert!(bowerbird.dir.join("films").join(path).is_file());
}

/// #159 9.6: an agent adds an Indexer, changes a Profile's Levels and the Placement script
/// through operations alone; the files follow and the running process uses them at once.
#[tokio::test]
async fn an_agent_changes_config_through_operations_alone() {
    let dir = tempfile::tempdir().unwrap();
    let bowerbird = Bowerbird::start(dir.path()).await;
    // Provisioned on the host by its operator, as every secret is (#203).
    let key = dir.path().join("indexer_key");
    std::fs::write(&key, "hunter2\n").unwrap();
    let stubs = bowerbird
        .call("config_get", json!({"kind": "indexer", "id": "stubs"}))
        .await;
    let url = &stubs["item"]["url"];

    let plain = json!([{"kind": "indexer", "id": "added",
                        "item": {"url": url, "api_key": "hunter2", "feed": false}}]);
    let plan = bowerbird
        .call("config_plan", json!({"changes": plain}))
        .await;
    assert_eq!(plan["errors"][0]["field"], "api_key", "{plan:#}");
    assert!(!plan.to_string().contains("hunter2"), "{plan:#}");

    bowerbird
        .config_apply(json!([{"kind": "indexer", "id": "added",
                              "item": {"url": url, "api_key": {"file": key}, "feed": false}}]))
        .await;
    let written = std::fs::read_to_string(dir.path().join("config/indexers/added.yaml")).unwrap();
    assert!(!written.contains("hunter2"), "{written}");
    let searched = bowerbird
        .call(
            "indexer_test",
            json!({"indexer_id": "added", "query": {"kind": "film", "name": "Dune", "year": 2021,
                   "ids": {"tmdb_id": null, "imdb_id": null, "tvdb_id": null}}}),
        )
        .await;
    assert!(
        !searched["releases"].as_array().unwrap().is_empty(),
        "{searched:#}"
    );

    // The old form is refused, saying how to write levels.
    let old = json!([{"kind": "profile", "id": "hd",
                      "item": {"tiers": [{"name": "HD", "matches": "true"}]}}]);
    let plan = bowerbird.call("config_plan", json!({"changes": old})).await;
    assert_eq!(plan["errors"][0]["field"], "tiers", "{plan:#}");
    assert!(
        plan["errors"][0]["message"]
            .as_str()
            .unwrap()
            .contains("write `levels:` best first"),
        "{plan:#}"
    );

    let listed = bowerbird.call("profile_list", json!({})).await;
    let levels_of = |id: &str| json!(levels(&listed, id));
    let profile =
        |id: &str| json!([{"kind": "profile", "id": "hd", "item": {"levels": levels_of(id)}}]);
    bowerbird.config_apply(profile("1080p")).await;
    let applied = bowerbird.config_apply(profile("4k-preferred")).await;
    assert_eq!(applied["changes"][0]["action"], "update", "{applied:#}");
    let now = bowerbird.call("profile_list", json!({})).await;
    assert_eq!(json!(levels(&now, "hd")), levels_of("4k-preferred"));
    let written = std::fs::read_to_string(dir.path().join("config/profiles/hd.yaml")).unwrap();
    assert!(written.contains("levels:"), "{written}");

    let library = bowerbird
        .call("config_get", json!({"kind": "library", "id": "library"}))
        .await;
    let mut item = library["item"].clone();
    item["placement_script"] = json!("\"standup\"\n");
    let changes = json!([{"kind": "library", "id": "library", "item": item}]);
    let plan = bowerbird
        .call("config_plan", json!({"changes": changes}))
        .await;
    let shown = plan["changes"][0]["diff"].as_str().unwrap();
    assert!(shown.contains("+  \"standup\""), "{shown}");
    // A Root inside Bowerbird's own folders, or inside another Root, is refused.
    let mut overlapping = item.clone();
    overlapping["roots"]["work"] = json!({"path": bowerbird.dir.join("workspaces/films")});
    overlapping["roots"]["inner"] = json!({"path": bowerbird.dir.join("films/inner")});
    let refused = bowerbird
        .call(
            "config_plan",
            json!({"changes": [{"kind": "library", "id": "library", "item": overlapping}]}),
        )
        .await;
    let fields: Vec<&str> = refused["errors"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|error| error["field"].as_str())
        .collect();
    assert_eq!(
        fields,
        ["roots.films.path", "roots.inner.path", "roots.work.path"],
        "{refused:#}"
    );
    assert!(
        refused
            .to_string()
            .contains("is inside engine.workspace_dir"),
        "{refused:#}"
    );
    bowerbird.config_apply(changes).await;
    let add = json!({"kind": "film", "name": "The Godfather", "year": 1972, "profile_id": "1080p"});
    let want = bowerbird.call("want_add", add).await;
    let placed = bowerbird.placed(&want["id"]).await;
    let files = bowerbird.media_files(&placed["want"]["title"]["id"]).await;
    assert!(
        bowerbird.dir.join("standup").join(&files[0]).is_file(),
        "{files:?}"
    );

    let events = bowerbird
        .call("event_list", json!({"name": "config_applied", "limit": 10}))
        .await;
    assert_eq!(events["items"].as_array().unwrap().len(), 4, "{events:#}");
    let by = events["items"][0]["by"].as_str().unwrap_or_default();
    assert!(by.starts_with("user_"), "the seed user: {events:#}");
    let shown = bowerbird.call("config_list", json!({})).await;
    assert!(!shown.to_string().contains("hunter2"), "{shown:#}");
    assert!(!events.to_string().contains("hunter2"), "{events:#}");
}

#[tokio::test]
async fn an_anime_episode_is_searched_by_its_absolute_number() {
    let dir = tempfile::tempdir().unwrap();
    let bowerbird = Bowerbird::start(dir.path()).await;
    // S02E03 follows season 1's 25 episodes: the Indexer is asked for `Attack on Titan 28`.
    let add = json!({"kind": "anime", "name": "Attack on Titan",
                     "scope": {"selection": {"parts": [{"season": 2, "number": 3}]}, "future": false},
                     "profile_id": "1080p"});
    let want = bowerbird.call("want_add", add).await;

    let placed = bowerbird.placed(&want["id"]).await;
    let files = bowerbird.media_files(&placed["want"]["title"]["id"]).await;
    assert_eq!(files.len(), 1, "{files:?}");
    assert!(files[0].contains("S02E03"), "{files:?}");
    // The BluRay under its romaji title carries no ids: the alias from TMDB ties it.
    let jobs = bowerbird
        .call("job_list", json!({"want_id": want["id"]}))
        .await;
    assert_eq!(
        jobs["items"][0]["release_name"], "[KAZE] Shingeki no Kyojin - 28 (1080p BluRay x264)",
        "{jobs:#}"
    );
    assert_eq!(
        placed["want"]["title"]["aliases"],
        json!(["Shingeki no Kyojin"])
    );
}

/// #371: Skyhook's own Absolute numbers are stored on the Parts and name the Release.
#[tokio::test]
async fn an_anime_from_skyhook_keeps_the_sources_absolute_numbers() {
    let dir = tempfile::tempdir().unwrap();
    let bowerbird = Bowerbird::start_on_keyless_sources(dir.path()).await;
    let add = json!({"kind": "anime", "name": "Attack on Titan",
                     "scope": {"selection": {"parts": [{"season": 2, "number": 3}]}, "future": false},
                     "profile_id": "1080p"});
    let want = bowerbird.call("want_add", add).await;
    let placed = bowerbird.placed(&want["id"]).await;

    let title = bowerbird
        .call(
            "title_get",
            json!({"title_id": placed["want"]["title"]["id"]}),
        )
        .await;
    let season = title["seasons"]
        .as_array()
        .unwrap()
        .iter()
        .find(|group| group["season"] == 2)
        .unwrap();
    let third = season["parts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|part| part["number"] == 3)
        .unwrap();
    assert_eq!(third["absolute"], 28, "{season:#}");
    let jobs = bowerbird
        .call("job_list", json!({"want_id": want["id"]}))
        .await;
    let release = jobs["items"][0]["release_name"].as_str().unwrap();
    assert!(release.contains(" - 28 "), "{jobs:#}");
}

#[tokio::test]
async fn a_running_download_reports_progress_and_each_step_an_event() {
    let dir = tempfile::tempdir().unwrap();
    let takes = Duration::from_secs(2)..Duration::from_secs(3);
    let bowerbird = Bowerbird::start_downloading_for(dir.path(), takes).await;
    let add = json!({"kind": "film", "name": "Dune", "year": 2021,
                     "profile_id": "1080p"});
    let want = bowerbird.call("want_add", add).await;

    // The engine polls each second, so it sees the Download mid-way at least once.
    let job = bowerbird
        .until("the Download mid-way", async || {
            let jobs = bowerbird
                .call("job_list", json!({"want_id": want["id"]}))
                .await;
            let job = &jobs["items"][0];
            let progress = job["download"]["progress"].as_f64().unwrap_or(0.0);
            if job["download"]["state"] == "downloading" && progress > 0.0 {
                Ok(job.clone())
            } else {
                Err(format!("{jobs:#}"))
            }
        })
        .await;
    let got = bowerbird
        .call("want_get", json!({"want_id": want["id"]}))
        .await;
    let title_id = got["want"]["title"]["id"].clone();
    let download = &job["download"];
    assert!(download["progress"].as_f64().unwrap() < 1.0, "{download}");
    assert!(download["bytes"].as_u64().unwrap() > 0, "{download}");
    assert!(
        download["bytes_per_second"].as_u64().unwrap() > 0,
        "{download}"
    );
    assert!(download["seconds_left"].as_u64().is_some(), "{download}");
    assert_eq!(download["part_ids"], job["part_ids"]);

    let title = bowerbird
        .call("title_get", json!({"title_id": title_id}))
        .await;
    assert_eq!(title["downloads"].as_array().unwrap().len(), 1, "{title:#}");
    // Nothing held yet, so only a Want.
    let listed = bowerbird
        .call("title_list", json!({"name": "Dune", "held": false}))
        .await;
    let summary = listed["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|summary| summary["title"]["id"] == title_id)
        .unwrap();
    assert_eq!(
        summary["downloads"].as_array().unwrap().len(),
        1,
        "{summary:#}"
    );
    assert_eq!(
        summary["downloads"][0]["client_download_id"],
        job["client_download_id"]
    );

    bowerbird.placed(&want["id"]).await;
    let title = bowerbird
        .call("title_get", json!({"title_id": title_id}))
        .await;
    assert_eq!(title["downloads"], json!([]), "forgotten once placed");
    let events = bowerbird.events_of(&want["id"]).await;
    let steps: Vec<&str> = events
        .iter()
        .map(String::as_str)
        .filter(|name| name.starts_with("release_"))
        .collect();
    assert_eq!(
        steps,
        ["release_chosen", "release_grabbed", "release_placed"],
        "{events:?}"
    );
}

#[tokio::test]
async fn episodes_carry_their_names() {
    let dir = tempfile::tempdir().unwrap();
    let bowerbird = Bowerbird::start(dir.path()).await;
    let add = json!({"kind": "show", "name": "Breaking Bad",
                     "scope": {"selection": {"seasons": [1]}, "future": false},
                     "profile_id": "1080p"});
    let want = bowerbird.call("want_add", add).await;
    let placed = bowerbird.placed(&want["id"]).await;
    let title = bowerbird
        .call(
            "title_get",
            json!({"title_id": placed["want"]["title"]["id"]}),
        )
        .await;
    let first = title["seasons"]
        .as_array()
        .unwrap()
        .iter()
        .find(|group| group["season"] == 1)
        .unwrap();
    assert_eq!(first["parts"][0]["name"], "Pilot", "{first:#}");
    let listed = bowerbird
        .call("title_list", json!({"name": "Breaking Bad"}))
        .await;
    let summary = &listed["items"][0];
    assert_eq!(
        (
            summary["parts_out"].clone(),
            summary["parts_available"].clone()
        ),
        (json!(7), json!(7)),
        "{summary:#}"
    );
}

#[tokio::test]
async fn a_stored_rar_set_is_unpacked_verified_and_placed() {
    let dir = tempfile::tempdir().unwrap();
    let bowerbird = Bowerbird::start(dir.path()).await;
    // The Stubs pack every Alien Release in a stored RAR set: .rar, .r00, .r01.
    let add = json!({"kind": "film", "name": "Alien", "year": 1979,
                     "profile_id": "1080p"});
    let want = bowerbird.call("want_add", add).await;

    let placed = bowerbird.placed(&want["id"]).await;
    let files = bowerbird.media_files(&placed["want"]["title"]["id"]).await;
    assert_eq!(files, ["Alien (1979)/Alien (1979) [Bluray-1080p].mkv"]);
    let jobs = bowerbird
        .call("job_list", json!({"want_id": want["id"]}))
        .await;
    let job = bowerbird
        .call("job_get", json!({"job_id": jobs["items"][0]["id"]}))
        .await;
    let steps: Vec<(&str, &str, &str)> = job["steps"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|step| step["stage"] == "process" || step["step"] == "verify")
        .map(|step| {
            (
                step["stage"].as_str().unwrap(),
                step["step"].as_str().unwrap(),
                step["reason"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        steps,
        [
            ("process", "processor unpack", "done"),
            (
                "place",
                "verify",
                "Alien.1979.1080p.BluRay.x264-PLUME.mkv: 2h 1m, 1920x1080"
            ),
        ],
        "{job:#}"
    );
    let release = dir
        .path()
        .join("downloads/Alien.1979.1080p.BluRay.x264-PLUME");
    assert!(
        release
            .join("alien.1979.1080p.bluray.x264-plume.r01")
            .is_file(),
        "the volumes keep seeding"
    );
    let left = std::fs::read_dir(dir.path().join("workspaces")).map_or(0, Iterator::count);
    assert_eq!(left, 0, "the unpacked files are removed after Place");
}

#[tokio::test]
async fn an_encrypted_release_is_refused_with_its_reason() {
    let dir = tempfile::tempdir().unwrap();
    let bowerbird = Bowerbird::start(dir.path()).await;
    // The Stubs put every Arrival Release behind a password.
    let add = json!({"kind": "film", "name": "Arrival", "year": 2016,
                     "profile_id": "1080p"});
    let want = bowerbird.call("want_add", add).await;

    let refused = bowerbird
        .until("the encrypted Release refused", async || {
            let refused = bowerbird
                .call("refusal_list", json!({"want_id": want["id"]}))
                .await;
            let first = refused["refusals"]
                .as_array()
                .unwrap()
                .iter()
                .find(|refusal| refusal["release_name"] == "Arrival.2016.1080p.BluRay.x264-PLUME");
            first.cloned().ok_or_else(|| format!("{refused:#}"))
        })
        .await;
    assert_eq!(refused["reason"], "encrypted archive", "{refused:#}");

    // #321: the give-ups are said once, with a count, the names beside.
    let needs_help = bowerbird
        .until("Arrival needs help", async || {
            let listed = bowerbird
                .call("event_list", json!({"name": "part_needs_help"}))
                .await;
            listed["items"]
                .as_array()
                .and_then(|items| items.first().cloned())
                .ok_or_else(|| format!("{listed:#}"))
        })
        .await;
    let names = needs_help["release_names"].as_array().unwrap();
    assert!(names.len() > 1, "{needs_help:#}");
    assert_eq!(
        needs_help["reason"],
        format!("{} failed: encrypted archive", names.len()),
        "{needs_help:#}"
    );
    let job = bowerbird
        .call("job_get", json!({"job_id": needs_help["job_id"]}))
        .await;
    let step = job["steps"]
        .as_array()
        .unwrap()
        .iter()
        .find(|step| step["step"] == "needs help")
        .unwrap();
    assert_eq!(step["detail"]["release_names"], json!(names), "{step:#}");
}

/// #354: under `any`, Arrival has four acceptable Releases and `engine.max_failures` stops
/// after three, as designed. The reason says one was left; searching again with the
/// Refusals kept tries it.
#[tokio::test]
async fn a_part_that_stops_with_releases_left_says_so_and_tries_them_when_asked() {
    let dir = tempfile::tempdir().unwrap();
    let bowerbird = Bowerbird::start(dir.path()).await;
    let add = json!({"kind": "film", "name": "Arrival", "year": 2016, "profile_id": "any"});
    let want = bowerbird.call("want_add", add).await;
    let needs_help = async |count: usize| {
        bowerbird
            .until(
                &format!("Arrival needs help, {count} given up on"),
                async || {
                    let listed = bowerbird
                        .call("event_list", json!({"name": "part_needs_help"}))
                        .await;
                    let items = listed["items"].as_array().unwrap();
                    items
                        .iter()
                        .find(|event| event["release_names"].as_array().unwrap().len() == count)
                        .cloned()
                        .ok_or_else(|| format!("{listed:#}"))
                },
            )
            .await
    };
    let stopped = needs_help(3).await;
    assert_eq!(
        stopped["reason"], "3 failed: encrypted archive · 1 not tried",
        "{stopped:#}"
    );
    let got = bowerbird
        .call("want_get", json!({"want_id": want["id"]}))
        .await;
    assert_eq!(got["want"]["state"], "needs_help", "{got:#}");
    let left = "Arrival.2016.720p.WEB-DL.DDP5.1.x264-NESTLE";
    let refused = bowerbird
        .call("refusal_list", json!({"want_id": want["id"]}))
        .await;
    assert_eq!(
        refused["untried"],
        json!([{"part_id": stopped["part"]["id"], "release_names": [left]}]),
        "{refused:#}"
    );

    let keep = json!({"part_id": stopped["part"]["id"], "keep": true});
    let cleared = bowerbird.call("refusal_clear", keep).await;
    assert_eq!(cleared["cleared"], 0, "{cleared:#}");
    bowerbird
        .call("want_search", json!({"want_id": want["id"]}))
        .await;
    let again = needs_help(4).await;
    assert_eq!(again["release_names"][0], left, "{again:#}");
    assert!(
        again["reason"]
            .as_str()
            .unwrap()
            .ends_with("failed: encrypted archive"),
        "none left: {again:#}"
    );
}

#[tokio::test]
async fn a_failed_download_is_refused_and_the_next_release_placed() {
    let dir = tempfile::tempdir().unwrap();
    let bowerbird = Bowerbird::start(dir.path()).await;
    // Each film's best Release misbehaves in the Stubs, as its group says.
    let films = [
        ("Gladiator", 2000, "STALL", "stalled: no data for "),
        ("Pulp Fiction", 1994, "NOSEEDS", "stalled: no progress for "),
        ("Inception", 2010, "ERROR", "qBittorrent error"),
        ("Interstellar", 2014, "SAMPLE", " GB of "),
        ("Whiplash", 2014, "REJECT", "did not add"),
    ];
    let mut wants = Vec::new();
    for (name, year, _, _) in films {
        let add = json!({"kind": "film", "name": name, "year": year,
                         "profile_id": "1080p"});
        wants.push(bowerbird.call("want_add", add).await);
    }
    for ((name, year, group, reason), want) in films.into_iter().zip(&wants) {
        let placed = bowerbird.placed(&want["id"]).await;
        let files = bowerbird.media_files(&placed["want"]["title"]["id"]).await;
        assert_eq!(
            files,
            [format!(
                "{name} ({year})/{name} ({year}) [Bluray-1080p].mkv"
            )]
        );
        let refused = bowerbird
            .call(
                "refusal_list",
                json!({"title_id": placed["want"]["title"]["id"]}),
            )
            .await;
        let refusals = refused["refusals"].as_array().unwrap();
        assert_eq!(refusals.len(), 1, "{refused:#}");
        assert!(
            refusals[0]["release_name"]
                .as_str()
                .unwrap()
                .ends_with(group),
            "{refused:#}"
        );
        let said = refusals[0]["reason"].as_str().unwrap();
        assert!(said.contains(reason), "{refused:#}");
        // A reason is for a person: no error kind before it, no Release name it repeats.
        let name = refusals[0]["release_name"].as_str().unwrap();
        assert!(
            !said.contains(name) && !said.contains("invalid_input"),
            "{refused:#}"
        );
        let jobs = bowerbird
            .call("job_list", json!({"want_id": want["id"]}))
            .await;
        let job = &jobs["items"][0];
        assert_eq!(
            (&job["state"], &job["refusals"][0]["release_name"]),
            (&json!("succeeded"), &refusals[0]["release_name"]),
            "a finished Job says what it gave up on: {jobs:#}"
        );
        let job = bowerbird
            .call("job_get", json!({"job_id": job["id"]}))
            .await;
        let chosen: Vec<&Value> = job["steps"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|step| step["detail"].as_object()?.get("decided_by"))
            .collect();
        assert_eq!(chosen.len(), 2, "one choice per try: {job:#}");
        let events = bowerbird.events_of(&want["id"]).await;
        let steps: Vec<&str> = events
            .iter()
            .map(String::as_str)
            .filter(|name| name.starts_with("release_"))
            .collect();
        let mut expected = vec![
            "release_chosen",
            "release_grabbed",
            "release_refused",
            "release_chosen",
            "release_grabbed",
            "release_placed",
        ];
        if group == "REJECT" {
            expected.remove(1);
        }
        assert_eq!(steps, expected, "{name}: {events:?}");
    }
}

#[tokio::test]
async fn a_placed_download_is_kept_to_seed_by_default() {
    let dir = tempfile::tempdir().unwrap();
    let bowerbird = Bowerbird::start(dir.path()).await;
    let add = json!({"kind": "film", "name": "Dune", "year": 2021,
                     "profile_id": "1080p"});
    let want = bowerbird.call("want_add", add).await;
    let placed = bowerbird.placed(&want["id"]).await;
    let files = bowerbird.media_files(&placed["want"]["title"]["id"]).await;
    assert!(bowerbird.dir.join("films").join(&files[0]).is_file());

    // A few more polls change nothing.
    bowerbird.rounds(2).await;
    let release = "Dune.2021.1080p.BluRay.x264-PLUME";
    assert_eq!(bowerbird.in_client().await, [release]);
    assert!(
        dir.path().join("downloads").join(release).is_dir(),
        "still seeding"
    );
}

#[tokio::test]
async fn a_placed_download_is_removed_when_set_to_remove() {
    let dir = tempfile::tempdir().unwrap();
    let bowerbird = Bowerbird::start_with(
        dir.path(),
        QUICK,
        Indexer::Searched,
        AfterPlacing::Remove,
        false,
        false,
    )
    .await;
    let add = json!({"kind": "film", "name": "Dune", "year": 2021,
                     "profile_id": "1080p"});
    let want = bowerbird.call("want_add", add).await;
    let placed = bowerbird.placed(&want["id"]).await;

    // The Step is recorded after the client answered the delete, so wait for the Step: the
    // client's list empties while the Stub still deletes the files.
    let jobs = bowerbird
        .call("job_list", json!({"want_id": want["id"]}))
        .await;
    let job_id = jobs["items"][0]["id"].clone();
    bowerbird
        .until("the Download removed", async || {
            let job = bowerbird.call("job_get", json!({"job_id": job_id})).await;
            let last = &job["steps"].as_array().unwrap().last().unwrap()["reason"];
            if last
                .as_str()
                .unwrap()
                .ends_with("downloads.after_placing is remove")
            {
                Ok(())
            } else {
                Err(format!("{job:#}"))
            }
        })
        .await;
    assert_eq!(bowerbird.in_client().await, Vec::<String>::new());
    let files = bowerbird.media_files(&placed["want"]["title"]["id"]).await;
    assert!(
        bowerbird.dir.join("films").join(&files[0]).is_file(),
        "the Library keeps its copy"
    );
    let release = dir
        .path()
        .join("downloads/Dune.2021.1080p.BluRay.x264-PLUME");
    assert!(!release.exists(), "its files went with it");
}

#[tokio::test]
async fn a_film_is_fulfilled_from_the_feed_with_no_search_finding_it() {
    let dir = tempfile::tempdir().unwrap();
    let takes = Duration::from_millis(10)..Duration::from_millis(50);
    let bowerbird = Bowerbird::start_with(
        dir.path(),
        takes,
        Indexer::QuietFeed,
        AfterPlacing::Keep,
        false,
        false,
    )
    .await;
    bowerbird.plain_1080p().await;
    let add = json!({"kind": "film", "name": "Dune", "year": 2021,
                     "profile_id": "1080p"});
    let want = bowerbird.call("want_add", add).await;

    let placed = bowerbird.placed(&want["id"]).await;
    let files = bowerbird.media_files(&placed["want"]["title"]["id"]).await;
    assert_eq!(files, ["Dune (2021)/Dune (2021) [Bluray-1080p].mkv"]);
    let jobs = bowerbird
        .call("job_list", json!({"want_id": want["id"]}))
        .await;
    let placed_by = jobs["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|job| job["state"] == "succeeded")
        .unwrap();
    assert!(
        placed_by["release_name"]
            .as_str()
            .unwrap()
            .starts_with("Dune.2021.1080p.BluRay.x264-FEED"),
        "{jobs:#}"
    );
    let job = bowerbird
        .call("job_get", json!({"job_id": placed_by["id"]}))
        .await;
    assert_eq!(job["steps"][0]["step"], "feed stubs", "{job:#}");
    let feeds = bowerbird.call("feed_list", json!({})).await;
    let feed = &feeds["feeds"][0];
    assert_eq!(
        (feed["indexer_id"].as_str(), feed["has_feed"].as_bool()),
        (Some("stubs"), Some(true)),
        "{feeds:#}"
    );
    assert!(feed["polled_at"].is_string(), "{feeds:#}");
}

/// The project's example (#325) end to end through the Torznab Stub's Feed: each episode
/// is placed as it comes, the season pack that comes with one episode missing is not
/// taken, and that episode's own Release is.
#[tokio::test]
async fn a_season_pack_is_not_taken_for_one_missing_episode() {
    const SEEN: &str = r#"bowerbird_feed_releases_seen_total{indexer="stubs"}"#;
    let dir = tempfile::tempdir().unwrap();
    let stubs = Stubs::start(stub_settings(dir.path(), QUICK))
        .await
        .unwrap();
    stubs.hold_feed(Duration::ZERO);
    let bowerbird = Bowerbird::start_against(
        dir.path(),
        stubs,
        Indexer::PacksFeed,
        AfterPlacing::Keep,
        false,
        false,
    )
    .await;
    bowerbird.plain_1080p().await;
    let add = json!({"kind": "show", "name": "Game of Thrones",
                     "scope": {"selection": {"seasons": [8]}, "future": false},
                     "profile_id": "1080p"});
    let want = bowerbird.call("want_add", add).await;
    let title_id = bowerbird
        .until("the search on add found nothing", async || {
            let jobs = bowerbird
                .call(
                    "job_list",
                    json!({"want_id": want["id"], "state": "failed"}),
                )
                .await;
            match jobs["items"].as_array().unwrap().first() {
                Some(job) => Ok(job["title"]["id"].clone()),
                None => Err(format!("{jobs:#}")),
            }
        })
        .await;

    let mut singles = 0;
    for (step, entry) in (1u32..).zip(PACK_SEQUENCE) {
        let seen = bowerbird.metric(SEEN).await;
        bowerbird.stubs.hold_feed(FEED_EVERY * step);
        bowerbird
            .until(&format!("the Feed's entry {step} judged"), async || {
                let now = bowerbird.metric(SEEN).await;
                if now > seen {
                    Ok(())
                } else {
                    Err(format!("{now} seen"))
                }
            })
            .await;
        let Some(number) = entry else {
            let jobs = bowerbird
                .call("job_list", json!({"want_id": want["id"]}))
                .await;
            let pack = jobs["items"].as_array().unwrap().iter().find(|job| {
                job["release_name"]
                    .as_str()
                    .is_some_and(|n| n.contains(".S08."))
            });
            assert_eq!(pack, None, "only S08E06 is missing: {jobs:#}");
            continue;
        };
        singles += 1;
        bowerbird
            .until(&format!("S08E{number:02} placed"), async || {
                let files = bowerbird.media_files(&title_id).await;
                if files.len() == singles {
                    Ok(())
                } else {
                    Err(format!("{files:?}"))
                }
            })
            .await;
    }
    bowerbird.placed(&want["id"]).await;
    let files = bowerbird.media_files(&title_id).await;
    assert_eq!(files.len(), 6, "{files:?}");
    let jobs = bowerbird
        .call(
            "job_list",
            json!({"want_id": want["id"], "state": "succeeded"}),
        )
        .await;
    let mut taken: Vec<&str> = jobs["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|job| job["release_name"].as_str().unwrap())
        .collect();
    taken.sort_unstable();
    let singles: Vec<String> = (1..=6)
        .map(|n| format!("Game.of.Thrones.S08E{n:02}.1080p.BluRay.x264-PLUME"))
        .collect();
    assert_eq!(taken, singles, "six singles and no pack");
}

/// What an agent does with MCP alone: find the right "Dune" among same-named films, see
/// where it would land, add it with a Profile, change the Profile, and remove it.
#[tokio::test]
async fn an_agent_picks_adds_and_removes_a_film_over_mcp() {
    let dir = tempfile::tempdir().unwrap();
    let bowerbird = Bowerbird::start(dir.path()).await;
    let tools = bowerbird.mcp_tools().await;
    let described = |name: &str| {
        let tool = tools.iter().find(|tool| tool["name"] == name).unwrap();
        tool["description"].as_str().unwrap().to_owned()
    };
    // Each step names the next, so an agent finds the loop from the tool list.
    assert!(described("title_search").contains("title_lookup"));
    assert!(described("title_search").contains("want_add"));
    assert!(described("title_remove").contains("plan"));

    let search = json!({"kind": "film", "name": "Dune"});
    let found = bowerbird.mcp("title_search", search.clone()).await;
    let dunes: Vec<&Value> = found["titles"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|found| found["title"]["name"] == "Dune")
        .collect();
    let years: Vec<&Value> = dunes.iter().map(|found| &found["title"]["year"]).collect();
    assert_eq!(years, [2021, 1984], "{found:#}");
    assert!(
        dunes
            .iter()
            .all(|found| found["title"]["overview"].is_string())
    );
    let older = dunes[1];
    assert_eq!(older["known"], Value::Null);
    let tmdb_id = older["title"]["ids"]["tmdb_id"].clone();

    let looked = bowerbird
        .mcp("title_lookup", json!({"kind": "film", "tmdb_id": tmdb_id}))
        .await;
    assert_eq!(looked["placement"]["root_id"], "films", "{looked:#}");
    let tags = looked["tags"].as_array().unwrap();
    assert!(tags.contains(&json!("film")) && tags.contains(&json!("1980s")));

    let add = json!({"kind": "film", "name": "Dune", "year": 1984,
                     "ids": {"tmdb_id": tmdb_id}, "profile_id": "1080p"});
    let want = bowerbird.mcp("want_add", add).await;
    let title_id = want["title"]["id"].clone();
    let again = bowerbird.mcp("title_search", search.clone()).await;
    let known = again["titles"]
        .as_array()
        .unwrap()
        .iter()
        .find(|found| found["title"]["ids"]["tmdb_id"] == tmdb_id)
        .map(|found| found["known"].clone())
        .unwrap();
    assert_eq!(known["title_id"], title_id, "{again:#}");

    let set = json!({"title_id": title_id, "profile_id": "4k-preferred"});
    let changed = bowerbird.mcp("title_set", set).await;
    assert_eq!(changed["profile_id"], "4k-preferred");

    let plan = bowerbird
        .mcp("title_remove", json!({"title_id": title_id, "plan": true}))
        .await;
    assert_eq!(plan["deletes_files"], false, "files stay by default");
    assert_eq!(plan["title"]["removed"], false, "a plan changes nothing");
    assert_eq!(plan["applied"], false);
    let removed = bowerbird
        .mcp("title_remove", json!({"title_id": title_id}))
        .await;
    assert_eq!(removed["title"]["removed"], true);
    let gone = bowerbird.mcp("title_search", search).await;
    assert!(
        gone["titles"]
            .as_array()
            .unwrap()
            .iter()
            .all(|found| found["known"].is_null()),
        "removed is absent: {gone:#}"
    );
}

/// What the UI's On disk page does (#243): a misnamed file the scan cannot place is picked
/// from a search and adopted with its metadata; an ignored folder is never listed again.
#[tokio::test]
async fn a_misnamed_file_is_identified_and_junk_ignored() {
    let dir = tempfile::tempdir().unwrap();
    let bowerbird = Bowerbird::start(dir.path()).await;
    let films = bowerbird.dir.join("films");
    std::fs::create_dir_all(films.join("Filme")).unwrap();
    std::fs::write(films.join("Filme/the.matrix.mkv"), vec![0; 2000]).unwrap();
    std::fs::create_dir_all(films.join("Junk")).unwrap();
    std::fs::write(films.join("Junk/notes.txt"), "hi").unwrap();
    // The bystanders' folders hold no video either.
    for root in ["films", "shows", "standup"] {
        for folder in ["Zz Bystander (1990)", "Dune (2021)", "Empty folder"] {
            let path = json!({"root_id": root, "path": folder});
            bowerbird.call("library_ignore", path).await;
        }
    }

    bowerbird.call("library_scan", json!({})).await;
    let unmatched = bowerbird.call("library_unmatched", json!({})).await;
    assert_eq!(
        unmatched["items"],
        json!([
            {"root_id": "films", "path": "Filme/the.matrix.mkv", "reason": "no_year"},
            {"root_id": "films", "path": "Junk", "reason": "no_video"},
        ]),
        "{unmatched:#}"
    );
    let found = bowerbird
        .call(
            "title_search",
            json!({"kind": "film", "name": "the matrix"}),
        )
        .await;
    let pick = &found["titles"][0]["title"];
    let adopted = bowerbird
        .call(
            "library_adopt",
            json!({"root_id": "films", "path": "Filme/the.matrix.mkv", "kind": "film",
                "name": pick["name"], "year": pick["year"], "ids": pick["ids"]}),
        )
        .await;
    let title_id = &adopted["title"]["id"];
    bowerbird
        .call("title_refresh", json!({"title_id": title_id}))
        .await;
    bowerbird
        .call(
            "library_ignore",
            json!({"root_id": "films", "path": "Junk"}),
        )
        .await;

    bowerbird.call("library_scan", json!({})).await;
    let unmatched = bowerbird.call("library_unmatched", json!({})).await;
    assert_eq!(unmatched["total"], 0, "{unmatched:#}");
    let title = bowerbird
        .call("title_get", json!({"title_id": title_id}))
        .await;
    assert_eq!(title["title"]["name"], "The Matrix", "{title:#}");
    assert!(title["title"]["ids"]["imdb_id"].is_string(), "{title:#}");
    assert_eq!(title["seasons"][0]["parts"][0]["state"], "available");
    assert_eq!(
        bowerbird.media_files(title_id).await,
        ["Filme/the.matrix.mkv"]
    );
}

/// Shadow mode on, one Want marked live: its film is placed, the other film only records
/// what it would take (#239).
#[tokio::test]
async fn in_shadow_mode_a_live_want_is_placed_and_the_rest_only_decide() {
    let dir = tempfile::tempdir().unwrap();
    let bowerbird = Bowerbird::start_with(
        dir.path(),
        QUICK,
        Indexer::Searched,
        AfterPlacing::Keep,
        false,
        true,
    )
    .await;
    let live = json!({"kind": "film", "name": "Dune", "year": 2021, "profile_id": "1080p"});
    let live = bowerbird.call("want_add", live).await;
    let marked = bowerbird
        .call("want_live", json!({"want_id": live["id"], "live": true}))
        .await;
    assert_eq!(marked["live"], true, "{marked:#}");
    let shadowed = json!({"kind": "film", "name": "The Godfather", "year": 1972,
                          "profile_id": "1080p"});
    let shadowed = bowerbird.call("want_add", shadowed).await;

    let placed = bowerbird.placed(&live["id"]).await;
    let files = bowerbird.media_files(&placed["want"]["title"]["id"]).await;
    assert_eq!(files, ["Dune (2021)/Dune (2021) [Bluray-1080p].mkv"]);
    let got = bowerbird
        .until("the shadowed Want decided", async || {
            let got = bowerbird
                .call("want_get", json!({"want_id": shadowed["id"]}))
                .await;
            if got["want"]["would_take"]
                .as_array()
                .is_some_and(|w| !w.is_empty())
            {
                Ok(got)
            } else {
                Err(format!("{got:#}"))
            }
        })
        .await;
    assert_eq!(got["shadow"], true);
    assert_eq!(got["want"]["live"], false);
    let would_take = &got["want"]["would_take"][0];
    assert!(
        would_take["release_name"]
            .as_str()
            .is_some_and(|name| name.contains("Godfather")),
        "{would_take:#}"
    );
    assert_ne!(would_take["level"], "", "{would_take:#}");
    let in_client = bowerbird.in_client().await;
    assert!(
        in_client.iter().all(|name| !name.contains("Godfather")),
        "{in_client:?}"
    );
    let title = bowerbird
        .call("title_get", json!({"title_id": shadowed["title"]["id"]}))
        .await;
    assert_eq!(title["want"]["would_take"], got["want"]["would_take"]);
}

/// #393: setup end to end. The first person, two media paths, then an import from the Radarr
/// and Sonarr Stubs fills the Library; a second run adds nothing, and the key is kept
/// nowhere.
#[tokio::test]
async fn setup_imports_what_radarr_and_sonarr_hold() {
    let dir = tempfile::tempdir().unwrap();
    let arr = dir.path().join("arr");
    bowerbird_stubs::write_arr_files(&arr).unwrap();
    let mut settings = stub_settings(dir.path(), QUICK);
    settings.arr_files = Some(arr.clone());
    let stubs = Stubs::start(settings).await.unwrap();
    let options = (Indexer::Searched, AfterPlacing::Keep, false, true);
    let bowerbird = Bowerbird::launch(
        dir.path(),
        stubs,
        options,
        None,
        Sources::Tmdb,
        Setup::Fresh,
    )
    .await;
    let first = bowerbird
        .http
        .post(format!("{}/auth/setup", bowerbird.url))
        .json(&json!({"email": "ada@example.com", "password": "correct horse"}))
        .send()
        .await
        .unwrap();
    assert!(first.status().is_success(), "{}", first.status());
    let state = bowerbird.call("onboarding_get", json!({})).await;
    assert_eq!(state["unfinished"], true, "{state:#}");
    for root in ["movies", "tv"] {
        let path = arr.join(root);
        bowerbird
            .call("root_add", json!({"root_id": root, "path": path}))
            .await;
    }

    let input = json!({
        "radarr_url": bowerbird.stubs.radarr_url(),
        "radarr_api_key": ARR_KEY,
        "sonarr_url": bowerbird.stubs.sonarr_url(),
        "sonarr_api_key": ARR_KEY,
        "profile_id": "1080p",
    });
    let found = bowerbird.call("import_check", input.clone()).await;
    // Fight Club's file is in Radarr's second root folder, under no Root.
    assert_eq!(
        found["radarr"],
        json!({"titles": 5, "files": 2, "wanted": 2, "outside": 1}),
        "{found:#}"
    );
    // Breaking Bad, Game of Thrones and Severance want episodes; Stranger Things is
    // unmonitored with one held.
    assert_eq!(
        found["sonarr"],
        json!({"titles": 4, "files": 5, "wanted": 3, "outside": 0}),
        "{found:#}"
    );
    assert_eq!(
        bowerbird.call("title_list", json!({})).await["total"],
        0,
        "a check changes nothing"
    );

    let finished = async || {
        bowerbird
            .until("the import to finish", async || {
                let state = bowerbird.call("import_get", json!({})).await;
                if state["running"] == false && !state["finished_at"].is_null() {
                    Ok(state)
                } else {
                    Err(format!("{state:#}"))
                }
            })
            .await
    };
    let started = bowerbird.call("import_run", input.clone()).await;
    assert_eq!(started["running"], true, "{started:#}");
    let done = finished().await;
    let counts = &done["counts"];
    assert_eq!(done["error"], Value::Null, "{done:#}");
    assert_eq!(counts["done"], 9, "{done:#}");
    // The Matrix, three of Breaking Bad, one each of Game of Thrones and Stranger Things.
    let in_library =
        counts["files_adopted"].as_u64().unwrap() + counts["files_known"].as_u64().unwrap();
    assert_eq!(in_library, 6, "{done:#}");
    assert_eq!(counts["files_outside"], 1, "{done:#}");
    assert!(
        done["outside"][0].as_str().unwrap().contains("Fight Club"),
        "{done:#}"
    );
    // Toy Story, Up, Breaking Bad, Game of Thrones, Severance.
    assert_eq!(counts["wants_added"], 5, "{done:#}");
    // The Matrix takes the Profile; Stranger Things is never upgraded.
    assert_eq!(counts["titles_set"], 2, "{done:#}");
    let held = bowerbird.call("title_list", json!({})).await;
    assert_eq!(held["total"], 4, "{held:#}");
    let shows = bowerbird
        .call("title_list", json!({"name": "Breaking Bad"}))
        .await;
    let breaking_bad = &shows["items"][0]["title"];
    assert_eq!(breaking_bad["ids"]["tvdb_id"], 81189, "{shows:#}");
    let tags = breaking_bad["tags"].as_array().unwrap();
    assert!(tags.contains(&json!("drama-night")), "{tags:?}");
    let wants = bowerbird.call("want_list", json!({})).await;
    let profiles: Vec<&Value> = wants["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|want| &want["profile_id"])
        .collect();
    assert_eq!(profiles, [&json!("1080p"); 5], "{wants:#}");

    bowerbird.call("import_run", input).await;
    let again = finished().await;
    let counts = &again["counts"];
    assert_eq!(
        (
            &counts["files_adopted"],
            &counts["files_known"],
            &counts["wants_added"],
            &counts["titles_added"]
        ),
        (&json!(0), &json!(6), &json!(0), &json!(0)),
        "{again:#}"
    );
    let runs = bowerbird
        .call("event_list", json!({"name": "import_finished"}))
        .await;
    assert_eq!(runs["items"].as_array().unwrap().len(), 1, "{runs:#}");
    bowerbird.assert_nowhere(&[ARR_KEY]).await;
}

/// #264: an agent adds a film by its name alone, and title_list's numbers agree once it
/// is in the Library.
#[tokio::test]
async fn a_film_added_by_name_alone_takes_the_default_profile() {
    let dir = tempfile::tempdir().unwrap();
    let bowerbird = Bowerbird::start(dir.path()).await;
    let profiles = bowerbird.call("profile_list", json!({})).await;
    assert_eq!(profiles["default_profile_id"], "any");
    let query = bowerbird
        .http
        .post(format!("{}/api/v1/operations/title_search", bowerbird.url))
        .bearer_auth(SEED_TOKEN)
        .json(&json!({"kind": "film", "query": "Up"}))
        .send()
        .await
        .unwrap();
    assert_eq!(query.status(), 422, "one word for it: name");

    let want = bowerbird
        .call("want_add", json!({"kind": "film", "name": "Up"}))
        .await;
    assert_eq!(want["profile_id"], "any", "{want:#}");
    let placed = bowerbird.placed(&want["id"]).await;
    // #311: the best on offer, not the smallest.
    assert_eq!(
        bowerbird.media_files(&placed["want"]["title"]["id"]).await,
        ["Up (2009)/Up (2009) [Remux-2160p].mkv"]
    );
    let listed = bowerbird.call("title_list", json!({"name": "Up"})).await;
    let summary = &listed["items"][0];
    assert_eq!(
        (
            &summary["parts_out"],
            &summary["parts_available"],
            &summary["want_count"]
        ),
        (&json!(1), &json!(1), &json!(0)),
        "{listed:#}"
    );
}

/// #255: a film taken in from disk in two pieces is left alone until the Library names an
/// `adopted_profile`; the next scan gives it that Profile, and a better Release from the
/// Feed replaces both pieces.
#[tokio::test]
async fn an_adopted_film_in_pieces_is_upgraded_whole_once_the_library_names_a_profile() {
    let dir = tempfile::tempdir().unwrap();
    let bowerbird = Bowerbird::start_with(
        dir.path(),
        QUICK,
        Indexer::QuietFeed,
        AfterPlacing::Keep,
        false,
        false,
    )
    .await;
    bowerbird.plain_1080p().await;
    let folder = bowerbird.dir.join("films").join("Dune (2021)");
    std::fs::create_dir_all(&folder).unwrap();
    let pieces = [
        "Dune (2021)/Dune (2021) [WEBDL-720p] cd1.mkv",
        "Dune (2021)/Dune (2021) [WEBDL-720p] cd2.mkv",
    ];
    for piece in pieces {
        std::fs::write(bowerbird.dir.join("films").join(piece), b"video").unwrap();
    }
    bowerbird.call("library_scan", json!({})).await;
    bowerbird.adopted_matched().await;
    let listed = bowerbird.call("title_list", json!({})).await;
    let title_id = listed["items"][0]["title"]["id"].clone();
    assert_eq!(bowerbird.media_files(&title_id).await, pieces, "one film");
    // A whole round of the Feed brings the 1080p Release; with no Profile nothing takes it.
    bowerbird.feed_round().await;
    let jobs = bowerbird
        .call("job_list", json!({"title_id": title_id}))
        .await;
    assert_eq!(jobs["items"], json!([]), "left alone");

    let library = bowerbird
        .call("config_get", json!({"kind": "library", "id": "library"}))
        .await;
    let mut item = library["item"].clone();
    item["adopted_profile"] = json!("1080p");
    bowerbird
        .config_apply(json!([{"kind": "library", "id": "library", "item": item}]))
        .await;
    bowerbird.call("library_scan", json!({})).await;
    let title = bowerbird
        .call("title_get", json!({"title_id": title_id}))
        .await;
    assert_eq!(title["title"]["profile_id"], "1080p", "{title:#}");

    let files = bowerbird.upgraded(&title_id, "1080p").await;
    assert!(bowerbird.dir.join("films").join(&files[0]).is_file());
    for piece in pieces {
        assert!(!bowerbird.dir.join("films").join(piece).exists(), "{piece}");
    }
}

/// Every file under every Root with its bytes; a probe's own temporary file is left out.
fn roots_on_disk(dir: &Path) -> std::collections::BTreeMap<PathBuf, Vec<u8>> {
    fn walk(path: &Path, found: &mut std::collections::BTreeMap<PathBuf, Vec<u8>>) {
        for entry in std::fs::read_dir(path).unwrap() {
            let entry = entry.unwrap();
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with(".bowerbird-probe-") {
                continue;
            }
            if entry.file_type().unwrap().is_dir() {
                found.insert(entry.path(), Vec::new());
                walk(&entry.path(), found);
            } else {
                found.insert(entry.path(), std::fs::read(entry.path()).unwrap());
            }
        }
    }
    let mut found = std::collections::BTreeMap::new();
    for root in ["films", "shows", "standup"] {
        walk(&dir.join(root), &mut found);
    }
    found
}

/// #279: shadow mode with no live Want decides an upgrade of what is on disk and changes
/// nothing under any Root.
#[tokio::test]
async fn in_shadow_mode_with_no_live_want_nothing_under_a_root_changes() {
    let dir = tempfile::tempdir().unwrap();
    let bowerbird = Bowerbird::start_with(
        dir.path(),
        QUICK,
        Indexer::QuietFeed,
        AfterPlacing::Remove,
        false,
        true,
    )
    .await;
    bowerbird.plain_1080p().await;
    let film = bowerbird_stubs::mkv::tiny(Duration::from_secs(9480), 1280, 720);
    std::fs::write(
        bowerbird
            .dir
            .join("films/Dune (2021)/Dune (2021) [WEBDL-720p].mkv"),
        film,
    )
    .unwrap();
    let before = roots_on_disk(&bowerbird.dir);
    bowerbird.call("library_scan", json!({})).await;
    bowerbird.adopted_matched().await;
    let library = bowerbird
        .call("config_get", json!({"kind": "library", "id": "library"}))
        .await;
    let mut item = library["item"].clone();
    item["adopted_profile"] = json!("1080p");
    bowerbird
        .config_apply(json!([{"kind": "library", "id": "library", "item": item}]))
        .await;
    bowerbird.call("library_scan", json!({})).await;
    let want = json!({"kind": "film", "name": "The Godfather", "year": 1972,
                      "profile_id": "1080p"});
    bowerbird.call("want_add", want).await;

    bowerbird
        .until("two shadowed Jobs", async || {
            let jobs = bowerbird.call("job_list", json!({})).await;
            let shadowed = jobs["items"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|job| job["state"] == "shadowed")
                .count();
            if shadowed == 2 {
                Ok(())
            } else {
                Err(format!("{jobs:#}"))
            }
        })
        .await;
    assert!(
        bowerbird.in_client().await.is_empty(),
        "grabbed in shadow mode"
    );
    assert_eq!(roots_on_disk(&bowerbird.dir), before);

    // #284: the run reads whole from one list, and the upgrade from its Title.
    let run = bowerbird
        .call("would_take_list", json!({"since": "2020-01-01T00:00:00Z"}))
        .await;
    assert_eq!(
        (&run["shadow"], &run["total"]),
        (&json!(true), &json!(2)),
        "{run:#}"
    );
    let chosen = run["items"].as_array().unwrap();
    let upgrade = chosen
        .iter()
        .find(|one| one["title"]["name"] == "Dune")
        .unwrap_or_else(|| panic!("no upgrade of Dune: {run:#}"));
    assert_eq!(upgrade["want_id"], Value::Null, "{upgrade:#}");
    let bytes: u64 = chosen
        .iter()
        .map(|one| one["bytes"].as_u64().unwrap())
        .sum();
    assert_eq!(run["bytes"], bytes, "{run:#}");
    let per_level: u64 = run["by_level"]
        .as_object()
        .unwrap()
        .values()
        .map(|total| total["jobs"].as_u64().unwrap())
        .sum();
    assert_eq!(per_level, 2, "{run:#}");
    let indexers = run["by_indexer"].as_object().unwrap();
    assert_eq!(indexers.len(), 1, "{run:#}");
    let dune = bowerbird
        .call("title_get", json!({"title_id": upgrade["title"]["id"]}))
        .await;
    assert_eq!(dune["want"], Value::Null, "{dune:#}");
    assert_eq!(
        dune["would_take"][0]["release_name"], upgrade["release_name"],
        "{dune:#}"
    );
    let later = bowerbird
        .call("would_take_list", json!({"since": "2999-01-01T00:00:00Z"}))
        .await;
    assert_eq!((&later["total"], &later["bytes"]), (&json!(0), &json!(0)));
}

/// The rehearsal cut down to a guard (docs/rehearsal.md): 100 films and 20 shows scan,
/// adopt and list a page. The full size scans in half a second and lists a page in a few
/// milliseconds; at a fifth of the size the bounds are 20 and 300 times that, so a busy
/// runner passes and only something gone badly slower (a query per file, a list read
/// whole) fails.
#[tokio::test]
async fn a_generated_library_scans_and_lists_within_its_bounds() {
    const SCAN_WITHIN: Duration = Duration::from_secs(10);
    const PAGE_WITHIN: Duration = Duration::from_secs(1);
    let dir = tempfile::tempdir().unwrap();
    let generated = GeneratedCatalogue {
        films: 100,
        shows: 20,
        ..GeneratedCatalogue::default()
    };
    let tree = bowerbird_stubs::write_library_tree(
        &generated,
        bowerbird_stubs::today(),
        &dir.path().join("films"),
        &dir.path().join("shows"),
    )
    .unwrap();
    let bowerbird = Bowerbird::start_generated(dir.path(), &generated).await;

    let started = Instant::now();
    let scanned = bowerbird.call("library_scan", json!({})).await;
    let took = started.elapsed();
    assert!(took < SCAN_WITHIN, "scan took {took:?}");
    // The startup scan may adopt first, leaving this one only known files.
    let adopted: u64 = ["films", "shows"]
        .iter()
        .map(|root| scanned["roots"][root]["adopted"].as_u64().unwrap())
        .sum();
    let known: u64 = ["films", "shows"]
        .iter()
        .map(|root| scanned["roots"][root]["known"].as_u64().unwrap())
        .sum();
    assert!(adopted + known >= tree.films + tree.shows, "{tree:?}");
    // #290: counts and a few of each, whatever the library's size.
    let answer = scanned.to_string().len();
    assert!(answer < 32 * 1024, "{answer} bytes");

    let started = Instant::now();
    let page = bowerbird.call("title_list", json!({"offset": 50})).await;
    let took = started.elapsed();
    assert!(took < PAGE_WITHIN, "a page took {took:?}");
    assert_eq!(page["total"], tree.films + tree.shows, "{tree:?}");
    let shown = page["items"].as_array().unwrap().len() as u64;
    assert_eq!(shown, (tree.films + tree.shows - 50).min(100));
}

/// #116: a show added by name over TMDB's own answers, recorded from the real service,
/// each episode out or not as its air date says on the day the test runs.
#[tokio::test]
async fn a_show_from_recorded_tmdb_answers_lists_what_is_out() {
    let dir = tempfile::tempdir().unwrap();
    let stubs = Stubs::start_with_tmdb_fixtures(stub_settings(dir.path(), QUICK))
        .await
        .unwrap();
    let bowerbird = Bowerbird::start_against(
        dir.path(),
        stubs,
        Indexer::Searched,
        AfterPlacing::Keep,
        false,
        true,
    )
    .await;
    // Taken before the worker sets states; an episode dated today may go either way if
    // the run crosses UTC midnight.
    let today = bowerbird_stubs::today().to_string();
    let add = json!({"kind": "show", "name": "The Simpsons", "profile_id": "1080p"});
    let want = bowerbird.call("want_add", add).await;
    let got = bowerbird
        .until("the worker to match The Simpsons", async || {
            let got = bowerbird
                .call("want_get", json!({"want_id": want["id"]}))
                .await;
            if got["want"]["matched"] == true {
                Ok(got)
            } else {
                Err(format!("{:#}", got["want"]))
            }
        })
        .await;
    assert_eq!(got["want"]["title"]["ids"]["tvdb_id"], 71663);
    let parts: Vec<&Value> = got["seasons"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|season| season["parts"].as_array().unwrap())
        .collect();
    let mut out = 0;
    let mut ahead = 0;
    for part in parts.iter().filter(|part| part["season"] != 0) {
        // Out the day after it airs. Recorded 2026-12-12, with episodes dated into 2027.
        let air = part["release_dates"]["air"].as_str();
        if air == Some(today.as_str()) {
            continue;
        }
        let aired = air.is_some_and(|air| air < today.as_str());
        let expected = if aired { "missing" } else { "unreleased" };
        assert_eq!(part["state"], expected, "{part:#}");
        if aired {
            out += 1;
        } else {
            ahead += 1;
        }
    }
    assert!(out > 790, "38 seasons: {out} out");
    assert!(out + ahead > 800, "{} episodes", out + ahead);
}

/// #373: a built-in script Indexer against its Stub site, followed and searched. A film
/// and a show are wanted, found, fetched through the script's link and placed; the site
/// was never asked more than the Indexer's Rate limit allows, and its key is nowhere.
async fn a_script_indexer_places_a_film_and_a_show(script: &'static str, site: &'static str) {
    let dir = tempfile::tempdir().unwrap();
    let started = Instant::now();
    let bowerbird = Bowerbird::start_with(
        dir.path(),
        QUICK,
        Indexer::Script { script, site },
        AfterPlacing::Keep,
        false,
        false,
    )
    .await;
    let film = json!({"kind": "film", "name": "Dune", "year": 2021, "profile_id": "1080p"});
    let show = json!({"kind": "show", "name": "Breaking Bad",
                      "scope": {"selection": {"parts": [{"season": 1, "number": 1}]}, "future": false},
                      "profile_id": "1080p"});
    let film = bowerbird.call("want_add", film).await;
    let show = bowerbird.call("want_add", show).await;
    for want in [film, show] {
        let placed = bowerbird.placed(&want["id"]).await;
        let files = bowerbird.media_files(&placed["want"]["title"]["id"]).await;
        assert_eq!(files.len(), 1, "{script}: {files:?}");
    }

    let asked = bowerbird.torznab_requests().await as f64;
    let (per_minute, burst) = SITE_RATE_LIMIT;
    let allowed = f64::from(burst) + f64::from(per_minute) * started.elapsed().as_secs_f64() / 60.0;
    assert!(
        asked <= allowed,
        "{script}: {asked} calls, {allowed:.1} allowed"
    );

    let feeds = bowerbird.call("feed_list", json!({})).await;
    assert_eq!(feeds["feeds"][0]["error"], Value::Null, "{feeds:#}");
    let recent = bowerbird
        .call("indexer_response", json!({"indexer_id": "stubs"}))
        .await;
    assert!(
        !recent["responses"].as_array().unwrap().is_empty(),
        "{recent:#}"
    );
    bowerbird.assert_no_site_secret().await;
}

#[tokio::test]
async fn the_json_rpc_script_places_a_film_and_a_show_by_its_link_request() {
    a_script_indexer_places_a_film_and_a_show("json-rpc-tracker", "sites/rpc").await;
}

/// #407: signed in on a form, its session cookie sent on every page and link and never
/// shown.
#[tokio::test]
async fn the_html_form_script_signs_in_and_places_a_film_and_a_show() {
    a_script_indexer_places_a_film_and_a_show("html-form", "sites/form/").await;
}

/// #407: a pasted cookie on every request and link.
#[tokio::test]
async fn the_json_cookie_script_places_a_film_and_a_show_with_a_pasted_cookie() {
    a_script_indexer_places_a_film_and_a_show("json-cookie", "sites/cookie/").await;
}

/// #407: the site ends the first session after one page; Bowerbird signs in again
/// within the call that found it ended, so nothing fails and the Indexer is never
/// failing.
#[tokio::test]
async fn an_ended_form_session_signs_in_again_by_itself() {
    let dir = tempfile::tempdir().unwrap();
    let bowerbird = start_faulty(dir.path(), "html-form", "fault/expired/sites/form/").await;
    bowerbird.plain_1080p().await;
    let film = json!({"kind": "film", "name": "Dune", "year": 2021, "profile_id": "1080p"});
    let film = bowerbird.call("want_add", film).await;
    bowerbird.placed(&film["id"]).await;
    bowerbird
        .until("a second sign-in", async || {
            match bowerbird.stubs.site_sign_ins() {
                2 => Ok(()),
                other => Err(format!("{other} sign-ins")),
            }
        })
        .await;
    bowerbird.rounds(2).await;
    assert_eq!(
        bowerbird.stubs.site_sign_ins(),
        2,
        "the second session lasts"
    );
    let failing = bowerbird
        .call("event_list", json!({"name": "indexer_failing"}))
        .await;
    assert_eq!(failing["items"], json!([]), "{failing:#}");
    bowerbird.assert_no_site_secret().await;
}

/// #407: a sign-in the site turns down marks the Indexer failing with the site's reason
/// and is not tried again: another try would only count against the account.
async fn a_turned_down_sign_in_is_failing_and_held(site: &'static str, reason: &str) {
    let dir = tempfile::tempdir().unwrap();
    let bowerbird = start_faulty(dir.path(), "html-form", site).await;
    bowerbird.failing_warning("signed out").await;
    let failing = bowerbird
        .call("event_list", json!({"name": "indexer_failing"}))
        .await;
    assert_eq!(failing["items"][0]["reason"], reason, "{failing:#}");
    bowerbird.rounds(3).await;
    assert_eq!(bowerbird.stubs.site_sign_ins(), 1, "held, not tried again");
    bowerbird.assert_no_site_secret().await;
}

#[tokio::test]
async fn a_wrong_password_marks_the_form_indexer_failing_once() {
    a_turned_down_sign_in_is_failing_and_held(
        "fault/signed-out/sites/form/",
        "signed out: sign-in refused: Wrong user name or password.",
    )
    .await;
}

#[tokio::test]
async fn a_second_factor_is_reported_never_attempted() {
    a_turned_down_sign_in_is_failing_and_held(
        "fault/second-factor/sites/form/",
        "signed out: the site asks for a second factor",
    )
    .await;
}

/// #407: nothing renews a pasted cookie but the person, so the reason says so.
#[tokio::test]
async fn a_pasted_cookie_the_site_no_longer_takes_marks_the_indexer_failing() {
    let dir = tempfile::tempdir().unwrap();
    let bowerbird = start_faulty(dir.path(), "json-cookie", "fault/signed-out/sites/cookie/").await;
    bowerbird.failing_warning("signed out").await;
    let failing = bowerbird
        .call("event_list", json!({"name": "indexer_failing"}))
        .await;
    assert_eq!(
        failing["items"][0]["reason"],
        "signed out: the cookie is no longer accepted: the site sent its sign-in page",
        "{failing:#}"
    );
    bowerbird.assert_no_site_secret().await;
}

#[tokio::test]
async fn the_rss_passkey_script_places_a_film_and_a_show_by_marked_links() {
    a_script_indexer_places_a_film_and_a_show("rss-passkey", "sites/rss/").await;
}

#[tokio::test]
async fn the_public_json_script_places_a_film_and_a_show_by_magnets() {
    a_script_indexer_places_a_film_and_a_show("public-json", "sites/public/").await;
}

/// #385: under `links/torrent/` the site's links answer only with a torrent file, whose
/// announce URL holds the passkey, so placing proves the file reached the torrent client.
#[tokio::test]
async fn the_rss_passkey_script_places_a_film_and_a_show_from_torrent_files() {
    a_script_indexer_places_a_film_and_a_show("rss-passkey", "links/torrent/sites/rss/").await;
}

/// Failed Feed polls, counted since this Bowerbird process started.
async fn poll_failures(bowerbird: &Bowerbird) -> f64 {
    bowerbird
        .metric(r#"bowerbird_feed_poll_failures_total{indexer="stubs"}"#)
        .await
}

/// #385: a burst spent before a restart stays spent after it: Bowerbird polls again and
/// again, and the site hears nothing more until the Rate limit's next turn.
#[tokio::test]
async fn a_restart_mid_burst_sends_no_extra_request() {
    let dir = tempfile::tempdir().unwrap();
    let indexer = Indexer::Limited {
        script: "rss-passkey",
        site: "sites/rss/",
        rate_limit: "{per_minute: 1, burst: 3, per_day: 100}",
    };
    let mut bowerbird =
        Bowerbird::start_with(dir.path(), QUICK, indexer, AfterPlacing::Keep, false, false).await;
    bowerbird
        .until("the burst spent", async || {
            let failures = poll_failures(&bowerbird).await;
            let asked = bowerbird.torznab_requests().await;
            if failures > 0.0 && asked == 3 {
                Ok(())
            } else {
                Err(format!("{asked} requests, {failures} failed polls"))
            }
        })
        .await;
    let listed = bowerbird.call("indexer_list", json!({})).await;
    assert_eq!(listed["indexers"][0]["quota"]["used"], 3, "{listed:#}");

    bowerbird.restart().await;
    bowerbird
        .until("polls held by the stored Rate limit", async || {
            let failures = poll_failures(&bowerbird).await;
            if failures >= 3.0 {
                Ok(())
            } else {
                Err(format!("{failures} failed polls"))
            }
        })
        .await;
    assert_eq!(bowerbird.torznab_requests().await, 3, "no fresh burst");
    let feeds = bowerbird.call("feed_list", json!({})).await;
    let error = feeds["feeds"][0]["error"].as_str().unwrap_or_default();
    assert!(error.contains("the next free turn is"), "{feeds:#}");
    let listed = bowerbird.call("indexer_list", json!({})).await;
    let used = listed["indexers"][0]["quota"]["used"].as_u64().unwrap();
    assert!(used >= 3, "the day's count kept: {listed:#}");
    bowerbird.assert_nowhere(&[SITE_PASSKEY]).await;
}

/// #385: once the daily quota is spent no call goes, the Feed says so and when it resets,
/// and `indexer_list` shows none left; a restart changes nothing.
#[tokio::test]
async fn a_spent_daily_quota_stops_every_call_until_the_next_day() {
    let dir = tempfile::tempdir().unwrap();
    let indexer = Indexer::Limited {
        script: "rss-passkey",
        site: "sites/rss/",
        rate_limit: "{per_minute: 6000, burst: 1, per_day: 2}",
    };
    let mut bowerbird =
        Bowerbird::start_with(dir.path(), QUICK, indexer, AfterPlacing::Keep, false, false).await;
    let error = bowerbird
        .until("the quota spent", async || {
            let feed = polled_feed(&bowerbird).await;
            match feed["error"].as_str() {
                Some(error) if error.contains("daily quota") => Ok(error.to_owned()),
                _ => Err(format!("{feed:#}")),
            }
        })
        .await;
    assert!(
        error.starts_with("Indexer stubs: daily quota of 2 spent, resets in "),
        "{error}"
    );
    let want = json!({"kind": "film", "name": "Dune", "year": 2021, "profile_id": "1080p"});
    bowerbird.call("want_add", want).await;
    bowerbird.rounds(2).await;
    assert_eq!(bowerbird.torznab_requests().await, 2);
    let listed = bowerbird.call("indexer_list", json!({})).await;
    let quota = &listed["indexers"][0]["quota"];
    assert_eq!(
        (&quota["left"], &quota["per_day"]),
        (&json!(0), &json!(2)),
        "{listed:#}"
    );
    assert!(
        quota["resets_at"].as_str().unwrap().ends_with("T00:00:00Z"),
        "{listed:#}"
    );

    bowerbird.restart().await;
    bowerbird
        .until("a poll refused after the restart", async || {
            let failures = poll_failures(&bowerbird).await;
            if failures >= 1.0 {
                Ok(())
            } else {
                Err(format!("{failures} failed polls"))
            }
        })
        .await;
    assert_eq!(bowerbird.torznab_requests().await, 2, "still spent");
}

async fn start_faulty(dir: &Path, script: &'static str, site: &'static str) -> Bowerbird {
    let indexer = Indexer::Script { script, site };
    Bowerbird::start_with(dir, QUICK, indexer, AfterPlacing::Keep, false, false).await
}

/// The Indexer's Feed once a poll has been through it.
async fn polled_feed(bowerbird: &Bowerbird) -> Value {
    bowerbird
        .until("a poll", async || {
            let feeds = bowerbird.call("feed_list", json!({})).await;
            let feed = &feeds["feeds"][0];
            if feed["polled_at"].is_string() {
                Ok(feed.clone())
            } else {
                Err(format!("{feeds:#}"))
            }
        })
        .await
}

/// A signed-out Feed marks its Indexer failing, as a turned-down link does.
#[tokio::test]
async fn a_signed_out_script_feed_marks_its_indexer_failing() {
    let dir = tempfile::tempdir().unwrap();
    let bowerbird = start_faulty(dir.path(), "rss-passkey", "fault/signed-out/sites/rss/").await;
    let failing = bowerbird
        .until("indexer_failing", async || {
            let listed = bowerbird
                .call("event_list", json!({"name": "indexer_failing"}))
                .await;
            match listed["items"].as_array().unwrap().first() {
                Some(event) => Ok(event.clone()),
                None => Err(format!("{listed:#}")),
            }
        })
        .await;
    assert_eq!(failing["indexer_id"], "stubs", "{failing:#}");
    assert!(
        failing["reason"]
            .as_str()
            .unwrap()
            .starts_with("signed out"),
        "{failing:#}"
    );
    let feed = polled_feed(&bowerbird).await;
    assert!(feed["link_error"].is_string(), "{feed:#}");
    bowerbird.assert_nowhere(&[SITE_PASSKEY]).await;
}

/// A changed shape fails the poll whole: nothing from it is seen, so nothing is lost once
/// the script is repaired. The Indexer is failing meanwhile (#383).
#[tokio::test]
async fn a_reshaped_script_feed_fails_closed() {
    let dir = tempfile::tempdir().unwrap();
    let bowerbird = start_faulty(dir.path(), "json-rpc-tracker", "fault/reshaped/sites/rpc").await;
    let feed = polled_feed(&bowerbird).await;
    bowerbird.rounds(2).await;
    let error = feed["error"].as_str().unwrap_or_default();
    assert!(error.starts_with("the site changed"), "{feed:#}");
    assert_eq!(feed["seen"], 0, "{feed:#}");
    let seen = bowerbird
        .metric(r#"bowerbird_feed_releases_seen_total{indexer="stubs"}"#)
        .await;
    assert_eq!(seen, 0.0);
    let failing = bowerbird
        .call("event_list", json!({"name": "indexer_failing"}))
        .await;
    let reason = failing["items"][0]["reason"].as_str().unwrap_or_default();
    assert!(reason.starts_with("the site changed"), "{failing:#}");
    assert_eq!(
        feed["link_error"],
        Value::Null,
        "links still work: {feed:#}"
    );
}

/// #383, #382: one rule for when an Indexer is failing, the same for Torznab and script
/// Indexers. One Warning per Indexer however many polls fail, and the first good poll
/// closes it.
async fn a_failing_feed_warns_once_until_a_good_poll(
    indexer: Indexer,
    good: &'static str,
    words: &str,
) {
    let dir = tempfile::tempdir().unwrap();
    let bowerbird =
        Bowerbird::start_with(dir.path(), QUICK, indexer, AfterPlacing::Keep, false, false).await;
    let warning = bowerbird.failing_warning(words).await;
    assert_eq!(warning["indexer_id"], "stubs", "{warning:#}");
    assert_eq!(warning["answers"], json!([]), "{warning:#}");
    bowerbird.rounds(3).await;
    let open = bowerbird.indexer_warnings().await;
    assert_eq!(
        open,
        std::slice::from_ref(&warning),
        "one, not one per poll"
    );
    let events = bowerbird
        .call("event_list", json!({"name": "indexer_failing"}))
        .await;
    assert_eq!(events["items"].as_array().unwrap().len(), 1, "{events:#}");
    let failing = r#"bowerbird_indexer_failing{indexer="stubs"}"#;
    assert_eq!(bowerbird.metric(failing).await, 1.0, "failing gauge");

    bowerbird.repoint(good, true).await;
    bowerbird.no_failing_warning().await;
    let closed = bowerbird
        .call("event_list", json!({"name": "warning_closed"}))
        .await;
    assert_eq!(
        closed["items"][0]["warning"]["id"], warning["id"],
        "{closed:#}"
    );
    bowerbird
        .until("the failing gauge cleared", async || {
            match bowerbird.metric(failing).await {
                0.0 => Ok(()),
                other => Err(other.to_string()),
            }
        })
        .await;
    let feed = polled_feed(&bowerbird).await;
    assert_eq!(feed["failing"], Value::Null, "{feed:#}");
    bowerbird
        .assert_nowhere(&[SITE_API_KEY, SITE_PASSKEY])
        .await;
}

#[tokio::test]
async fn a_torznab_feed_answering_401_marks_its_indexer_failing() {
    let indexer = Indexer::FollowedAt {
        path: "refused/401/",
    };
    a_failing_feed_warns_once_until_a_good_poll(indexer, "", "signed out").await;
}

#[tokio::test]
async fn a_torznab_feed_answering_403_marks_its_indexer_failing() {
    let indexer = Indexer::FollowedAt {
        path: "refused/403/",
    };
    a_failing_feed_warns_once_until_a_good_poll(indexer, "", "signed out").await;
}

#[tokio::test]
async fn a_signed_out_script_feed_is_failing_until_a_good_poll() {
    let indexer = Indexer::Script {
        script: "rss-passkey",
        site: "fault/signed-out/sites/rss/",
    };
    a_failing_feed_warns_once_until_a_good_poll(indexer, "sites/rss/", "signed out").await;
}

#[tokio::test]
async fn a_changed_script_feed_is_failing_until_a_good_poll() {
    let indexer = Indexer::Script {
        script: "json-rpc-tracker",
        site: "fault/reshaped/sites/rpc",
    };
    a_failing_feed_warns_once_until_a_good_poll(indexer, "sites/rpc", "site changed").await;
}

/// A refused search marks its Indexer failing as a refused Feed poll does; the next good
/// search clears it.
async fn a_failing_search_warns_until_a_good_search(
    indexer: Indexer,
    faulty: &str,
    good: &str,
    words: &str,
) {
    let dir = tempfile::tempdir().unwrap();
    let bowerbird =
        Bowerbird::start_with(dir.path(), QUICK, indexer, AfterPlacing::Keep, false, false).await;
    bowerbird.repoint(faulty, false).await;
    let add = json!({"kind": "film", "name": "Dune", "year": 2021, "profile_id": "1080p"});
    let want = bowerbird.call("want_add", add).await;
    let warning = bowerbird.failing_warning(words).await;
    assert_eq!(warning["indexer_id"], "stubs", "{warning:#}");

    bowerbird.repoint(good, false).await;
    bowerbird
        .call("want_search", json!({"want_id": want["id"]}))
        .await;
    bowerbird.no_failing_warning().await;
    bowerbird
        .assert_nowhere(&[SITE_API_KEY, SITE_PASSKEY])
        .await;
}

#[tokio::test]
async fn a_torznab_search_answering_403_marks_its_indexer_failing() {
    a_failing_search_warns_until_a_good_search(Indexer::Searched, "refused/403/", "", "signed out")
        .await;
}

#[tokio::test]
async fn a_mostly_dropped_script_search_marks_its_indexer_failing() {
    let indexer = Indexer::Script {
        script: "public-json",
        site: "sites/public/",
    };
    let (faulty, good) = ("fault/unlinked/sites/public/", "sites/public/");
    a_failing_search_warns_until_a_good_search(indexer, faulty, good, "most Listings dropped")
        .await;
}

/// A site merely down is not failing: the Feed's `error` and its gauge say so, and no
/// Warning is raised.
#[tokio::test]
async fn a_torznab_feed_that_is_down_is_not_failing() {
    let dir = tempfile::tempdir().unwrap();
    let indexer = Indexer::FollowedAt {
        path: "refused/503/",
    };
    let bowerbird =
        Bowerbird::start_with(dir.path(), QUICK, indexer, AfterPlacing::Keep, false, false).await;
    let feed = polled_feed(&bowerbird).await;
    bowerbird.rounds(3).await;
    assert!(feed["error"].is_string(), "{feed:#}");
    assert_eq!(feed["failing"], Value::Null, "{feed:#}");
    let open = bowerbird.indexer_warnings().await;
    assert!(open.is_empty(), "down, not failing: {open:#?}");
    let poll_failing = r#"bowerbird_feed_poll_failing{indexer="stubs"}"#;
    assert_eq!(
        bowerbird.metric(poll_failing).await,
        1.0,
        "poll failing gauge"
    );
    let failing = r#"bowerbird_indexer_failing{indexer="stubs"}"#;
    assert_eq!(bowerbird.metric(failing).await, 0.0, "failing gauge");
}

/// An empty page is a quiet Feed, not an error.
#[tokio::test]
async fn an_empty_script_feed_is_not_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let bowerbird = start_faulty(dir.path(), "public-json", "fault/empty/sites/public/").await;
    let feed = polled_feed(&bowerbird).await;
    assert_eq!(feed["error"], Value::Null, "{feed:#}");
    assert_eq!(feed["seen"], 0, "{feed:#}");
}

/// #373: the same film from a Torznab Indexer and a script one are two Releases, each
/// with its own id, and each judged under its own Indexer.
#[tokio::test]
async fn a_release_found_by_two_indexers_keeps_an_id_for_each() {
    let dir = tempfile::tempdir().unwrap();
    let bowerbird = Bowerbird::start(dir.path()).await;
    let stubs = bowerbird
        .call("config_get", json!({"kind": "indexer", "id": "stubs"}))
        .await;
    let public = format!("{}sites/public/", stubs["item"]["url"].as_str().unwrap());
    bowerbird
        .config_apply(json!([{"kind": "indexer", "id": "public",
            "item": {"protocol": "script", "script": "public-json", "url": public, "feed": false}}]))
        .await;
    let query =
        json!({"kind": "film", "name": "Dune", "year": 2021, "ids": {"imdb_id": "tt1160419"}});
    let mut found = Vec::new();
    for indexer in ["stubs", "public"] {
        let tested = bowerbird
            .call(
                "indexer_test",
                json!({"indexer_id": indexer, "query": query}),
            )
            .await;
        let release = tested["releases"]
            .as_array()
            .unwrap()
            .iter()
            .find(|release| release["name"] == "Dune.2021.1080p.BluRay.x264-PLUME")
            .cloned()
            .unwrap_or_else(|| panic!("{indexer}: {tested:#}"));
        found.push(release);
    }
    assert_ne!(found[0]["id"], found[1]["id"], "{found:#?}");

    let add = json!({"kind": "film", "name": "Dune", "year": 2021, "profile_id": "1080p"});
    let want = bowerbird.call("want_add", add).await;
    bowerbird.placed(&want["id"]).await;
    let jobs = bowerbird
        .call("job_list", json!({"want_id": want["id"]}))
        .await;
    let job = bowerbird
        .call("job_get", json!({"job_id": jobs["items"][0]["id"]}))
        .await;
    let judged_by: std::collections::BTreeSet<&str> = job["steps"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|step| step["release_name"] == "Dune.2021.1080p.BluRay.x264-PLUME")
        .filter_map(|step| step["detail"]["indexer_id"].as_str())
        .collect();
    assert_eq!(judged_by, ["public", "stubs"].into(), "{job:#}");
}
