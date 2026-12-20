//! BEHAVIORS.md 1.4 (#1898): asking for one episode of a show a scan found takes that one
//! episode. The held ones are not counted, judged or searched, the Title's Locked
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

mod common;

use std::sync::Arc;

use bowerbird_compare::import::{
    EpisodeMonitoring, FoundFile, Mapped, SeasonMonitoring, ShowMonitoring, SourceItem, Upgrades,
    import_item,
};
use bowerbird_core::fake::{FakeFeed, FakeMetadataSource};
use bowerbird_core::id::{MediaPathId, PartId, ProfileId, TitleId, UserId};
use bowerbird_core::plugin::{SearchQuery, ShowStatus};
use bowerbird_core::{CallContext, Caller, ExternalIds, Kind, LibraryPath, PartNumber};
use bowerbird_engine::{Engine, Plugins};
use bowerbird_rules::Profiles;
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
            "choose_after": "0s",
        },
        "one": { "levels": [{ "resolution": "1080p" }], "choose_after": "0s" },
    }))
}

struct Harness {
    world: World,
    tracker: Arc<FakeFeed>,
    engine: Engine,
}

impl Harness {
    /// Ember Cove, four episodes out, the first three on disk at 1080p, found by a scan and
    /// matched as the worker matches it. No Profile.
    async fn new() -> (Self, TitleId) {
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
                (1, 4, "2024-01-22"),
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
        let h = Self {
            world,
            tracker,
            engine,
        };
        for number in 1..=3 {
            let relative = format!(
                "Ember Cove (2024)/Season 01/Ember.Cove.S01E0{number}.1080p.WEB-DL-GRP.mkv"
            );
            let path = h.world.path("films").join(relative);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, b"video").unwrap();
        }
        let scanned = h.engine.scan_library().await.unwrap().unwrap();
        let films = &scanned.media_paths[&MediaPathId::new("films")];
        assert_eq!(films.adopted, 3, "{scanned:#?}");
        h.engine.match_adopted_at(now()).await.unwrap();
        let title_id = h
            .world
            .store
            .call(|c| {
                let ids = ExternalIds {
                    tmdb_id: Some(TMDB),
                    ..ExternalIds::default()
                };
                Ok(want::find(c, Kind::Show, "-", None, &ids)?.unwrap().id)
            })
            .await
            .unwrap();
        (h, title_id)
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

    /// `want_add` for episode 4 alone, under `profile`.
    async fn ask_episode_4(&self, profile: &str) -> Value {
        let ask = json!({
            "kind": "show",
            "name": "Ember Cove",
            "year": 2024,
            "ids": { "tmdb_id": TMDB },
            "scope": {
                "selection": { "seasons": [], "parts": [{ "season": 1, "number": 4 }] },
                "future": false,
            },
            "profile_id": profile,
        });
        self.call("want_add", ask).await
    }

    /// The worker for a day from `start`, at the backlog search's spacing.
    async fn run_a_day(&self, start: i64) {
        for at in (0..DAY).step_by(15 * 60) {
            self.engine.pace_at(start + at).await;
            self.engine.tick_at(start + at).await.unwrap();
        }
        self.engine.search_missing(start + DAY, true).await.unwrap();
        self.engine.tick_at(start + DAY).await.unwrap();
    }

    async fn title(&self, title_id: &TitleId) -> Value {
        let input = json!({ "title_id": title_id, "held_or_wanted": true });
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

/// Mutations: `ask_in` not fitting the Title's Parts to the new Want's Scope (the answer
/// counts the held episodes); `judged` judging a skipped Part's file (`title_get` says it
/// wants better).
#[tokio::test(start_paused = true)]
async fn asking_one_episode_of_a_held_show_takes_that_episode_alone() {
    let (h, title_id) = Harness::new().await;

    let added = h.ask_episode_4("two").await;
    assert_eq!(added["progress"]["parts"], 1, "before its match: {added:#}");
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

/// #1921: a cancel leaves the held episodes `available`; asking again for one episode still
/// takes that episode alone. Mutation: `set_scope` keeping `Moves::Unskip` on a canceled
/// Want (the Want counts four Parts).
#[tokio::test(start_paused = true)]
async fn asking_one_episode_after_a_cancel_takes_that_episode_alone() {
    let (h, _) = Harness::new().await;
    let added = h.ask_episode_4("two").await;
    let want_id = added["id"].as_str().unwrap();
    h.run_a_day(now()).await;
    h.call("want_cancel", json!({ "want_id": want_id })).await;

    let again = h.ask_episode_4("two").await;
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
/// Want of that episode alone. Mutation: `ask_pick` fitting a new Want with
/// `Moves::Unskip` (the Want counts three Parts).
#[tokio::test(start_paused = true)]
async fn picking_one_held_episode_asks_for_that_episode_alone() {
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
    assert_eq!(want["progress"]["parts"], 1, "{want:#}");
    assert_eq!(h.job_episodes().await, [2], "{title:#}");
}

/// Mutation: `ask_in` clearing `locked` again.
#[tokio::test(start_paused = true)]
async fn asking_one_episode_keeps_locked() {
    let (h, title_id) = Harness::new().await;
    let set = json!({ "title_id": title_id, "locked": true });
    h.call("title_set", set).await;

    h.ask_episode_4("two").await;

    let title = h.title(&title_id).await;
    assert_eq!(title["title"]["locked"], true, "{title:#}");
    assert_eq!(title["title"]["profile_id"], "two", "{title:#}");
}

/// Mutations: `ask_in` not setting the Profile asked (the first check); `want_add` on a Title
/// with a Want never changing its Profile (the last).
#[tokio::test(start_paused = true)]
async fn an_ask_naming_the_titles_own_profile_leaves_it_and_another_changes_it() {
    let (h, title_id) = Harness::new().await;
    h.ask_episode_4("one").await;
    let title = h.title(&title_id).await;
    assert_eq!(title["title"]["profile_id"], "one", "{title:#}");

    let again = h.ask_episode_4("one").await;
    assert_eq!(again["change"], Value::Null, "{again:#}");

    let other = h.ask_episode_4("two").await;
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
    /// season's held count, and its `title_list` row's.
    async fn library(&self, title_id: &TitleId) -> (Vec<(u64, String)>, Value, Value) {
        let title = self.title(title_id).await;
        let season = &title["seasons"][0];
        let states = (season["parts"].as_array().unwrap().iter())
            .map(|part| {
                let number = part["number"].as_u64().unwrap();
                (number, part["state"].as_str().unwrap().to_owned())
            })
            .collect();
        let listed = self.call("title_list", json!({})).await;
        let row = (listed["items"].as_array().unwrap().iter())
            .find(|item| item["title"]["id"] == title_id.as_str())
            .unwrap();
        (
            states,
            season["parts_available"].clone(),
            row["parts_available"].clone(),
        )
    }
}

/// #2014: asking one more episode of a held show leaves its held episodes in the Library:
/// on `title_get`, in their season's count and on the `title_list` row, once asked, matched,
/// scanned and canceled. The ask searches the asked episode alone. Mutation: `held_state`
/// keeping a `skipped` Part's state (the held episodes read `skipped`, the counts 0).
#[tokio::test(start_paused = true)]
async fn asking_one_episode_leaves_the_held_ones_in_the_library() {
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

    let added = h.ask_episode_4("two").await;
    let want_id = added["id"].as_str().unwrap().to_owned();
    assert_eq!(h.library(&title_id).await, held("missing"), "asked");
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
/// `title_list` and the Title search; its Want still reads canceled. Mutation:
/// `WantState::of_title` keeping a canceled state.
#[tokio::test(start_paused = true)]
async fn a_held_show_whose_want_is_canceled_serves_no_want_state() {
    let (h, title_id) = Harness::new().await;
    let added = h.ask_episode_4("two").await;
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

/// #2014: an Import whose source holds the first three episodes but monitors only the
/// fourth asks for the fourth alone, and the held three still read in the Library.
/// Mutation: `held_state` keeping a `skipped` Part's state.
#[tokio::test(start_paused = true)]
async fn an_import_asking_one_episode_leaves_the_held_ones_in_the_library() {
    let (h, title_id) = Harness::new().await;
    let episode = |number| EpisodeMonitoring {
        number,
        monitored: number == 4,
        has_file: number < 4,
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
            seasons: vec![SeasonMonitoring {
                number: 1,
                monitored: true,
                episodes: (1..=4).map(episode).collect(),
            }],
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
            let mapped = Mapped {
                profile_id: &ProfileId::new("two"),
                upgrades: Upgrades::On,
            };
            let brought = import_item(&transaction, &item, &found, &[], mapped, Some("local"))?;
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
    let (episode, season) = ((Some(1), Some(4)), (Some(1), None));
    assert_eq!(asked.get(..2), Some(&[episode, season][..]), "{asked:?}");
    let pairs_ok = asked
        .windows(2)
        .all(|pair| pair[1] == episode || pair == [episode, season]);
    assert!(pairs_ok, "{asked:?}");
}
