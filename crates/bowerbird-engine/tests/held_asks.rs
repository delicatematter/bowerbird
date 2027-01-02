//! BEHAVIORS.md 1.4: asking for one season of a show a scan found takes that one
//! season. The held ones are not counted, judged or searched, the Title's Locked
//! stays, and its Profile changes only when the ask names another. Real scan over a temp
//! folder.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]
#![allow(
    clippy::disallowed_methods,
    reason = "tests lay out their own library files"
)]

use crate::common;

use std::ops::Deref;
use std::sync::Arc;

use bowerbird_compare::import::{
    EpisodeMonitoring, FoundFile, SeasonMonitoring, ShowMonitoring, SourceItem, import_item,
};
use bowerbird_core::fake::{FakeFeed, FakeMetadataSource};
use bowerbird_core::id::{MediaPathId, PartId, ProfileId, TitleId};
use bowerbird_core::plugin::{SearchQuery, ShowStatus};
use bowerbird_core::{ExternalIds, Kind, LibraryPath, PartNumber};
use bowerbird_titles::want;
use common::{DAY, Rig, World, levels, now};
use serde_json::{Value, json};

const TMDB: u64 = 9_101;

struct Harness {
    rig: Rig,
    tracker: Arc<FakeFeed>,
}

impl Deref for Harness {
    type Target = Rig;

    fn deref(&self) -> &Rig {
        &self.rig
    }
}

impl Harness {
    /// Ember Cove, season 1 of three episodes on disk at 1080p and S02E04 out, found by a scan and
    /// matched as the worker matches it. No Profile.
    async fn new() -> (Self, TitleId) {
        let h = Self::with_nothing_on_disk();
        h.scan_season_1().await;
        h.engine.look_up_at(now()).await.unwrap();
        let title_id = h.title_id().await;
        (h, title_id)
    }

    /// A held 1080p file wants better under `two`; `one` is met by it.
    fn with_nothing_on_disk() -> Self {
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
        let profiles = json!({ "two": levels(&["2160p", "1080p"]), "one": levels(&["1080p"]) });
        let rig = Rig::with(World::new(), profiles, |plugins| {
            plugins.metadata_source = Arc::new(FakeMetadataSource {
                titles: vec![metadata],
            });
            plugins.indexers = common::indexers(vec![("tracker", tracker.clone())]);
        });
        Self { rig, tracker }
    }

    async fn scan_season_1(&self) {
        for number in 1..=3 {
            let relative = format!(
                "Ember Cove (2024)/Season 01/Ember.Cove.S01E0{number}.1080p.WEB-DL-GRP.mkv"
            );
            let path = self.path("films").join(relative);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, b"video").unwrap();
        }
        let scanned = self.engine.scan_library().await.unwrap().unwrap();
        let films = &scanned.media_paths[&MediaPathId::new("films")];
        assert_eq!(films.adopted, 3, "{scanned:#?}");
    }

    async fn title_id(&self) -> TitleId {
        self.store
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

    /// The Title search of the Library, which never asks the source.
    async fn found(&self) -> Value {
        let mut registry = self.registry();
        bowerbird_metadata::register(
            &mut registry,
            &self.world.plugins().metadata_source,
            &self.store,
            &self.bus,
            &self.live_library,
            &bowerbird_http::cache::Caches::new(self.path("cache")),
            &bowerbird_titles::testing::served(),
            self.mode,
            &bowerbird_titles::testing::no_refresh_queue(),
        )
        .unwrap();
        let input = json!({ "name": "Ember Cove", "local": true });
        common::call(&registry, "metadata_search", input).await
    }

    /// `title_create` for season 2, episode 4 alone, under `profile`.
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
        self.call("title_create", ask).await
    }

    /// The worker for a day from `start`.
    async fn run_a_day(&self, start: i64) {
        for at in (0..DAY).step_by(common::LOOK) {
            self.pace(start + at).await;
        }
        self.engine.tick_at(start + DAY).await.unwrap();
    }

    async fn title(&self, title_id: &TitleId) -> Value {
        let input = json!({ "title_id": title_id, "seasons": [1, 2] });
        self.call("title_read", input).await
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
    /// What the Library reads of the held show: each episode's state on `title_read`, its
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
/// [`Harness::library`] with season 1's three held and S02E04 in the state `fourth`.
fn held(fourth: &str) -> (Vec<(u64, String)>, Value, Value) {
    let mut states: Vec<(u64, String)> = (1..=3).map(|n| (n, "available".into())).collect();
    states.push((4, fourth.into()));
    (states, json!(3), json!(3))
}

/// The first search asked for episode 4, then its season when nothing was found.
/// Later ones ask the season again only once it was not asked lately.
fn only_episode_4(queries: &[SearchQuery]) {
    let asked: Vec<_> = (queries.iter()).map(|q| (q.season, q.number)).collect();
    let (episode, season) = ((Some(2), Some(4)), (Some(2), None));
    assert_eq!(asked.get(..2), Some(&[episode, season][..]), "{asked:?}");
    let pairs_ok = asked
        .windows(2)
        .all(|pair| pair[1] == episode || pair == [episode, season]);
    assert!(pairs_ok, "{asked:?}");
}

/// Asking one season of a held show takes that season alone: the held ones are not counted,
/// judged or searched, and stay in the Library, on `title_read`, in their season's count and on
/// the `title_list` row, once asked, matched, scanned and canceled. A canceled one
/// serves no `want_state`, though its Want reads canceled. The cancel leaves the held
/// episodes `available`, and asking again still takes that season alone.
#[tokio::test(start_paused = true)]
async fn asking_one_season_of_a_held_show_takes_that_season_alone() {
    let (h, title_id) = Harness::new().await;
    assert_eq!(h.library(&title_id).await, held("skipped"), "not asked");

    let added = h.ask_season_2("two").await;
    let want_id = added["id"].as_str().unwrap();
    assert_eq!(h.library(&title_id).await, held("skipped"), "asked");
    h.run_a_day(now()).await;
    assert_eq!(h.library(&title_id).await, held("missing"), "matched");
    let season_2_alone = async |step: &str| {
        let got = h.call("title_read", json!({ "want_id": want_id })).await;
        let want = &got["want"];
        assert_eq!(want["matched"], true, "{step}: {want:#}");
        assert_eq!(want["state"], "missing", "{step}: {want:#}");
        assert_eq!(want["progress"]["parts"], 1, "{step}: {want:#}");
        assert_eq!(want["progress"]["wants_better"], 0, "{step}: {want:#}");
        let title = h.title(&title_id).await;
        let files = title["media_files"].as_array().unwrap();
        assert_eq!(files.len(), 3, "{step}: {title:#}");
        for file in files {
            assert_eq!(file["wants_better"], false, "{step}: {file:#}");
        }
        let covered = h.job_episodes().await;
        assert_eq!(covered, [4], "{step}: no job covers a held episode");
        only_episode_4(&h.tracker.queries());
    };
    season_2_alone("matched").await;

    h.engine.scan_library().await.unwrap().unwrap();
    assert_eq!(h.library(&title_id).await, held("missing"), "scanned");

    h.call("title_cancel", json!({ "title_id": title_id }))
        .await;
    assert_eq!(h.library(&title_id).await, held("skipped"), "canceled");
    let title = h.title(&title_id).await;
    let listed = h.call("title_list", json!({})).await;
    let found = h.found().await;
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
        "canceled: {title:#}"
    );

    let again = h.ask_season_2("two").await;
    assert_eq!(again["id"], want_id, "asked again: {again:#}");
    h.run_a_day(now() + DAY).await;
    season_2_alone("asked again").await;
}

/// A pick is an ask: on a show with no Want, picking a Release for one held episode makes a
/// Want of its season.
#[tokio::test(start_paused = true)]
async fn picking_one_held_episode_asks_for_its_season_alone() {
    let (h, title_id) = Harness::new().await;
    let name = "Ember.Cove.S01E02.2160p.WEB-DL-GRP";
    h.tracker.find(vec![common::release_from("tracker", name)]);
    let input = json!({ "title_id": title_id, "season": 1, "episode": 2 });
    let listed = h.call("title_list_releases", input).await;
    let row = (listed["releases"].as_array().unwrap().iter())
        .find(|row| row["name"] == name)
        .unwrap();
    assert_eq!(row["pickable"], true, "{listed:#}");
    let pick = json!({ "title_id": title_id, "release_name": name });
    h.call("title_set_pick", pick).await;

    let title = h.title(&title_id).await;
    let want = &title["want"];
    assert_eq!(want["progress"]["parts"], 3, "{want:#}");
    assert_eq!(h.job_episodes().await, [2], "{title:#}");
}

/// An ask that names the Profile a show has leaves it, one that names another changes it, and
/// neither unlocks the show.
#[tokio::test(start_paused = true)]
async fn an_ask_changes_the_profile_only_when_it_names_another_and_keeps_locked() {
    let (h, title_id) = Harness::new().await;
    let set = json!({ "title_id": title_id, "locked": true });
    h.call("title_update", set).await;
    // The first ask makes the Want.
    h.ask_season_2("one").await;
    for (profile, change) in [("one", None), ("two", Some("profile one → two"))] {
        let title = h.title(&title_id).await;
        assert_eq!(title["title"]["profile_id"], "one", "{title:#}");
        let asked = h.ask_season_2(profile).await;
        let said = asked["change"].as_str();
        match change {
            None => assert_eq!(said, None, "{profile} again: {asked:#}"),
            Some(change) => assert!(said.unwrap().contains(change), "{asked:#}"),
        }
        let title = h.title(&title_id).await;
        assert_eq!(title["title"]["profile_id"], profile, "{title:#}");
        assert_eq!(title["title"]["locked"], true, "{profile}: {title:#}");
    }
}

/// An Import whose source holds season 1 but monitors only season 2 asks for
/// season 2 alone, and the held three still read in the Library. The Import searches nothing:
/// the missing episode is searched for once asked, or at once when Shadow takes the show over.
#[tokio::test(start_paused = true)]
async fn an_import_asking_one_season_leaves_the_held_ones_in_the_library() {
    // Whether Shadow takes it over, and whether new episodes are asked for too: a new Want then
    // takes the match of the scan's show, and else waits for one of its own.
    for (taken_over, follow) in [(false, false), (true, false), (true, true)] {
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
                follow,
                ended: false,
            }),
            files: Vec::new(),
            tags: Vec::new(),
            root_folder: None,
            folder: None,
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
                read: Some(bowerbird_library::FileRead::unread()),
                imported_at: None,
                told: Default::default(),
                tracker: None,
            })
            .collect();
        let brought = h
            .store
            .call(move |connection| {
                let transaction = connection.transaction()?;
                let profile_id = ProfileId::new("two");
                let brought =
                    import_item(&transaction, &item, &found, &[], &profile_id, Some("local"))?;
                if taken_over {
                    want::ask_imported(&transaction, brought.want_added.as_ref().unwrap())?;
                }
                transaction.commit()?;
                Ok(brought)
            })
            .await
            .unwrap();
        assert_eq!(brought.counts.wants_added, 1, "{brought:?}");
        h.run_a_day(now()).await;
        if !taken_over {
            h.run_a_day(now() + DAY).await;
            assert_eq!(h.tracker.searches(), 0, "the import starts none");
            h.call("title_search", json!({ "title_id": title_id }))
                .await;
            h.run_a_day(now() + 2 * DAY).await;
        }

        let title = h.title(&title_id).await;
        assert_eq!(title["want"]["progress"]["parts"], 1, "{title:#}");
        assert_eq!(h.library(&title_id).await, held("missing"));
        only_episode_4(&h.tracker.queries());
    }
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
    h.call("title_create", ask).await;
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
