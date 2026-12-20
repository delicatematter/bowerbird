//! A show brought in from a Sonarr whose quality profile has upgrades off (#1780): never
//! upgraded here, while its missing episodes are still fetched under the mapped Profile.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

mod common;

use std::sync::{Arc, Mutex};

use bowerbird_core::fake::{FakeFeed, FakeMetadataSource};
use bowerbird_core::id::{MediaPathId, PartId, ProfileId, TitleId};
use bowerbird_core::plugin::{
    FeedPage, FetchedLink, IndexerProtocol, PageToken, PartMetadata, ReleaseDates, SearchQuery,
    ShowStatus, TitleMetadata,
};
use bowerbird_core::{
    CallContext, Caller, ExternalIds, Kind, LibraryPath, OperationError, PartNumber, Registry,
    Release, Title,
};
use bowerbird_engine::{Engine, Plugins};
use bowerbird_import::{
    EpisodeMonitoring, FoundFile, Mapped, SeasonMonitoring, ShowMonitoring, SourceItem, Upgrades,
    import_item,
};
use bowerbird_wants::want;
use common::{World, now};
use futures::FutureExt as _;
use futures::future::BoxFuture;
use serde_json::{Value, json};

const TVDB: u64 = 900_037;
const HOUR: i64 = 3600;
const PACK: &str = "Ember.Cove.S01.2160p.WEB-DL-X";
const SINGLE: &str = "Ember.Cove.S01E01.2160p.WEB-DL-X";

/// Ember Cove, still running: season 1 of three episodes.
fn metadata() -> Arc<FakeMetadataSource> {
    let episode = |number| PartMetadata {
        season: Some(1),
        number: Some(number),
        release_dates: ReleaseDates {
            air: Some("2024-03-01".into()),
            ..ReleaseDates::default()
        },
        ..PartMetadata::default()
    };
    Arc::new(FakeMetadataSource {
        titles: vec![TitleMetadata {
            kind: Kind::Show,
            status: Some(ShowStatus::Continuing),
            name: "Ember Cove".into(),
            year: Some(2024),
            ids: ExternalIds {
                tvdb_id: Some(TVDB),
                ..ExternalIds::default()
            },
            parts: (1..=3).map(episode).collect(),
            poster: None,
            aliases: Vec::new(),
            original_name: None,
            overview: None,
            facts: Default::default(),
            orders: Vec::new(),
            language_names: Vec::new(),
        }],
    })
}

/// As Sonarr lists it: every episode and new seasons monitored, those of `held` with a file.
fn sonarr_item(held: &[u32]) -> SourceItem {
    let episodes = (1..=3).map(|number| EpisodeMonitoring {
        number,
        monitored: true,
        has_file: held.contains(&number),
    });
    SourceItem {
        kind: Kind::Show,
        name: "Ember Cove".into(),
        year: Some(2024),
        ids: ExternalIds {
            tvdb_id: Some(TVDB),
            ..ExternalIds::default()
        },
        monitored: true,
        show: Some(ShowMonitoring {
            seasons: vec![SeasonMonitoring {
                number: 1,
                monitored: true,
                episodes: episodes.collect(),
            }],
            follow: true,
            ended: false,
        }),
        files: Vec::new(),
        tags: Vec::new(),
        root_folder: None,
        media_path_id: None,
        quality_profile: None,
    }
}

/// The tracker, but its next search first runs `during`, as an Import committing while the
/// worker searches.
struct ImportsMidSearch {
    feed: Arc<FakeFeed>,
    during: Mutex<Option<BoxFuture<'static, ()>>>,
}

impl IndexerProtocol for ImportsMidSearch {
    fn search<'a>(
        &'a self,
        query: &'a SearchQuery,
    ) -> BoxFuture<'a, Result<Vec<Release>, OperationError>> {
        let during = self.during.lock().unwrap().take();
        async move {
            if let Some(during) = during {
                during.await;
            }
            self.feed.search(query).await
        }
        .boxed()
    }

    fn has_feed(&self) -> bool {
        self.feed.has_feed()
    }

    fn priority(&self) -> Option<u32> {
        self.feed.priority()
    }

    fn used_for(&self, title: &Title) -> bool {
        self.feed.used_for(title)
    }

    fn points(&self, kind: Kind) -> i64 {
        self.feed.points(kind)
    }

    fn feed_page<'a>(
        &'a self,
        next: Option<&'a PageToken>,
    ) -> BoxFuture<'a, Result<FeedPage, OperationError>> {
        self.feed.feed_page(next)
    }

    fn fetch_link<'a>(
        &'a self,
        release: &'a Release,
    ) -> BoxFuture<'a, Result<FetchedLink, OperationError>> {
        self.feed.fetch_link(release)
    }
}

struct Harness {
    world: World,
    engine: Engine,
    registry: Registry,
    tracker: Arc<ImportsMidSearch>,
    held: Vec<u32>,
    /// False: Sonarr does not monitor the show, so it comes in Locked with no Profile
    /// and no Want.
    monitored: bool,
}

impl Harness {
    /// Episodes `held` on disk at 1080p, under a Profile that wants 2160p; every search finds
    /// `found`.
    fn new(held: &[u32], found: &[&str]) -> Self {
        let world = World::new();
        let found = found.iter().map(|name| Release {
            bytes: None,
            ..common::release_from("tracker", name)
        });
        let tracker = Arc::new(ImportsMidSearch {
            feed: FakeFeed::finding(found.collect()),
            during: Mutex::new(None),
        });
        let searched = Arc::clone(&tracker);
        let profiles = common::profiles(json!({
            "uhd": {
                "levels": [{ "resolution": "2160p" }, { "resolution": "1080p" }],
                "choose_after": "0s",
            },
        }));
        let plugins = Plugins {
            metadata_source: metadata(),
            indexers: common::indexers(vec![("tracker", tracker)]),
            profiles: profiles.clone(),
            ..world.plugins()
        };
        let engine = world.engine(world.settings(), plugins);
        let registry = world.registry_with(&profiles, &engine);
        Self {
            world,
            engine,
            registry,
            tracker: searched,
            held: held.to_vec(),
            monitored: true,
        }
    }

    /// An Import run with the source's upgrades switch at `upgrades`.
    async fn import(&self, upgrades: Upgrades) {
        self.importing(upgrades).await;
    }

    /// [`Harness::import`], run when awaited.
    fn importing(&self, upgrades: Upgrades) -> BoxFuture<'static, ()> {
        let mut found = Vec::new();
        for &number in &self.held {
            let path = format!("Ember Cove/Season 1/Ember.Cove.S01E0{number}.1080p.WEB-DL-GRP.mkv");
            let on_disk = self.world.path("films").join(&path);
            std::fs::create_dir_all(on_disk.parent().unwrap()).unwrap();
            std::fs::write(&on_disk, b"video").unwrap();
            found.push(FoundFile {
                media_path_id: MediaPathId::new("films"),
                path: LibraryPath::new(path),
                bytes: 5,
                episodes: vec![PartNumber { season: 1, number }],
            });
        }
        let mut item = sonarr_item(&self.held);
        item.monitored = self.monitored;
        let store = self.world.store.clone();
        async move {
            store
                .call(move |connection| {
                    let transaction = connection.transaction()?;
                    let profile_id = ProfileId::new("uhd");
                    let brought = import_item(
                        &transaction,
                        &item,
                        &found,
                        &[],
                        Mapped {
                            profile_id: &profile_id,
                            upgrades,
                        },
                        Some("local"),
                    )?;
                    transaction.commit()?;
                    Ok(brought)
                })
                .await
                .unwrap();
        }
        .boxed()
    }

    /// The engine at the backlog search's spacing for `hours` from `start`.
    async fn run(&self, start: i64, hours: i64) {
        for at in (0..hours * HOUR).step_by(15 * 60) {
            self.engine.pace_at(start + at).await;
            self.engine.tick_at(start + at).await.unwrap();
        }
    }

    fn taken(&self) -> Vec<String> {
        let added = self.world.client.added().into_iter();
        added.map(|release| release.name).collect()
    }

    /// The episode numbers the Job that took `release` holds.
    async fn held_by(&self, release: &str) -> Vec<u32> {
        let release = release.to_owned();
        let mut held: Vec<u32> = self
            .world
            .store
            .call(move |c| {
                let mut statement = c.prepare(
                    "SELECT job_part.part_id FROM job_part JOIN job ON job.id = job_part.job_id
                     WHERE json_extract(job.body, '$.release.name') = ?1",
                )?;
                let rows = statement.query_map([release], |r| r.get::<_, PartId>(0))?;
                let mut numbers = Vec::new();
                for id in rows {
                    numbers.extend(want::part(c, &id?)?.number);
                }
                Ok(numbers)
            })
            .await
            .unwrap();
        held.sort_unstable();
        held
    }

    /// Each Job of the show by its state and its last step's reason.
    async fn jobs(&self) -> Vec<(String, Option<String>)> {
        self.world
            .store
            .call(|c| {
                let mut statement = c.prepare(
                    "SELECT json_extract(job.body, '$.state'),
                         (SELECT json_extract(step.body, '$.reason') FROM step_result step
                          WHERE step.job_id = job.id ORDER BY step.rowid DESC LIMIT 1)
                     FROM job ORDER BY job.rowid",
                )?;
                let rows = statement.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
                Ok(rows.collect::<Result<Vec<_>, _>>()?)
            })
            .await
            .unwrap()
    }

    async fn title_id(&self) -> TitleId {
        self.world
            .store
            .call(|c| {
                let ids = ExternalIds {
                    tvdb_id: Some(TVDB),
                    ..ExternalIds::default()
                };
                Ok(want::find(c, Kind::Show, "-", None, &ids)?.unwrap().id)
            })
            .await
            .unwrap()
    }

    async fn call(&self, name: &str, input: Value) -> Value {
        let caller = Caller::User(bowerbird_core::id::UserId::generate());
        let context = CallContext { caller };
        self.registry.call(context, name, input).await.unwrap()
    }

    /// What each `want_changed` in Activity says, oldest first.
    async fn changes(&self) -> Vec<String> {
        self.world
            .store
            .call(|c| {
                let mut statement = c.prepare(
                    "SELECT json_extract(payload, '$.change') FROM event
                     WHERE name = 'want_changed' ORDER BY seq",
                )?;
                let rows = statement.query_map([], |r| r.get(0))?;
                Ok(rows.collect::<Result<Vec<_>, _>>()?)
            })
            .await
            .unwrap()
    }

    /// Matched first: a Want not matched is never searched (#2904).
    async fn want_search(&self) {
        self.engine.pace_at(now()).await;
        let title_id = self.title_id().await;
        self.call("want_search", json!({ "title_id": title_id }))
            .await;
    }

    /// `want_list`'s `progress.wants_better`, each file's `wants_better` in `title_get`, and
    /// how many Titles `title_list`'s `wants_better` lists.
    async fn wanting_better(&self) -> (Value, Vec<Value>, Value) {
        let listed = self.call("want_list", json!({})).await;
        let progress = listed["items"][0]["progress"]["wants_better"].clone();
        let title_id = self.title_id().await;
        let input = json!({ "title_id": title_id, "held_or_wanted": true });
        let got = self.call("title_get", input).await;
        let files = got["media_files"].as_array().unwrap();
        let flags = files.iter().map(|file| file["wants_better"].clone());
        let titles = self
            .call("title_list", json!({ "wants_better": true }))
            .await;
        (progress, flags.collect(), titles["total"].clone())
    }
}

/// #1847: held files under a Profile that wants better count as wanting better only while
/// the Title may be upgraded.
/// Mutation: `judged_of` reads only picks: `want_list` counts 3; `judge_held` reads only a
/// pick: `title_get` says `true`.
#[tokio::test(start_paused = true)]
async fn a_locked_shows_held_files_do_not_want_better() {
    let h = Harness::new(&[1, 2, 3], &[]);
    h.import(Upgrades::On).await;
    let upgraded = (json!(3), vec![json!(true); 3], json!(1));
    assert_eq!(h.wanting_better().await, upgraded, "upgrades on");

    h.import(Upgrades::Off).await;
    let kept = (json!(0), vec![json!(false); 3], json!(0));
    assert_eq!(h.wanting_better().await, kept, "Locked");
}

/// #1847: an upgrade Job started before the Import sets Locked, still waiting for its
/// search, ends without one.
/// Mutation: `stop_reason` without its Locked arm: the Tracker is searched.
#[tokio::test(start_paused = true)]
async fn an_upgrade_waiting_to_search_when_the_import_sets_locked_never_searches() {
    let h = Harness::new(&[1, 2, 3], &[SINGLE]);
    h.import(Upgrades::On).await;
    h.want_search().await;
    assert_eq!(h.jobs().await.len(), 1, "an upgrade Job waits to search");

    h.import(Upgrades::Off).await;
    h.run(now(), 1).await;
    let ended = (
        "canceled".into(),
        Some("no Part it holds is wanted any more".into()),
    );
    assert_eq!(h.jobs().await, [ended]);
    assert_eq!(h.tracker.feed.searches(), 0, "never searched");
}

/// #1847: an Import that sets Locked while the upgrade Job searches ends the Job as
/// above, not as a failed search judged against the Title it read before.
/// Mutation: `advance` applies a Decide without `stop_reason` read again: the Job fails.
#[tokio::test(start_paused = true)]
async fn an_upgrade_searching_when_the_import_sets_locked_ends() {
    let h = Harness::new(&[1, 2, 3], &[]);
    h.import(Upgrades::On).await;
    *h.tracker.during.lock().unwrap() = Some(h.importing(Upgrades::Off));
    h.want_search().await;
    h.run(now(), 1).await;
    assert_eq!(h.tracker.feed.searches(), 1, "the Import came mid-search");
    let ended = (
        "canceled".into(),
        Some("no Part it holds is wanted any more".into()),
    );
    assert_eq!(h.jobs().await, [ended]);
}

/// Mutation: Decide's Locked refusal dropped: the pack holds episode 1 too.
#[tokio::test(start_paused = true)]
async fn a_show_its_source_does_not_upgrade_takes_a_pack_only_for_what_is_missing() {
    let h = Harness::new(&[1], &[PACK]);
    h.import(Upgrades::Off).await;
    h.run(now(), 6).await;
    assert_eq!(h.taken(), [PACK]);
    assert_eq!(h.held_by(PACK).await, [2, 3], "episode 1 keeps its file");
}

#[tokio::test(start_paused = true)]
async fn the_same_show_its_source_upgrades_takes_the_pack_for_every_episode() {
    let h = Harness::new(&[1], &[PACK]);
    h.import(Upgrades::On).await;
    h.run(now(), 6).await;
    assert_eq!(h.taken(), [PACK]);
    assert_eq!(h.held_by(PACK).await, [1, 2, 3]);
}

/// Mutation: `want::available` without its Locked filter: the backlog search starts a Job;
/// `looks_for_better` without it: `want_search` does.
#[tokio::test(start_paused = true)]
async fn a_held_show_its_source_does_not_upgrade_is_never_searched() {
    let h = Harness::new(&[1, 2, 3], &[SINGLE]);
    h.import(Upgrades::Off).await;
    h.run(now(), 24).await;
    assert_eq!(h.jobs().await, [], "the backlog search");
    h.want_search().await;
    assert_eq!(h.jobs().await, [], "an ask");
}

/// An upgrade running when the next Import finds upgrades off ends as any Job whose Parts are
/// no longer wanted, and lets go of its Download.
/// Mutation: `stop_reason` without its Locked arm: the Job keeps running.
#[tokio::test(start_paused = true)]
async fn an_upgrade_running_when_the_source_turns_upgrades_off_ends() {
    let h = Harness::new(&[1, 2, 3], &[SINGLE]);
    h.import(Upgrades::On).await;
    h.run(now(), 6).await;
    assert_eq!(h.taken(), [SINGLE], "upgrading");
    assert_eq!(h.jobs().await[0].0, "running");

    h.import(Upgrades::Off).await;
    h.run(now() + 6 * HOUR, 1).await;
    let jobs = h.jobs().await;
    let ended = (
        "canceled".into(),
        Some("no Part it holds is wanted any more".into()),
    );
    assert_eq!(jobs[0], ended, "{jobs:?}");
    assert!(jobs.iter().all(|(state, _)| state != "running"), "{jobs:?}");
    assert_eq!(h.world.client.removed().len(), 1, "its Download let go");
}

/// #1790: turning upgrades back on under the same Profile is an ask, as a new Profile is. The
/// season is searched at once; each episode it left wanting goes at the backlog search's
/// spacing. A call that changes nothing searches nothing.
/// Mutation: `upgrades_on` false: no Job, no search. `upgrades_on` without `before.locked`:
/// the second call starts a Job.
#[tokio::test(start_paused = true)]
async fn upgrades_turned_back_on_search_at_once() {
    let h = Harness::new(&[1, 2, 3], &[]);
    h.import(Upgrades::Off).await;
    // Matched first: a Want not matched is never searched (#2904).
    h.engine.pace_at(now()).await;
    let title_id = h.title_id().await;
    let on = json!({ "title_id": title_id, "profile_id": "uhd", "locked": false });
    let answer = h.call("title_set", on.clone()).await;
    assert_eq!(answer["jobs"].as_array().unwrap().len(), 1, "{answer:#}");
    assert_eq!(
        answer["change"], "locked off · searching 3 for better",
        "{answer:#}"
    );
    h.engine.pace_at(now()).await;
    h.engine.tick_at(now()).await.unwrap();
    let queries = h.tracker.feed.queries();
    assert_eq!(queries.len(), 1, "{queries:?}");
    assert_eq!((queries[0].season, queries[0].number), (Some(1), None));
    h.run(now(), 1).await;
    assert_eq!(
        h.tracker.feed.searches(),
        4,
        "the season, then each episode alone (#2787)"
    );

    let again = h.call("title_set", on).await;
    assert_eq!(again["jobs"], json!([]), "{again:#}");
    assert_eq!(again["change"], Value::Null, "{again:#}");
    h.run(now() + HOUR, 1).await;
    assert_eq!(
        h.tracker.feed.searches(),
        4,
        "nothing changed, nothing searched"
    );
}

/// #2163: one `title_set` with a Profile and locked off searches a held show at once
/// with one season search, whether it had that Profile and a Want or neither. `want_get` and
/// Activity say so alike. Called again it searches nothing: one search per season per change.
/// Mutation: the adopted arm of `set_title` starting no Jobs: the show with none answers
/// `profile none → uhd · locked off` and no Job; that arm logging no `want_changed`:
/// Activity says nothing.
#[tokio::test(start_paused = true)]
async fn upgrades_turned_on_with_a_profile_search_alike_with_a_want_or_none() {
    for monitored in [true, false] {
        let mut h = Harness::new(&[1, 2, 3], &[]);
        h.monitored = monitored;
        h.import(Upgrades::Off).await;
        let case = if monitored {
            "with a Want"
        } else {
            "with none"
        };
        // Matched, as on a live instance; Locked, nothing is searched.
        h.run(now() - HOUR, 1).await;
        assert_eq!(h.tracker.feed.searches(), 0, "{case}");
        let title_id = h.title_id().await;
        let on = json!({ "title_id": title_id, "profile_id": "uhd", "locked": false });
        let answer = h.call("title_set", on.clone()).await;
        assert_eq!(
            answer["jobs"].as_array().unwrap().len(),
            1,
            "{case}: {answer:#}"
        );
        let said = answer["change"].as_str().unwrap();
        assert!(
            said.ends_with("locked off · searching 3 for better"),
            "{case}: {said}"
        );
        let want_id = answer["jobs"][0]["want_id"].clone();
        let got = h.call("want_get", json!({ "want_id": want_id })).await;
        let attempt = &got["want"]["last_attempt"]["outcome"];
        assert_eq!(attempt, "searching", "{case}: {got:#}");
        assert_eq!(h.changes().await, [said], "{case}");

        h.engine.pace_at(now()).await;
        h.engine.tick_at(now()).await.unwrap();
        let queries = h.tracker.feed.queries();
        assert_eq!(queries.len(), 1, "{case}: {queries:?}");
        assert_eq!((queries[0].season, queries[0].number), (Some(1), None));
        h.run(now(), 1).await;
        // The Want over what it held alone is done: the backlog search leaves it (3.3).
        // No episode alone asks the season again (#2787).
        let searches = if monitored { 4 } else { 1 };
        assert_eq!(h.tracker.feed.searches(), searches, "{case}");
        let got = h.call("want_get", json!({ "want_id": want_id })).await;
        assert_eq!(
            got["want"]["search_at"].is_string(),
            monitored,
            "{case}: {got:#}"
        );

        let again = h.call("title_set", on).await;
        assert_eq!(again["jobs"], json!([]), "{case}: {again:#}");
        h.run(now() + HOUR, 1).await;
        assert_eq!(
            h.tracker.feed.searches(),
            searches,
            "{case}: nothing changed"
        );
    }
}

/// #2220: `title_set` answers that it started a search, and names the Want a Profile gave a
/// Title with none, so a page can say both. Mutation: `searching: false` in either arm of
/// `set_title`, or `want_added: None` in the adopted one, fails a case.
#[tokio::test(start_paused = true)]
async fn a_new_profile_answers_its_search_and_the_want_it_gave() {
    for monitored in [true, false] {
        let mut h = Harness::new(&[1, 2, 3], &[]);
        h.monitored = monitored;
        h.import(Upgrades::Off).await;
        h.run(now() - HOUR, 1).await;
        let title_id = h.title_id().await;
        let on = json!({ "title_id": title_id, "profile_id": "uhd", "locked": false });
        let answer = h.call("title_set", on.clone()).await;
        assert_eq!(answer["searching"], true, "{answer:#}");
        let want_id = answer["jobs"][0]["want_id"].clone();
        let added = if monitored { Value::Null } else { want_id };
        assert_eq!(answer["want_added"], added, "{answer:#}");

        let again = h.call("title_set", on).await;
        assert_eq!(again["searching"], false, "{again:#}");
        assert_eq!(again["want_added"], Value::Null, "{again:#}");
    }
}
