//! BEHAVIORS.md 1.4 (#1898): asking for one season of a show a scan found takes that one
//! season. The held ones are not counted, judged or searched, the Title's Locked
//! stays, and its Profile changes only when the ask names another. Real scan over a temp
//! folder.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]
#![allow(
    clippy::disallowed_methods,
    reason = "tests lay out their own Library files"
)]

use crate::common;

use std::sync::Arc;

use bowerbird_compare::import::{
    EpisodeMonitoring, FoundFile, SeasonMonitoring, ShowMonitoring, SourceItem, import_item,
};
use bowerbird_core::fake::{FakeFeed, FakeMetadataSource};
use bowerbird_core::id::{MediaPathId, PartId, ProfileId, TitleId, UserId};
use bowerbird_core::plugin::{SearchQuery, ShowStatus};
use bowerbird_core::{CallContext, Caller, ExternalIds, Kind, LibraryPath, PartNumber};
use bowerbird_engine::{Engine, Plugins};
use bowerbird_profiles::Profiles;
use bowerbird_wants::want;
use common::{World, now};
use serde_json::{Value, json};

const TMDB: u64 = 9_101;
const DAY: i64 = 24 * 3600;

/// A held 1080p file wants better under `two`; `one` is met by it.
fn profiles() -> Profiles {
    common::profiles(json!({
        "two": {
            "levels": [{ "resolution": "2160p" }, { "resolution": "1080p" }],
        },
        "one": { "levels": [{ "resolution": "1080p" }] },
    }))
}

struct Harness {
    world: World,
    tracker: Arc<FakeFeed>,
    engine: Engine,
}

impl Harness {
    /// Ember Cove, season 1 of three episodes on disk at 1080p and S02E04 out, found by a scan and
    /// matched as the worker matches it. No Profile.
    async fn new() -> (Self, TitleId) {
        let h = Self::with_nothing_on_disk();
        h.scan_season_1().await;
        h.engine.match_adopted_at(now()).await.unwrap();
        let title_id = h.title_id().await;
        (h, title_id)
    }

    fn with_nothing_on_disk() -> Self {
        let world = World::new();
        let tracker = FakeFeed::new(true);
        let metadata = common::show(
            "Ember Cove",
            TMDB,
            ShowStatus::Ended,
            &[
                (1, 1, "2024-01-01"),
                (1, 2, "2024-01-08"),
                (1, 3, "2024-01-15"),
                (2, 4, "2024-01-22"),
            ],
        );
        let plugins = Plugins {
            metadata_source: Arc::new(FakeMetadataSource {
                titles: vec![metadata],
            }),
            indexers: common::indexers(vec![("tracker", tracker.clone())]),
            profiles: profiles(),
            ..world.plugins()
        };
        let engine = world.engine(world.settings(), plugins);
        Self {
            world,
            tracker,
            engine,
        }
    }

    async fn scan_season_1(&self) {
        for number in 1..=3 {
            let relative = format!(
                "Ember Cove (2024)/Season 01/Ember.Cove.S01E0{number}.1080p.WEB-DL-GRP.mkv"
            );
            let path = self.world.path("films").join(relative);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, b"video").unwrap();
        }
        let scanned = self.engine.scan_library().await.unwrap().unwrap();
        let films = &scanned.media_paths[&MediaPathId::new("films")];
        assert_eq!(films.adopted, 3, "{scanned:#?}");
    }

    async fn title_id(&self) -> TitleId {
        self.world
            .store
            .call(|c| {
                let ids = ExternalIds {
                    tmdb_id: Some(TMDB),
                    ..ExternalIds::default()
                };
                Ok(want::find(c, Kind::Show, "-", None, &ids)?.unwrap().id)
            })
            .await
            .unwrap()
    }

    async fn call(&self, operation: &str, input: Value) -> Value {
        let mut registry = self.world.registry_with(&profiles(), &self.engine);
        // The Title search; a `local` one never asks the source.
        bowerbird_metadata::register(
            &mut registry,
            &self.world.plugins().metadata_source,
            &self.world.store,
            &self.world.bus,
            &self.world.library_config,
            &bowerbird_http::cache::Caches::new(self.world.path("cache")),
            &bowerbird_wants::testing::served(),
            self.world.mode,
            &bowerbird_wants::testing::no_refresh_queue(),
        )
        .unwrap();
        let context = CallContext {
            caller: Caller::User(UserId::generate()),
        };
        registry.call(context, operation, input).await.unwrap()
    }

    /// `want_add` for season 2, episode 4 alone, under `profile`.
    async fn ask_season_2(&self, profile: &str) -> Value {
        let ask = json!({
            "kind": "show",
            "name": "Ember Cove",
            "year": 2024,
            "ids": { "tmdb_id": TMDB },
            "scope": {
                "selection": { "seasons": [2] },
                "future": false,
            },
            "profile_id": profile,
        });
        self.call("want_add", ask).await
    }

    /// The worker for a day from `start`.
    async fn run_a_day(&self, start: i64) {
        for at in (0..DAY).step_by(common::LOOK) {
            self.engine.pace_at(start + at).await;
            self.engine.tick_at(start + at).await.unwrap();
        }
        self.engine.search_missing(start + DAY, true).await.unwrap();
        self.engine.tick_at(start + DAY).await.unwrap();
    }

    async fn title(&self, title_id: &TitleId) -> Value {
        let input = json!({ "title_id": title_id, "seasons": [1, 2] });
        self.call("title_get", input).await
    }

    /// The episode numbers every Job of the Title covered.
    async fn job_episodes(&self) -> Vec<u32> {
        let mut numbers: Vec<u32> = self
            .world
            .store
            .call(|c| {
                let mut statement = c.prepare("SELECT part_id FROM job_part")?;
                let rows = statement.query_map([], |r| r.get::<_, PartId>(0))?;
                let mut numbers = Vec::new();
                for id in rows {
                    numbers.extend(want::part(c, &id?)?.number);
                }
                Ok(numbers)
            })
            .await
            .unwrap();
        numbers.sort_unstable();
        numbers.dedup();
        numbers
    }
}

#[tokio::test(start_paused = true)]
async fn asking_one_season_of_a_held_show_takes_that_season_alone() {
    let (h, title_id) = Harness::new().await;

    let added = h.ask_season_2("two").await;
    h.run_a_day(now()).await;

    let want_id = added["id"].as_str().unwrap();
    let got = h.call("want_get", json!({ "want_id": want_id })).await;
    let want = &got["want"];
    assert_eq!(want["matched"], true, "{want:#}");
    assert_eq!(want["progress"]["parts"], 1, "{want:#}");
    assert_eq!(want["progress"]["wants_better"], 0, "{want:#}");
    let title = h.title(&title_id).await;
    let files = title["media_files"].as_array().unwrap();
    assert_eq!(files.len(), 3, "{title:#}");
    for file in files {
        assert_eq!(file["wants_better"], false, "{file:#}");
    }
    assert_eq!(h.job_episodes().await, [4], "no Job covers a held episode");
    let queries = h.tracker.queries();
    assert!(!queries.is_empty(), "episode 4 is searched");
    only_episode_4(&queries);
}

/// #1921: a cancel leaves the held episodes `available`; asking again for one season still
/// takes that season alone.
#[tokio::test(start_paused = true)]
async fn asking_one_season_after_a_cancel_takes_that_season_alone() {
    let (h, _) = Harness::new().await;
    let added = h.ask_season_2("two").await;
    let want_id = added["id"].as_str().unwrap();
    h.run_a_day(now()).await;
    h.call("want_cancel", json!({ "want_id": want_id })).await;

    let again = h.ask_season_2("two").await;
    assert_eq!(again["id"], want_id, "{again:#}");
    h.run_a_day(now() + DAY).await;

    let got = h.call("want_get", json!({ "want_id": want_id })).await;
    let want = &got["want"];
    assert_eq!(want["state"], "missing", "{want:#}");
    assert_eq!(want["progress"]["parts"], 1, "{want:#}");
    assert_eq!(want["progress"]["wants_better"], 0, "{want:#}");
    assert_eq!(h.job_episodes().await, [4], "no Job covers a held episode");
    only_episode_4(&h.tracker.queries());
}

/// A pick is an ask: on a show with no Want, picking a Release for one held episode makes a
/// Want of its season.
#[tokio::test(start_paused = true)]
async fn picking_one_held_episode_asks_for_its_season_alone() {
    let (h, title_id) = Harness::new().await;
    let name = "Ember.Cove.S01E02.2160p.WEB-DL-GRP";
    h.tracker.find(vec![common::release_from("tracker", name)]);
    let input = json!({ "title_id": title_id, "season": 1, "episode": 2 });
    let listed = h.call("release_list", input).await;
    let row = (listed["releases"].as_array().unwrap().iter())
        .find(|row| row["name"] == name)
        .unwrap();
    assert_eq!(row["pickable"], true, "{listed:#}");
    let pick = json!({ "title_id": title_id, "release_name": name });
    h.call("want_search", pick).await;

    let title = h.title(&title_id).await;
    let want = &title["want"];
    assert_eq!(want["progress"]["parts"], 3, "{want:#}");
    assert_eq!(h.job_episodes().await, [2], "{title:#}");
}

#[tokio::test(start_paused = true)]
async fn asking_one_season_keeps_locked() {
    let (h, title_id) = Harness::new().await;
    let set = json!({ "title_id": title_id, "locked": true });
    h.call("title_set", set).await;

    h.ask_season_2("two").await;

    let title = h.title(&title_id).await;
    assert_eq!(title["title"]["locked"], true, "{title:#}");
    assert_eq!(title["title"]["profile_id"], "two", "{title:#}");
}

#[tokio::test(start_paused = true)]
async fn an_ask_naming_the_titles_own_profile_leaves_it_and_another_changes_it() {
    let (h, title_id) = Harness::new().await;
    h.ask_season_2("one").await;
    let title = h.title(&title_id).await;
    assert_eq!(title["title"]["profile_id"], "one", "{title:#}");

    let again = h.ask_season_2("one").await;
    assert_eq!(again["change"], Value::Null, "{again:#}");

    let other = h.ask_season_2("two").await;
    assert!(
        other["change"]
            .as_str()
            .unwrap()
            .contains("profile one → two"),
        "{other:#}"
    );
    let title = h.title(&title_id).await;
    assert_eq!(title["title"]["profile_id"], "two", "{title:#}");
}

impl Harness {
    /// What the Library reads of the held show: each episode's state on `title_get`, its
    /// first season's held count, and its `title_list` row's.
    async fn library(&self, title_id: &TitleId) -> (Vec<(u64, String)>, Value, Value) {
        let title = self.title(title_id).await;
        let seasons = title["seasons"].as_array().unwrap();
        let mut states: Vec<_> = (seasons.iter())
            .flat_map(|season| season["parts"].as_array().unwrap())
            .map(|part| {
                let number = part["number"].as_u64().unwrap();
                (number, part["state"].as_str().unwrap().to_owned())
            })
            .collect();
        states.sort();
        let first = (seasons.iter())
            .find(|season| season["season"] == 1)
            .unwrap();
        let listed = self.call("title_list", json!({})).await;
        let row = (listed["items"].as_array().unwrap().iter())
            .find(|item| item["title"]["id"] == title_id.as_str())
            .unwrap();
        (
            states,
            first["parts_available"].clone(),
            row["parts_available"].clone(),
        )
    }
}

/// #2014: asking one more season of a held show leaves its held episodes in the Library:
/// on `title_get`, in their season's count and on the `title_list` row, once asked, matched,
/// scanned and canceled. The ask searches the asked season alone.
#[tokio::test(start_paused = true)]
async fn asking_one_season_leaves_the_held_ones_in_the_library() {
    let (h, title_id) = Harness::new().await;
    let held = |fourth: &str| {
        let mut states: Vec<(u64, String)> = (1..=3).map(|n| (n, "available".into())).collect();
        states.push((4, fourth.into()));
        (states, json!(3), json!(3))
    };
    assert_eq!(
        h.library(&title_id).await,
        held("skipped"),
        "before the ask"
    );

    let added = h.ask_season_2("two").await;
    let want_id = added["id"].as_str().unwrap().to_owned();
    assert_eq!(h.library(&title_id).await, held("skipped"), "asked");
    h.run_a_day(now()).await;
    assert_eq!(h.library(&title_id).await, held("missing"), "matched");
    h.engine.scan_library().await.unwrap().unwrap();
    assert_eq!(h.library(&title_id).await, held("missing"), "scanned");
    let queries = h.tracker.queries();
    assert!(!queries.is_empty(), "episode 4 is searched");
    only_episode_4(&queries);

    h.call("want_cancel", json!({ "want_id": want_id })).await;
    assert_eq!(h.library(&title_id).await, held("skipped"), "canceled");
}

/// #1903: a held show whose Want is canceled serves no `want_state` on `title_get`,
/// `title_list` and the Title search; its Want still reads canceled.
#[tokio::test(start_paused = true)]
async fn a_held_show_whose_want_is_canceled_serves_no_want_state() {
    let (h, title_id) = Harness::new().await;
    let added = h.ask_season_2("two").await;
    h.call("want_cancel", json!({ "want_id": added["id"] }))
        .await;

    let title = h.title(&title_id).await;
    let listed = h.call("title_list", json!({})).await;
    let found = h
        .call(
            "title_search",
            json!({ "name": "Ember Cove", "local": true }),
        )
        .await;
    let states = |items: &Value, at: &str| -> Vec<Value> {
        let items = items.as_array().unwrap().iter();
        items
            .map(|item| item.pointer(at).cloned().unwrap())
            .collect()
    };
    assert_eq!(
        (
            &title["want_state"],
            states(&listed["items"], "/want_state"),
            states(&found["titles"], "/known/want_state"),
            &title["want"]["state"],
        ),
        (
            &Value::Null,
            vec![Value::Null],
            vec![Value::Null],
            &json!("canceled")
        ),
        "{title:#}"
    );
}

/// #2014: an Import whose source holds season 1 but monitors only season 2 asks for
/// season 2 alone, and the held three still read in the Library.
#[tokio::test(start_paused = true)]
async fn an_import_asking_one_season_leaves_the_held_ones_in_the_library() {
    let (h, title_id) = Harness::new().await;
    let season = |number, episodes: std::ops::RangeInclusive<u32>| SeasonMonitoring {
        number,
        monitored: number == 2,
        episodes: episodes
            .map(|episode| EpisodeMonitoring {
                number: episode,
                monitored: number == 2,
                has_file: number == 1,
            })
            .collect(),
    };
    let item = SourceItem {
        kind: Kind::Show,
        name: "Ember Cove".into(),
        year: Some(2024),
        ids: ExternalIds {
            tmdb_id: Some(TMDB),
            ..ExternalIds::default()
        },
        monitored: true,
        show: Some(ShowMonitoring {
            seasons: vec![season(1, 1..=3), season(2, 4..=4)],
            follow: false,
            ended: false,
        }),
        files: Vec::new(),
        tags: Vec::new(),
        root_folder: None,
        media_path_id: None,
        quality_profile: None,
    };
    let found: Vec<FoundFile> = (1..=3)
        .map(|number| FoundFile {
            media_path_id: MediaPathId::new("films"),
            path: LibraryPath::new(format!(
                "Ember Cove (2024)/Season 01/Ember.Cove.S01E0{number}.1080p.WEB-DL-GRP.mkv"
            )),
            bytes: 5,
            episodes: vec![PartNumber { season: 1, number }],
        })
        .collect();
    let brought = h
        .world
        .store
        .call(move |connection| {
            let transaction = connection.transaction()?;
            let profile_id = ProfileId::new("two");
            let brought =
                import_item(&transaction, &item, &found, &[], &profile_id, Some("local"))?;
            transaction.commit()?;
            Ok(brought)
        })
        .await
        .unwrap();
    assert_eq!(brought.counts.wants_added, 1, "{brought:?}");
    h.run_a_day(now()).await;

    let title = h.title(&title_id).await;
    assert_eq!(title["want"]["progress"]["parts"], 1, "{title:#}");
    let mut held: Vec<(u64, String)> = (1..=3).map(|n| (n, "available".into())).collect();
    held.push((4, "missing".into()));
    assert_eq!(h.library(&title_id).await, (held, json!(3), json!(3)));
    let queries = h.tracker.queries();
    assert!(!queries.is_empty(), "episode 4 is searched");
    only_episode_4(&queries);
}

/// The first search asked for episode 4, then its season when nothing was found (#2784).
/// Later ones ask the season again only once it was not asked lately (#2787).
fn only_episode_4(queries: &[SearchQuery]) {
    let asked: Vec<_> = (queries.iter()).map(|q| (q.season, q.number)).collect();
    let (episode, season) = ((Some(2), Some(4)), (Some(2), None));
    assert_eq!(asked.get(..2), Some(&[episode, season][..]), "{asked:?}");
    let pairs_ok = asked
        .windows(2)
        .all(|pair| pair[1] == episode || pair == [episode, season]);
    assert!(pairs_ok, "{asked:?}");
}

/// A show asked for its new episodes only, then found on disk by a scan: its files are in the
/// Library and outside the Want, so nothing judges or replaces them, and its season is not wanted.
#[tokio::test(start_paused = true)]
async fn a_scan_that_finds_a_season_not_asked_for_leaves_it_out_of_the_want() {
    let h = Harness::with_nothing_on_disk();
    let ask = json!({
        "kind": "show",
        "name": "Ember Cove",
        "year": 2024,
        "ids": { "tmdb_id": TMDB },
        "scope": { "selection": { "seasons": [] }, "future": true },
        "profile_id": "two",
    });
    h.call("want_add", ask).await;
    h.run_a_day(now()).await;
    h.scan_season_1().await;
    h.run_a_day(now() + DAY).await;

    let title_id = h.title_id().await;
    let title = h.title(&title_id).await;
    assert_eq!(title["parts_available"], 3, "{title:#}");
    assert_eq!(title["want"]["progress"]["parts"], 0, "{title:#}");
    for file in title["media_files"].as_array().unwrap() {
        assert_eq!(file["wants_better"], false, "{file:#}");
    }
    for season in title["seasons"].as_array().unwrap() {
        assert_eq!(season["wanted"], false, "{season:#}");
    }
    assert!(h.job_episodes().await.is_empty(), "{title:#}");
    assert!(h.tracker.queries().is_empty(), "nothing is searched");
}
