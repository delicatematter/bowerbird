//! When a missing Part gets its first search (BEHAVIORS.md 3.2): at once when a person asked for
//! it, a start spacing apart when it came out by itself.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

use std::sync::Arc;

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::plugin::{PartMetadata, ShowStatus, TitleMetadata};
use bowerbird_core::{ExternalIds, Kind, date};
use bowerbird_engine::EngineSettings;
use serde_json::{Value, json};

use crate::common::{self, ChangingSource, DAY, Rig, World, hd, now};

const SPACING: i64 = 60;

type Asked = (String, Option<u32>);

struct Harness {
    rig: Rig,
    source: Arc<ChangingSource>,
    tracker: Arc<FakeFeed>,
}

impl Harness {
    /// The source knows three films and `shows`.
    fn new(shows: Vec<TitleMetadata>) -> Self {
        let source = Arc::new(ChangingSource::default());
        for (name, tmdb) in [("Gun Crazy", 1), ("Kiss Me Deadly", 2), ("Laura", 3)] {
            source.set(TitleMetadata {
                ids: ExternalIds {
                    tmdb_id: Some(tmdb),
                    ..ExternalIds::default()
                },
                parts: vec![PartMetadata::default()],
                ..TitleMetadata::new(Kind::Film, name, Some(1950))
            });
        }
        for show in shows {
            source.set(show);
        }
        let world = World::with_media_paths(|dir| {
            vec![("films", dir.join("films")), ("shows", dir.join("shows"))]
        });
        let settings = EngineSettings {
            start_spacing_seconds: SPACING.unsigned_abs(),
            ..world.settings()
        };
        let tracker = FakeFeed::new(true);
        let rig = Rig::with_settings(world, settings, hd(), |plugins| {
            plugins.metadata_source = source.clone();
            plugins.indexers = common::indexers(vec![("tracker", tracker.clone())]);
        });
        Self {
            rig,
            source,
            tracker,
        }
    }

    async fn ask(&self, input: Value) -> Value {
        let mut input = input;
        input["profile_id"] = json!("hd");
        self.rig.call("title_create", input).await
    }

    async fn ask_film(&self, name: &str) {
        self.ask(json!({ "kind": "film", "name": name, "year": 1950 }))
            .await;
    }

    /// What the Tracker was asked in one round of the worker at `at`.
    async fn searched_at(&self, at: i64) -> Vec<Asked> {
        let before = self.tracker.searches();
        self.rig.pace(at).await;
        let mut asked: Vec<Asked> = (self.tracker.queries().into_iter().skip(before))
            .map(|query| (query.name, query.season))
            .collect();
        asked.sort();
        asked
    }

    /// The seconds from `at` until each Want's next search, soonest first.
    async fn foreseen(&self, at: i64) -> Vec<i64> {
        let foreseen = (self.rig.engine.search_at_of())().await.unwrap().at;
        let mut starts: Vec<i64> = (foreseen.values())
            .map(|start| date::seconds(start).unwrap() - at)
            .collect();
        starts.sort_unstable();
        starts
    }
}

fn film(name: &str) -> Asked {
    (name.to_owned(), None)
}

fn season(name: &str, season: u32) -> Asked {
    (name.to_owned(), Some(season))
}

/// Two episodes in each of `seasons`, long out.
fn show(name: &str, tmdb: u64, seasons: &[u32]) -> TitleMetadata {
    let episodes: Vec<_> = (seasons.iter())
        .flat_map(|&season| [(season, 1, "2024-01-01"), (season, 2, "2024-01-08")])
        .collect();
    common::show(name, tmdb, ShowStatus::Continuing, &episodes)
}

/// Three films and a show's two seasons, asked for in a row, are all searched in the next round,
/// and so is a season asked for right after.
#[tokio::test(start_paused = true)]
async fn what_a_person_asks_for_is_searched_at_once() {
    let h = Harness::new(vec![show("Fawlty Towers", 10, &[1, 2, 3])]);
    for name in ["Gun Crazy", "Kiss Me Deadly", "Laura"] {
        h.ask_film(name).await;
    }
    let seasons = |seasons: &[u32]| {
        json!({ "kind": "show", "name": "Fawlty Towers", "year": 2024,
            "scope": { "selection": { "seasons": seasons }, "future": false } })
    };
    h.ask(seasons(&[1, 2])).await;
    let at = now();
    h.rig.engine.look_up_at(at).await.unwrap();
    let foreseen = h.foreseen(at).await;
    assert_eq!(foreseen.len(), 4, "{foreseen:?}");
    assert!(foreseen.iter().all(|wait| *wait < SPACING), "{foreseen:?}");
    let all = [
        season("Fawlty Towers", 1),
        season("Fawlty Towers", 2),
        film("Gun Crazy"),
        film("Kiss Me Deadly"),
        film("Laura"),
    ];
    assert_eq!(h.searched_at(at).await, all);

    h.ask(seasons(&[3])).await;
    assert_eq!(h.searched_at(at + 1).await, [season("Fawlty Towers", 3)]);
    assert_eq!(h.searched_at(at + 2 * SPACING).await, [], "each once");
}

/// Three shows get a new season by themselves on one day: one search a spacing. A film asked for
/// just before or meanwhile is searched at once and takes no turn of theirs.
#[tokio::test(start_paused = true)]
async fn new_episodes_nobody_asked_for_are_searched_a_minute_apart() {
    let names = ["Copper Street", "Ember Bay", "Slow River"];
    let shows = |seasons: &[u32]| -> Vec<TitleMetadata> {
        (names.iter().zip(10..))
            .map(|(name, tmdb)| show(name, tmdb, seasons))
            .collect()
    };
    let h = Harness::new(shows(&[1]));
    for name in names {
        h.ask(json!({ "kind": "show", "name": name, "year": 2024 }))
            .await;
    }
    let at = now();
    assert_eq!(h.searched_at(at).await, names.map(|name| season(name, 1)));

    for show in shows(&[1, 2]) {
        h.source.set(show);
    }
    let at = at + 2 * DAY;
    h.ask_film("Gun Crazy").await;
    assert_eq!(h.searched_at(at).await, [film("Gun Crazy")]);
    assert_eq!(h.rig.engine.refresh_titles_since(at).await.unwrap(), 3);
    for _ in names {
        h.rig.engine.work_background_at(at).await.unwrap();
    }
    let mut searched = h.searched_at(at).await;
    assert_eq!(searched.len(), 1, "{searched:?}");

    h.ask_film("Laura").await;
    assert_eq!(h.searched_at(at + 1).await, [film("Laura")]);
    for (wait, count) in [(SPACING - 1, 0), (SPACING, 1), (2 * SPACING, 1)] {
        let more = h.searched_at(at + wait).await;
        assert_eq!(more.len(), count, "{wait} s on: {more:?}");
        searched.extend(more);
    }
    searched.sort();
    assert_eq!(searched, names.map(|name| season(name, 2)));
}

/// A Feed brings a film asked for before its own search. Canceled, nothing takes the Download's
/// place, that search included (BEHAVIORS.md 5.15).
#[tokio::test(start_paused = true)]
async fn a_canceled_download_a_feed_brought_first_starts_no_search() {
    let h = Harness::new(Vec::new());
    let at = now();
    h.rig.engine.follow(at).await;
    h.ask_film("Laura").await;
    h.rig.engine.look_up_at(at).await.unwrap();
    let found = common::release_from("tracker", "Laura.1950.1080p.WEB-DL-GROUP");
    h.tracker.publish([found]);
    let at = at + 15 * SPACING;
    h.rig.engine.follow(at).await;
    h.rig.engine.tick_at(at).await.unwrap();
    assert_eq!(h.rig.taken().len(), 1, "the feed's");

    let jobs = h.rig.call("job_list", json!({})).await;
    let job_id = &jobs["items"][0]["id"];
    let canceled = json!({ "job_id": job_id });
    h.rig.call("title_cancel_download", canceled).await;
    for round in 1..=4 {
        assert_eq!(h.searched_at(at + round * SPACING).await, []);
    }
    let jobs = h.rig.call("job_list", json!({})).await;
    assert_eq!(jobs["items"][0]["state"], "failed", "{jobs:#}");
}
