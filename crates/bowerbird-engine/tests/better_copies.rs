//! Only a Want looks for better copies (#1063): an open one from Feeds and the backlog search, a
//! done one a higher Level from a Feed and, for a file off target, one nearer it (#2142), a
//! canceled one and a Title with no Want nothing.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

mod common;

use std::sync::Arc;

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::{PartId, TitleId, WantId};
use bowerbird_core::plugin::{ClientDownloadId, DownloadFigures, DownloadState};
use bowerbird_core::{CallContext, Caller, ExternalIds, Kind, PartState, Release, WantState};
use bowerbird_engine::{Engine, Plugins};
use bowerbird_rules::Profiles;
use bowerbird_wants::want;
use common::{World, now};
use serde_json::{Value, json};

const MINUTE: i64 = 60;
const HOUR: i64 = 3600;
const DAY: i64 = 24 * HOUR;
const GB: u64 = 1_000_000_000;

/// 2160p, then 1080p with a target: a two-hour 1080p file of 6 GB is in range and off it,
/// one of 8 GB on it.
fn profiles() -> Profiles {
    common::profiles(json!({"two": {
        "levels": [
            { "resolution": "2160p" },
            { "resolution": "1080p", "target": "4GB/h" },
        ],
        "choose_after": "0s",
    }}))
}

fn plugins(world: &World, indexer: &Arc<FakeFeed>) -> Plugins {
    Plugins {
        indexers: common::indexers(vec![("tracker", indexer.clone())]),
        profiles: profiles(),
        ..world.plugins()
    }
}

fn release(name: &str, gb: u64) -> Release {
    Release {
        bytes: Some(gb * GB),
        ..common::release_from("tracker", name)
    }
}

struct Harness {
    world: World,
    indexer: Arc<FakeFeed>,
    engine: Engine,
}

impl Harness {
    fn new() -> Self {
        let world = World::new();
        let indexer = FakeFeed::new(true);
        let engine = world.engine(world.settings(), plugins(&world, &indexer));
        Self {
            world,
            indexer,
            engine,
        }
    }

    /// `part` held as a two-hour 1080p file of 6 GB: off the 1080p target.
    async fn hold(&self, part: PartId, path: &str) {
        self.hold_at(part, path, "1080p").await;
    }

    /// [`Harness::hold`] at `resolution`: at 720p it meets no Level of `two`.
    async fn hold_at(&self, part: PartId, path: &str, resolution: &'static str) {
        self.hold_sized(part, path, resolution, 6).await;
    }

    /// [`Harness::hold_at`], `gb` GB.
    async fn hold_sized(&self, part: PartId, path: &str, resolution: &'static str, gb: u64) {
        let path = path.to_owned();
        let on_disk = self.world.path("films").join(&path);
        std::fs::create_dir_all(on_disk.parent().unwrap()).unwrap();
        std::fs::write(&on_disk, b"").unwrap();
        self.world
            .store
            .call(move |c| {
                want::set_part_state(c, &part, PartState::Available)?;
                c.execute(
                    "UPDATE part SET body = json_set(body, '$.running_minutes', 120) WHERE id = ?1",
                    [&part],
                )?;
                let quality =
                    format!(r#"{{"source":"web_dl","resolution":"{resolution}","modifier":null}}"#);
                common::hold(c, &part, "films", &path, gb * GB, &quality)?;
                // As a placement does, so no pace sees it open first.
                let title_id = want::part(c, &part)?.title_id;
                want::fulfill(c, &title_id)?;
                Ok(())
            })
            .await
            .unwrap();
    }

    /// A film Want under `two`, its file held: fulfilled, off target.
    async fn done_film(&self) -> (WantId, TitleId) {
        self.done_film_at("1080p").await
    }

    /// [`Harness::done_film`], its file at `resolution`.
    async fn done_film_at(&self, resolution: &'static str) -> (WantId, TitleId) {
        self.done_film_sized(resolution, 6).await
    }

    /// [`Harness::done_film`], its file at `resolution` of `gb` GB.
    async fn done_film_sized(&self, resolution: &'static str, gb: u64) -> (WantId, TitleId) {
        let ids = self.held_film(resolution, gb).await;
        self.run(now()).await;
        ids
    }

    /// A film Want under `two` fulfilled by a file at `resolution` of `gb` GB, the worker not run.
    async fn held_film(&self, resolution: &'static str, gb: u64) -> (WantId, TitleId) {
        let (want, part) = self
            .world
            .matched_film("Arrow Lake", 2019, "two", PartState::Missing, Some(120))
            .await;
        let path = "Arrow Lake (2019)/Arrow Lake (2019).mkv";
        self.hold_sized(part, path, resolution, gb).await;
        assert_eq!(
            self.state(&want.title.id).await,
            WantState::Available,
            "fulfilled"
        );
        (want.id, want.title.id)
    }

    async fn state(&self, title_id: &TitleId) -> WantState {
        let title_id = title_id.clone();
        let want = self.world.store.call(move |c| want::of_title(c, &title_id));
        want.await.unwrap().unwrap().state
    }

    async fn run(&self, now: i64) {
        self.engine.pace_at(now).await;
        self.engine.tick_at(now).await.unwrap();
    }

    /// The backlog search over a day from `start`, at its own spacing.
    async fn backlog_search_a_day(&self, start: i64) {
        for at in (0..DAY).step_by(15 * 60) {
            self.run(start + at).await;
        }
    }

    /// `releases` appear in the Feed and the worker takes what it takes.
    async fn feed(&self, now: i64, releases: Vec<Release>) {
        self.indexer.publish(releases);
        self.engine.follow(now).await;
        self.engine.tick_at(now).await.unwrap();
        self.engine.tick_at(now).await.unwrap();
    }

    /// `title_get`'s `level` and `wants_better` of the Title's one file, and whether
    /// `title_list`'s `wants_better` lists it.
    async fn judged(&self, title_id: &TitleId) -> (Value, Value, bool) {
        let registry = self.world.registry_with(&profiles(), &self.engine);
        let call = |name: &'static str, input: Value| {
            let context = CallContext {
                caller: Caller::User(bowerbird_core::id::UserId::generate()),
            };
            let registry = &registry;
            async move { registry.call(context, name, input).await.unwrap() }
        };
        let got = call("title_get", json!({ "title_id": title_id })).await;
        let listed = call("title_list", json!({ "wants_better": true })).await;
        let file = &got["media_files"][0];
        (
            file["level"].clone(),
            file["wants_better"].clone(),
            listed["total"] == 1,
        )
    }

    /// `want_search` for the Title, as its page's Search now asks.
    async fn ask(&self, title_id: &TitleId) -> Value {
        let registry = self.world.registry_with(&profiles(), &self.engine);
        let context = CallContext {
            caller: Caller::User(bowerbird_core::id::UserId::generate()),
        };
        let input = json!({ "title_id": title_id });
        registry.call(context, "want_search", input).await.unwrap()
    }

    fn taken(&self) -> Vec<String> {
        let added = self.world.client.added().into_iter();
        added.map(|release| release.name).collect()
    }
}

/// A done Want, its file on target, searches nothing, but takes a higher Level when a Feed brings
/// one; never a better copy of the same Level.
#[tokio::test(start_paused = true)]
async fn a_done_film_takes_a_higher_level_from_a_feed_and_is_never_searched() {
    let h = Harness::new();
    let start = now();
    h.engine.follow(start).await;
    h.done_film_sized("1080p", 8).await;

    h.backlog_search_a_day(start).await;
    assert_eq!(h.indexer.searches(), 0, "no backlog search for a done Want");

    let on_target = "Arrow.Lake.2019.1080p.WEB-DL-GROUP";
    h.feed(start + DAY, vec![release(on_target, 8)]).await;
    assert!(
        h.taken().is_empty(),
        "the same Level, on target, is not taken"
    );

    let higher = "Arrow.Lake.2019.2160p.WEB-DL-GROUP";
    h.feed(start + DAY + 15 * MINUTE, vec![release(higher, 20)])
        .await;
    assert_eq!(h.taken(), [higher]);
    h.backlog_search_a_day(start + 2 * DAY).await;
    assert_eq!(
        h.indexer.searches(),
        0,
        "taken from the Feed, and no search after"
    );
}

/// BEHAVIORS.md 3.3: a done Want's own ask searches at once, and only a higher Level replaces
/// its file: a copy of the same Level on target is not taken.
#[tokio::test(start_paused = true)]
async fn a_done_film_asked_by_hand_takes_only_a_higher_level() {
    let h = Harness::new();
    let start = now();
    let (_, title_id) = h.done_film_sized("1080p", 8).await;
    let on_target = release("Arrow.Lake.2019.1080p.WEB-DL-GROUP", 8);
    h.indexer.find(vec![on_target.clone()]);
    h.ask(&title_id).await;
    h.run(start).await;
    assert_eq!(h.indexer.searches(), 1, "searched at once");
    assert!(h.taken().is_empty(), "the same Level, on target");

    let higher = "Arrow.Lake.2019.2160p.WEB-DL-GROUP";
    h.indexer.find(vec![on_target, release(higher, 20)]);
    h.ask(&title_id).await;
    h.run(start + MINUTE).await;
    assert_eq!(h.indexer.searches(), 2);
    assert_eq!(h.taken(), [higher]);
}

/// A canceled Want takes nothing, from a Feed or the backlog search; its file stays.
#[tokio::test(start_paused = true)]
async fn a_canceled_wants_file_is_never_upgraded() {
    let h = Harness::new();
    let start = now();
    h.engine.follow(start).await;
    // Not run before the cancel: the backlog search would take its file off target.
    let (want_id, title_id) = h.held_film("1080p", 6).await;
    let bus = h.world.bus.clone();
    h.world
        .store
        .call(move |c| want::cancel(c, &bus, &want_id, "local"))
        .await
        .unwrap();
    assert_eq!(h.state(&title_id).await, WantState::Canceled);

    h.backlog_search_a_day(start).await;
    let offered = vec![
        release("Arrow.Lake.2019.1080p.WEB-DL-GROUP", 8),
        release("Arrow.Lake.2019.2160p.WEB-DL-GROUP", 20),
    ];
    h.feed(start + DAY, offered).await;
    assert!(h.taken().is_empty());
    assert_eq!(h.indexer.searches(), 0);
}

/// #1933: canceling a done film while its upgrade downloads stops that Download at the next
/// round, as for a first download; the held file stays.
// Mutation: `stop_reason` ignoring `canceled` leaves the upgrade in the client.
// Mutation: `let_go` not marking an available Part stopping reads it running.
#[tokio::test(start_paused = true)]
async fn a_canceled_wants_running_upgrade_stops_and_its_held_file_stays() {
    let h = Harness::new();
    let start = now();
    let (_, title_id) = h.done_film().await;
    let higher = "Arrow.Lake.2019.2160p.WEB-DL-GROUP";
    h.indexer.find(vec![release(higher, 20)]);
    h.ask(&title_id).await;
    h.run(start).await;
    assert_eq!(h.taken(), [higher]);
    let upgrade = ClientDownloadId::new("fake-1");
    let half = DownloadFigures {
        bytes: Some(20 * GB),
        bytes_done: Some(10 * GB),
        ..DownloadFigures::default()
    };
    h.world
        .client
        .set_status(&upgrade, DownloadState::Downloading, 0.5, half);
    h.run(start + MINUTE).await;

    let registry = h.world.registry_with(&profiles(), &h.engine);
    let call = |name: &'static str, input: Value| {
        let context = CallContext {
            caller: Caller::User(bowerbird_core::id::UserId::generate()),
        };
        let registry = &registry;
        async move { registry.call(context, name, input).await.unwrap() }
    };
    let input = json!({ "title_id": title_id });
    let got = call("title_get", input.clone()).await;
    assert_eq!(got["downloads"][0]["stopping"], false, "upgrading");
    let file = |got: &Value| {
        let files = got["media_files"].as_array().unwrap();
        assert_eq!(files.len(), 1, "{files:?}");
        (files[0]["id"].clone(), files[0]["path"].clone())
    };
    let held = file(&got);

    call("want_cancel", json!({ "want_id": got["want"]["id"] })).await;
    let got = call("title_get", input.clone()).await;
    assert_eq!(got["downloads"][0]["stopping"], true, "canceled");

    h.run(start + 2 * MINUTE).await;
    assert_eq!(h.world.client.removed(), [upgrade], "its Job stopped");
    let got = call("title_get", input).await;
    assert_eq!(got["downloads"], json!([]));
    assert_eq!(file(&got), held, "the held file stays");
    let on_disk = h.world.path("films").join(held.1.as_str().unwrap());
    assert!(on_disk.exists());
    assert_eq!(h.state(&title_id).await, WantState::Canceled);
}

/// A done film below the top Level wants better, since a Feed may still move it up; once
/// canceled, nothing will, and it reads neither Upgrade nor Top.
#[tokio::test(start_paused = true)]
async fn title_get_says_a_done_film_below_the_top_wants_better_and_a_canceled_one_does_not() {
    let h = Harness::new();
    let (want_id, title_id) = h.done_film().await;
    assert_eq!(h.judged(&title_id).await, (json!(2), json!(true), true));
    let bus = h.world.bus.clone();
    h.world
        .store
        .call(move |c| want::cancel(c, &bus, &want_id, "local"))
        .await
        .unwrap();
    assert_eq!(h.judged(&title_id).await, (json!(2), json!(false), false));
}

/// An open Want chases the target within a Level too: the backlog search searches its held episode,
/// and a Feed's copy on target replaces the one off it.
#[tokio::test(start_paused = true)]
async fn an_open_wants_file_is_searched_and_taken_on_target() {
    let h = Harness::new();
    let start = now();
    h.engine.follow(start).await;
    let want = h
        .world
        .matched_show("Copper Street", 2019, "two", &[(1, 1)], Some(120))
        .await;
    let title_id = want.title.id.clone();
    let parts = h.world.store.call(move |c| want::parts(c, &title_id));
    let part = parts.await.unwrap().remove(0).id;
    h.hold(
        part,
        "Copper Street (2019)/Season 01/Copper Street - S01E01.mkv",
    )
    .await;
    h.run(start).await;
    assert_eq!(h.state(&want.title.id).await, WantState::MayReturn);

    h.backlog_search_a_day(start).await;
    assert_eq!(
        h.indexer.searches(),
        2,
        "once a day: the episode, then its season"
    );

    let on_target = "Copper.Street.S01E01.1080p.WEB-DL-GROUP";
    h.feed(start + DAY, vec![release(on_target, 8)]).await;
    assert_eq!(h.taken(), [on_target]);
}

/// BEHAVIORS.md 3.3: the backlog search, not a Feed, finds an open Want's held episode a higher
/// Level: the first day's search finds nothing better, the next day's does.
#[tokio::test(start_paused = true)]
async fn the_backlog_search_finds_an_open_wants_held_episode_a_higher_level() {
    let h = Harness::new();
    let start = now();
    h.engine.follow(start).await;
    let want = h
        .world
        .matched_show("Copper Street", 2019, "two", &[(1, 1)], Some(120))
        .await;
    let title_id = want.title.id.clone();
    let parts = h.world.store.call(move |c| want::parts(c, &title_id));
    let part = parts.await.unwrap().remove(0).id;
    h.hold(
        part,
        "Copper Street (2019)/Season 01/Copper Street - S01E01.mkv",
    )
    .await;

    h.backlog_search_a_day(start).await;
    assert_eq!(h.indexer.searches(), 2, "the episode, then its season");
    assert!(h.taken().is_empty(), "nothing better found");

    let higher = "Copper.Street.S01E01.2160p.WEB-DL-GROUP";
    h.indexer.find(vec![release(higher, 20)]);
    h.backlog_search_a_day(start + DAY).await;
    assert_eq!(h.indexer.searches(), 3, "once a day");
    assert_eq!(h.taken(), [higher]);
}

/// A Title with no Want is never searched by the backlog search, though its Profile wants better
/// than its file.
#[tokio::test(start_paused = true)]
async fn the_backlog_search_never_searches_a_title_with_no_want() {
    let h = Harness::new();
    let start = now();
    h.engine.follow(start).await;
    h.world
        .store
        .call(|c| {
            let ids = ExternalIds::default();
            let found = want::title_for(c, Kind::Film, "Arrow Lake", Some(2019), &ids)?;
            let (title_id, _) = found.unwrap();
            c.execute(
                "UPDATE title SET body = json_set(body, '$.profile_id', 'two') WHERE id = ?1",
                [&title_id],
            )?;
            let part = want::film_part(c, &title_id)?;
            want::set_part_state(c, &part, PartState::Available)?;
            let quality = r#"{"source":"web_dl","resolution":"1080p","modifier":null}"#;
            common::hold(c, &part, "films", "Arrow Lake (2019).mkv", 6 * GB, quality)?;
            assert!(want::of_title(c, &title_id)?.is_none(), "no Want");
            Ok(())
        })
        .await
        .unwrap();

    h.backlog_search_a_day(start).await;
    assert_eq!(h.indexer.searches(), 0);
}

/// The backlog search's pace does not rise with the Library: ten or a hundred held episodes wanting
/// better, it searches four an hour.
#[tokio::test(start_paused = true)]
async fn the_backlog_search_hour_is_four_searches_whatever_the_librarys_size() {
    for episodes in [10, 100] {
        let h = Harness::new();
        let start = now();
        h.engine.follow(start).await;
        let numbers: Vec<(u32, u32)> = (1..=episodes).map(|number| (1, number)).collect();
        let want = h
            .world
            .matched_show("Copper Street", 2019, "two", &numbers, Some(120))
            .await;
        let title_id = want.title.id.clone();
        let parts = h.world.store.call(move |c| want::parts(c, &title_id));
        for part in parts.await.unwrap() {
            let path = format!("Copper Street/S01E{:03}.mkv", part.number.unwrap());
            h.hold(part.id, &path).await;
        }
        for at in (0..HOUR).step_by(30) {
            h.run(start + at).await;
        }
        // The season, then three alone, each also asking its season (#2784).
        assert_eq!(h.indexer.searches(), 7, "{episodes} episodes");
    }
}

/// An open Want's file that meets no Level is searched by the backlog search and
/// replaced by a Release meeting any Level, never by one meeting none.
#[tokio::test(start_paused = true)]
async fn an_open_wants_file_meeting_no_level_is_searched_and_replaced() {
    let h = Harness::new();
    let start = now();
    let want = h
        .world
        .matched_show("Copper Street", 2019, "two", &[(1, 1)], Some(120))
        .await;
    let title_id = want.title.id.clone();
    let parts = h.world.store.call(move |c| want::parts(c, &title_id));
    let part = parts.await.unwrap().remove(0).id;
    let path = "Copper Street (2019)/Season 01/Copper Street - S01E01.mkv";
    h.hold_at(part, path, "720p").await;
    h.run(start).await;
    assert_eq!(h.state(&want.title.id).await, WantState::MayReturn);
    assert!(h.judged(&want.title.id).await.2, "title_list lists it");

    h.indexer
        .find(vec![release("Copper.Street.S01E01.720p.WEB-DL-GROUP", 6)]);
    h.backlog_search_a_day(start).await;
    assert_eq!(h.indexer.searches(), 2, "the episode, then its season");
    assert!(h.taken().is_empty(), "a Release meeting no Level");

    let fitting = "Copper.Street.S01E01.1080p.WEB-DL-GROUP";
    h.indexer.find(vec![release(fitting, 6)]);
    h.backlog_search_a_day(start + DAY).await;
    assert_eq!(h.indexer.searches(), 3);
    assert_eq!(h.taken(), [fitting]);
}

/// A done Want's file that meets no Level takes any Level from a Feed, and is never searched.
#[tokio::test(start_paused = true)]
async fn a_done_wants_file_meeting_no_level_takes_any_level_from_a_feed_only() {
    let h = Harness::new();
    let start = now();
    h.engine.follow(start).await;
    let (_, title_id) = h.done_film_at("720p").await;
    assert_eq!(h.judged(&title_id).await, (Value::Null, json!(true), true));

    let fitting = "Arrow.Lake.2019.1080p.WEB-DL-GROUP";
    h.indexer.find(vec![release(fitting, 6)]);
    h.backlog_search_a_day(start).await;
    assert_eq!(h.indexer.searches(), 0, "no backlog search for a done Want");
    assert!(h.taken().is_empty());

    let no_level = "Arrow.Lake.2019.720p.WEB-DL-GROUP";
    h.feed(start + DAY, vec![release(no_level, 6)]).await;
    assert!(h.taken().is_empty(), "a Release meeting no Level");
    h.feed(start + DAY + 15 * MINUTE, vec![release(fitting, 6)])
        .await;
    assert_eq!(h.taken(), [fitting], "below the top Level");
    assert_eq!(h.indexer.searches(), 0);
}

#[tokio::test(start_paused = true)]
async fn a_canceled_wants_file_meeting_no_level_is_never_replaced() {
    let h = Harness::new();
    let start = now();
    h.engine.follow(start).await;
    let (want_id, title_id) = h.done_film_at("720p").await;
    let bus = h.world.bus.clone();
    h.world
        .store
        .call(move |c| want::cancel(c, &bus, &want_id, "local"))
        .await
        .unwrap();
    assert_eq!(
        h.judged(&title_id).await,
        (Value::Null, json!(false), false)
    );

    let fitting = "Arrow.Lake.2019.1080p.WEB-DL-GROUP";
    h.indexer.find(vec![release(fitting, 6)]);
    h.backlog_search_a_day(start).await;
    h.feed(start + DAY, vec![release(fitting, 6)]).await;
    assert!(h.taken().is_empty());
    assert_eq!(h.indexer.searches(), 0);
}

/// The backlog search's pace is unchanged by upgrades: 200 held episodes wanting better across ten
/// seasons cost at most 96 searches in a day (4 an hour). An episode is searched at most
/// twice: with its season, then alone when that search found nothing for it (#1641).
#[tokio::test(start_paused = true)]
async fn two_hundred_episodes_wanting_better_keep_the_backlog_search_pace() {
    let h = Harness::new();
    let start = now();
    h.engine.follow(start).await;
    let episodes: Vec<(u32, u32)> = (1..=10)
        .flat_map(|season| (1..=20).map(move |number| (season, number)))
        .collect();
    let want = h
        .world
        .matched_show("Copper Street", 2019, "two", &episodes, Some(120))
        .await;
    let title_id = want.title.id.clone();
    let parts = h.world.store.call(move |c| want::parts(c, &title_id));
    for part in parts.await.unwrap() {
        let (season, number) = (part.season.unwrap(), part.number.unwrap());
        let path = format!("Copper Street/S{season:02}E{number:02}.mkv");
        h.hold(part.id, &path).await;
    }

    h.backlog_search_a_day(start).await;
    let searches = h.indexer.searches();
    // 96 a day, each asking at most its season too (#2784).
    assert!((1..=192).contains(&searches), "{searches} searches");
    let most: i64 = h
        .world
        .store
        .call(|c| {
            Ok(c.query_row(
                "SELECT coalesce(max(n), 0) FROM
                     (SELECT count(*) AS n FROM job_part GROUP BY part_id)",
                [],
                |r| r.get(0),
            )?)
        })
        .await
        .unwrap();
    assert!(most <= 2, "with its season, then alone: {most}");
}

/// #1995: narrowing a Scope past a held episode while its upgrade downloads stops that
/// Download, as a cancel does (BEHAVIORS.md 1.5); the held file stays.
// Mutation: `stop_reason` not stopping on skipped Parts leaves the upgrade in the client.
// Mutation: `set_part_state` not marking a skipped Part stopping reads it running.
#[tokio::test(start_paused = true)]
async fn narrowing_past_a_held_episode_stops_its_running_upgrade_and_keeps_its_file() {
    let h = Harness::new();
    let start = now();
    let want = h
        .world
        .matched_show("Copper Street", 2019, "two", &[(1, 1), (1, 2)], Some(120))
        .await;
    let title_id = want.title.id.clone();
    let id = title_id.clone();
    let parts = h.world.store.call(move |c| want::parts(c, &id));
    for part in parts.await.unwrap() {
        let number = part.number.unwrap();
        let path = format!("Copper Street (2019)/Season 01/Copper Street - S01E0{number}.mkv");
        h.hold(part.id, &path).await;
    }
    let higher = "Copper.Street.S01E01.2160p.WEB-DL-GROUP";
    h.indexer.find(vec![release(higher, 20)]);
    h.ask(&title_id).await;
    h.run(start).await;
    assert_eq!(h.taken(), [higher]);
    let upgrade = ClientDownloadId::new("fake-1");
    let half = DownloadFigures {
        bytes: Some(20 * GB),
        bytes_done: Some(10 * GB),
        ..DownloadFigures::default()
    };
    h.world
        .client
        .set_status(&upgrade, DownloadState::Downloading, 0.5, half);
    h.run(start + MINUTE).await;

    let registry = h.world.registry_with(&profiles(), &h.engine);
    let call = |name: &'static str, input: Value| {
        let context = CallContext {
            caller: Caller::User(bowerbird_core::id::UserId::generate()),
        };
        let registry = &registry;
        async move { registry.call(context, name, input).await.unwrap() }
    };
    let input = json!({ "title_id": title_id });
    let got = call("title_get", input.clone()).await;
    assert_eq!(got["downloads"][0]["stopping"], false, "upgrading");
    assert_eq!(got["parts_available"], 2, "both held");

    let second = json!({"parts": [{"season": 1, "number": 2}]});
    let scope = json!({"selection": second, "future": false});
    call(
        "want_rescope",
        json!({ "want_id": want.id, "scope": scope }),
    )
    .await;
    let got = call("title_get", input.clone()).await;
    assert_eq!(
        got["downloads"][0]["stopping"], true,
        "narrowed past: {got}"
    );

    h.run(start + 2 * MINUTE).await;
    assert_eq!(h.world.client.removed(), [upgrade], "its Job stopped");
    let got = call("title_get", input).await;
    assert_eq!(got["downloads"], json!([]));
    assert_eq!(got["parts_available"], 2, "both still held: {got}");
    let first = "Copper Street (2019)/Season 01/Copper Street - S01E01.mkv";
    assert!(h.world.path("films").join(first).exists());
}

impl Harness {
    /// The film's word from `want_get`, `want_list` asked for nothing, `title_get` and
    /// `title_list`, in that order.
    async fn words(&self, want_id: &WantId, title_id: &TitleId) -> Vec<Value> {
        let registry = self.world.registry_with(&profiles(), &self.engine);
        let call = |name: &'static str, input: Value| {
            let context = CallContext {
                caller: Caller::User(bowerbird_core::id::UserId::generate()),
            };
            let registry = &registry;
            async move { registry.call(context, name, input).await.unwrap() }
        };
        let got = call("want_get", json!({ "want_id": want_id })).await;
        let listed = call("want_list", json!({})).await;
        let title = call("title_get", json!({ "title_id": title_id })).await;
        let titles = call("title_list", json!({ "held": null })).await;
        let listed = (listed["items"].as_array().unwrap().iter())
            .find(|item| item["id"] == want_id.as_str())
            .map_or(Value::Null, |item| item["state"].clone());
        vec![
            got["want"]["state"].clone(),
            listed,
            title["want_state"].clone(),
            titles["items"][0]["want_state"].clone(),
        ]
    }

    /// The names of the films and shows searched for, in order.
    fn searched(&self) -> Vec<String> {
        self.indexer.queries().into_iter().map(|q| q.name).collect()
    }
}

/// #2142: a fulfilled Want whose file is off its Level's target reads Off target on every
/// read, wants better, and takes a Release on target from a Feed.
///
/// Mutation: `judged` ignoring `off_target`: every word reads `available`.
#[tokio::test(start_paused = true)]
async fn a_done_film_off_target_reads_off_target_and_takes_one_on_target() {
    let h = Harness::new();
    let start = now();
    h.engine.follow(start).await;
    let (want_id, title_id) = h.done_film().await;
    let off = json!("off_target");
    // #2469: fulfilled, so `want_list`'s default leaves it out.
    let words = [off.clone(), Value::Null, off.clone(), off];
    assert_eq!(h.words(&want_id, &title_id).await, words);
    assert_eq!(h.judged(&title_id).await, (json!(2), json!(true), true));

    let on_target = "Arrow.Lake.2019.1080p.WEB-DL-GROUP";
    h.feed(start + MINUTE, vec![release(on_target, 8)]).await;
    assert_eq!(h.taken(), [on_target]);
}

/// #2469: Open is vocabulary's, `want::is_open`. An Off target Want is fulfilled, so
/// `want_list` lists it only under its own state, and `open` does not count it.
///
/// Mutation: `shown` with no `states` keeping all but Done and Canceled, as before: the
/// default lists Arrow Lake.
#[tokio::test(start_paused = true)]
async fn want_list_leaves_out_an_off_target_want_unless_named() {
    let h = Harness::new();
    h.engine.follow(now()).await;
    let (want_id, _) = h.done_film().await;
    h.world
        .matched_film("Copper Street", 2019, "two", PartState::Missing, Some(120))
        .await;
    let registry = h.world.registry_with(&profiles(), &h.engine);
    let list = |input: Value| {
        let context = CallContext {
            caller: Caller::User(bowerbird_core::id::UserId::generate()),
        };
        let registry = &registry;
        async move { registry.call(context, "want_list", input).await.unwrap() }
    };
    let names = |listed: &Value| -> Vec<String> {
        (listed["items"].as_array().unwrap().iter())
            .map(|item| item["title"]["name"].as_str().unwrap().to_owned())
            .collect()
    };

    let open = list(json!({})).await;
    assert_eq!(names(&open), ["Copper Street"], "{open}");
    assert_eq!(open["open"], 1, "{open}");
    let off = list(json!({"states": ["off_target"]})).await;
    assert_eq!(names(&off), ["Arrow Lake"], "{off}");
    assert_eq!(off["items"][0]["id"], want_id.as_str());
    assert_eq!(off["open"], 1, "`open` does not depend on `states`");
}

/// #2610: the default list, its `total` and `open` count the states the description names:
/// every state but available, canceled and off_target (BEHAVIORS 1.12), so they equal the
/// sum of `by_state` over those states.
///
/// Mutation: `shown` with no `states` keeping off_target: `total` is 2, the open-state sum is 1.
#[tokio::test(start_paused = true)]
async fn the_default_lists_total_is_the_open_states_of_by_state() {
    let h = Harness::new();
    h.engine.follow(now()).await;
    h.done_film().await;
    h.world
        .matched_film("Copper Street", 2019, "two", PartState::Missing, Some(120))
        .await;
    let registry = h.world.registry_with(&profiles(), &h.engine);
    let context = CallContext {
        caller: Caller::User(bowerbird_core::id::UserId::generate()),
    };
    let listed = registry
        .call(context, "want_list", json!({}))
        .await
        .unwrap();
    let rows = listed["by_state"].as_array().unwrap();
    let states: Vec<&str> = rows.iter().map(|r| r["state"].as_str().unwrap()).collect();
    assert!(states.contains(&"off_target"), "{listed}");
    let open: u64 = (rows.iter())
        .filter(|r| {
            !["available", "canceled", "off_target"].contains(&r["state"].as_str().unwrap())
        })
        .map(|r| r["wants"].as_u64().unwrap())
        .sum();
    assert_eq!(listed["total"], open, "{listed}");
    assert_eq!(listed["open"], open, "{listed}");
}

/// #2142: a file on target, or in range at a Level with no target, leaves the Want Done,
/// and the backlog search never searches it.
#[tokio::test(start_paused = true)]
async fn a_done_film_on_target_or_with_no_target_is_done_and_never_searched() {
    for (resolution, gb) in [("1080p", 8), ("2160p", 30)] {
        let h = Harness::new();
        let start = now();
        h.engine.follow(start).await;
        let (want_id, title_id) = h.done_film_sized(resolution, gb).await;
        let words = h.words(&want_id, &title_id).await;
        let done = json!("available");
        assert_eq!(words, [done.clone(), Value::Null, done.clone(), done]);
        h.backlog_search_a_day(start).await;
        assert_eq!(h.indexer.searches(), 0, "{resolution}");
    }
}

/// #2142: the backlog search takes a missing Part searched a day ago before a done Want's
/// file off target never searched, and that file a spacing later.
///
/// Mutation: `backlog_wanted` returning the off-target Parts among the others: Arrow Lake,
/// never searched, goes first.
#[tokio::test(start_paused = true)]
async fn the_backlog_search_takes_a_missing_part_before_an_off_target_one() {
    let h = Harness::new();
    let start = now();
    h.engine.follow(start).await;
    h.world
        .matched_show("Copper Street", 2019, "two", &[(1, 1)], Some(120))
        .await;
    h.run(start).await;
    // Each search of the episode also asks its season (#2784).
    let street = ["Copper Street"; 2];
    assert_eq!(h.searched(), street, "a new Want, at once");
    h.held_film("1080p", 6).await;

    let later = start + DAY + MINUTE;
    h.run(later).await;
    assert_eq!(h.searched(), [street, street].concat());
    h.run(later + 15 * MINUTE).await;
    assert_eq!(
        h.searched(),
        [&street[..], &street, &["Arrow Lake"]].concat()
    );
}

/// #2142: while the backlog search catches up after a gap in a Feed, a search every two
/// minutes, it never takes a file off target; once caught up it does.
///
/// Mutation: `backlog_wanted` ignoring `catching_up`: Arrow Lake is searched at once.
#[tokio::test(start_paused = true)]
async fn catching_up_after_a_gap_never_searches_a_file_off_target() {
    let h = Harness::new();
    let start = now();
    h.engine.follow(start).await;
    h.held_film("1080p", 6).await;
    let opened = bowerbird_core::date::timestamp(start);
    h.world
        .store
        .call(move |c| {
            c.execute(
                "UPDATE feed SET body = json_set(body, '$.row.gap_opened_at', ?1)",
                [&opened],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    for at in (0..12 * HOUR).step_by(2 * 60) {
        h.run(start + at).await;
    }
    assert_eq!(h.indexer.searches(), 0, "catching up");
    h.run(start + 12 * HOUR + MINUTE).await;
    assert_eq!(h.searched(), ["Arrow Lake"]);
}
