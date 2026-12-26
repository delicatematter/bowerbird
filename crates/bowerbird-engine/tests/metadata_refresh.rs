//! BEHAVIORS.md 6.3 and 6.15: a `metadata_refresh` run queues each filled Title whose stored
//! metadata is too old for its release date, or every one with a Run now, and the worker looks
//! them up at its own pace, so a library never bursts.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

use crate::common;

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Deref;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bowerbird_core::id::TitleId;
use bowerbird_core::plugin::{
    MetadataSource, PartMetadata, Rating, ReleaseDates, ShowStatus, TitleMetadata, TitleQuery,
};
use bowerbird_core::{
    ErrorKind, ExternalIds, FileNumbering, Kind, OperationError, PartNumber, PartState, Scope, date,
};
use bowerbird_engine::EngineSettings;
use bowerbird_wants::want::{self, NewWant};
use common::{ChangingSource, DAY, Rig, World, now};
use futures::FutureExt as _;
use futures::future::{self, BoxFuture};
use serde_json::json;

const HOUR: i64 = 3600;

/// Films by TMDB id, each looked up as last set; the ids in `down` fail, and those in `held` are
/// held back with that Retry-After. Counts lookups.
#[derive(Default)]
struct Films {
    titles: Mutex<BTreeMap<u64, TitleMetadata>>,
    down: Mutex<BTreeSet<u64>>,
    held: Mutex<BTreeMap<u64, Option<Duration>>>,
    lookups: Mutex<BTreeMap<u64, u32>>,
}

impl Films {
    fn set(&self, metadata: TitleMetadata) {
        let id = metadata.ids.tmdb_id.unwrap();
        self.titles.lock().unwrap().insert(id, metadata);
    }

    fn lookups(&self, tmdb: u64) -> u32 {
        let lookups = self.lookups.lock().unwrap();
        lookups.get(&tmdb).copied().unwrap_or(0)
    }

    fn total(&self) -> u32 {
        self.lookups.lock().unwrap().values().sum()
    }
}

impl MetadataSource for Films {
    fn search<'a>(
        &'a self,
        _query: &'a TitleQuery,
    ) -> BoxFuture<'a, Result<Vec<TitleMetadata>, OperationError>> {
        future::ready(Ok(Vec::new())).boxed()
    }

    fn lookup<'a>(
        &'a self,
        _kind: Kind,
        ids: &'a ExternalIds,
    ) -> BoxFuture<'a, Result<TitleMetadata, OperationError>> {
        let id = ids.tmdb_id.unwrap();
        *self.lookups.lock().unwrap().entry(id).or_default() += 1;
        let answer = if self.down.lock().unwrap().contains(&id) {
            Err(OperationError::new(ErrorKind::Unavailable, "down"))
        } else if let Some(wait) = self.held.lock().unwrap().get(&id) {
            let mut held = OperationError::new(ErrorKind::Forbidden, "not asked").held_back();
            held.retry_after = *wait;
            Err(held)
        } else {
            Ok(self.titles.lock().unwrap().get(&id).cloned().unwrap())
        };
        future::ready(answer).boxed()
    }

    fn requests_sent(&self) -> u64 {
        0
    }
}

/// A film out since 2000, so due once its facts are 180 days old.
fn film(name: &str, tmdb: u64) -> TitleMetadata {
    TitleMetadata {
        ids: ExternalIds {
            tmdb_id: Some(tmdb),
            ..ExternalIds::default()
        },
        parts: vec![PartMetadata {
            release_dates: ReleaseDates {
                digital: Some("2000-01-01".into()),
                ..ReleaseDates::default()
            },
            ..PartMetadata::default()
        }],
        ..TitleMetadata::new(Kind::Film, name, Some(2000))
    }
}

/// `count` films, each called `name` and its number, their TMDB ids from `first` on.
fn films(name: &str, first: u64, count: u64) -> Vec<TitleMetadata> {
    (0..count)
        .map(|n| film(&format!("{name} {n}"), first + n))
        .collect()
}

struct Library {
    rig: Rig,
    source: Arc<Films>,
}

impl Deref for Library {
    type Target = Rig;

    fn deref(&self) -> &Rig {
        &self.rig
    }
}

impl Library {
    /// `films` wanted and matched, each filled `age` seconds before `at`.
    async fn new(films: &[TitleMetadata], at: i64, age: i64) -> (Self, Vec<TitleId>) {
        let world = World::new();
        let source = Arc::new(Films::default());
        let mut ids = Vec::new();
        for metadata in films {
            source.set(metadata.clone());
            let id = wanted_film(&world, metadata).await;
            filled_at(&world, &id, at - age).await;
            ids.push(id);
        }
        let rig = Rig::with(world, json!({}), |plugins| {
            plugins.metadata_source = source.clone();
        });
        (Self { rig, source }, ids)
    }

    async fn title(&self, id: &TitleId) -> bowerbird_core::Title {
        let id = id.clone();
        self.store.call(move |c| want::title(c, &id)).await.unwrap()
    }
}

/// The `metadata_refresh` run at `at`, and the worker's pace then.
async fn run(rig: &Rig, at: i64) {
    rig.engine.refresh_titles_since(at, false).await.unwrap();
    rig.engine.pace_at(at).await;
}

async fn wanted_film(world: &World, metadata: &TitleMetadata) -> TitleId {
    let (bus, metadata) = (world.bus.clone(), metadata.clone());
    world
        .store
        .call(move |c| {
            let new = NewWant {
                kind: Kind::Film,
                name: metadata.name.clone(),
                year: metadata.year,
                ids: metadata.ids.clone(),
                scope: Scope::default(),
                profile_id: bowerbird_core::id::ProfileId::new("any"),
            };
            let want = want::add(c, &bus, new, "local")?;
            let matched = want::match_title(
                c,
                &bus,
                &want.id,
                &metadata,
                None,
                &date::today(),
                date::now_seconds(),
                &want::adopts_nothing(),
                None,
            )?;
            Ok(matched.title.id)
        })
        .await
        .unwrap()
}

async fn filled_at(world: &World, id: &TitleId, at: i64) {
    let (id, at) = (id.clone(), date::timestamp(at));
    world
        .store
        .call(move |c| {
            c.execute(
                "UPDATE title SET body = json_set(body, '$.metadata_at', ?2) WHERE id = ?1",
                (&id, &at),
            )?;
            Ok(())
        })
        .await
        .unwrap();
}

/// Sets the stored Tags as an older build and a person left them.
async fn tagged(world: &World, id: &TitleId, tags: serde_json::Value) {
    let (id, tags) = (id.clone(), tags.to_string());
    world
        .store
        .call(move |c| {
            c.execute(
                "UPDATE title SET body = json_set(body, '$.tags', json(?2)) WHERE id = ?1",
                (&id, &tags),
            )?;
            Ok(())
        })
        .await
        .unwrap();
}

/// A film out for years is left alone until its facts are 180 days old, then looked up once. It
/// takes the source's name, rating and genre, which it was stored without. The studio and `film`
/// Tags an older build gave go; a Tag a person added stays, and one a person removed stays removed.
#[tokio::test(start_paused = true)]
async fn a_title_is_looked_up_again_by_age_and_takes_what_the_source_says() {
    let start = now();
    let (library, ids) = Library::new(&[film("Lantern Bay", 7001)], start, 179 * DAY).await;
    let tags = json!({"film": "classifier", "2000s": "classifier", "harbor-pictures": "classifier",
        "keeper": "added", "drama": "removed"});
    tagged(&library, &ids[0], tags).await;
    run(&library, start).await;
    assert_eq!(library.source.lookups(7001), 0, "a day too early");

    let mut rated = film("Lantern Bay Returns", 7001);
    rated.facts.rating = Rating::out_of_ten(8.3, 100);
    rated.facts.genres = vec!["Drama".into()];
    library.source.set(rated);
    run(&library, start + DAY).await;
    assert_eq!(library.source.lookups(7001), 1, "180 days old");
    let title = library.title(&ids[0]).await;
    assert_eq!(title.name, "Lantern Bay Returns");
    assert_eq!(title.rating, Rating::out_of_ten(8.3, 1));
    assert_eq!(title.genre.as_deref(), Some("Drama"));
    let tags: Vec<&str> = title.tags.iter().map(|tag| tag.as_str()).collect();
    assert_eq!(
        tags,
        ["2000s", "keeper"],
        "the studio and `film` gone, a person's kept"
    );

    run(&library, start + 2 * DAY).await;
    assert_eq!(library.source.lookups(7001), 1, "its age starts again");
}

/// The first runs over an old library: one lookup each start spacing (the default minute), so 60
/// an hour whatever is due, each film once though every hour queues the rest again. The film
/// not out yet goes first, though its facts are the youngest.
#[tokio::test(start_paused = true)]
async fn an_old_library_is_looked_up_one_a_minute_over_runs_newest_first() {
    let start = now();
    let mut listed = films("Harbor Film", 7100, 150);
    let mut coming = film("Tide Clock", 7300);
    coming.parts[0].release_dates.digital = Some("2099-01-01".into());
    listed.push(coming);
    let (mut library, ids) = Library::new(&listed, start, 365 * DAY).await;
    filled_at(&library, &ids[150], start - 8 * DAY).await;
    library.rig.settings = EngineSettings::default();
    library.rig.restart();
    for (hour, queued, done) in [(0, 151, 60), (1, 91, 120), (2, 31, 151), (3, 0, 151)] {
        let began = start + hour * HOUR;
        let due = library.engine.refresh_titles_since(began, false).await;
        assert_eq!(due.unwrap(), queued, "hour {hour}");
        for half_minutes in 0..120 {
            library.engine.pace_at(began + half_minutes * 30).await;
            if (hour, half_minutes) == (0, 1) {
                assert_eq!(library.source.total(), 1, "half a minute on");
                assert_eq!(library.source.lookups(7300), 1, "not out yet, so first");
            }
        }
        assert_eq!(library.source.total(), done, "hour {hour}");
    }
    let once = (7100..7250).all(|tmdb| library.source.lookups(tmdb) == 1);
    assert!(once, "each once");
}

/// A film whose source is down keeps its stored name and is tried again after a day, then two,
/// at hourly runs. The other film goes on.
#[tokio::test(start_paused = true)]
async fn a_failing_refresh_keeps_the_stored_data_and_backs_off() {
    let start = now();
    let (library, ids) = Library::new(&films("Quay Film", 7200, 2), start, 200 * DAY).await;
    library.source.down.lock().unwrap().insert(7200);
    library.source.set(film("Quay Film Renamed", 7200));

    let mut tried = Vec::new();
    for hour in 0..=72 {
        let before = library.source.lookups(7200);
        run(&library, start + hour * HOUR).await;
        library.engine.pace_at(start + hour * HOUR + 60).await;
        if library.source.lookups(7200) > before {
            tried.push(hour);
        }
    }
    assert_eq!(tried, [0, 24, 72], "the hours it was tried");
    assert_eq!(library.source.lookups(7201), 1, "the other film");
    let title = library.title(&ids[0]).await;
    assert_eq!(title.name, "Quay Film 0", "stored data kept");
}

/// A lookup held back is no failed one: it is tried again when its wait ends, or at the next
/// hourly run with none, and the other films go on.
#[tokio::test(start_paused = true)]
async fn a_lookup_held_back_starts_no_backoff_and_is_tried_when_its_wait_ends() {
    let start = now();
    for (case, wait, expected) in [
        (
            "ten minutes",
            Some(Duration::from_secs(600)),
            vec![0, 10, 20, 30],
        ),
        ("no wait known", None, vec![0, 60, 120]),
    ] {
        let films = films("Quay Film", 7200, 2);
        let (library, ids) = Library::new(&films, start, 200 * DAY).await;
        library.source.held.lock().unwrap().insert(7200, wait);
        library.source.set(film("Quay Film Renamed", 7200));
        let last = expected[expected.len() - 1];
        let mut tried = Vec::new();
        for minute in 0..=last + 90 {
            // It answers from the last try on.
            if minute == last {
                library.source.held.lock().unwrap().clear();
            }
            let at = start + minute * 60;
            if minute % 60 == 0 {
                let run = library.engine.refresh_titles_since(at, false).await;
                run.unwrap();
            }
            let before = library.source.lookups(7200);
            library.engine.pace_at(at).await;
            if library.source.lookups(7200) > before {
                tried.push(minute);
            }
        }
        assert_eq!(tried, expected, "{case}: the minutes it was tried");
        assert_eq!(library.source.lookups(7201), 1, "{case}: the other film");
        let title = library.title(&ids[0]).await;
        assert_eq!(title.name, "Quay Film Renamed", "{case}");
    }
}

/// A removed film is looked up again at 180 days, however new it is, and takes what the source
/// says. It leaves no Event, a Run now passes it by, and an id it learns that a film in the
/// Library holds merges nothing.
#[tokio::test(start_paused = true)]
async fn a_removed_film_is_looked_up_at_180_days_and_says_nothing() {
    let start = now();
    let mut coming = film("Lantern Bay", 7801);
    coming.parts[0].release_dates.digital = Some("2099-01-01".into());
    let films = [coming, film("Tide Clock", 7802)];
    let (library, ids) = Library::new(&films, start, 179 * DAY).await;
    let (gone, held) = (&ids[0], &ids[1]);
    filled_at(&library, held, start).await;
    let removing = gone.clone();
    library
        .store
        .call(move |c| {
            let transaction = c.transaction()?;
            want::remove_title(&transaction, &removing, "local")?;
            // The film in the Library also has the IMDb id the source gives the removed one.
            transaction.execute(
                "UPDATE title SET body = json_set(body, '$.ids.imdb_id', 'tt9007801')
                 WHERE json_extract(body, '$.ids.tmdb_id') = 7802",
                [],
            )?;
            Ok(transaction.commit()?)
        })
        .await
        .unwrap();
    let events = || {
        library.store.call(|c| {
            let count = "SELECT count(*) FROM event";
            Ok(c.query_row(count, [], |row| row.get::<_, i64>(0))?)
        })
    };
    let before = events().await.unwrap();

    run(&library, start).await;
    assert_eq!(library.source.lookups(7801), 0, "a day too early");
    let mut renamed = film("Lantern Bay Returns", 7801);
    renamed.ids.imdb_id = Some("tt9007801".into());
    library.source.set(renamed);
    run(&library, start + DAY).await;
    assert_eq!(library.source.lookups(7801), 1, "180 days old");

    let title = library.title(gone).await;
    assert_eq!(title.name, "Lantern Bay Returns", "refreshed");
    assert!(title.removed, "still removed");
    assert_eq!(title.ids.imdb_id, None, "the film in the Library keeps it");
    assert_eq!(library.title(held).await.name, "Tide Clock", "not merged");
    assert_eq!(events().await.unwrap(), before, "no Event");

    let due = library.engine.refresh_titles_since(start + 21 * DAY, true);
    assert_eq!(due.await.unwrap(), 1, "Run now takes the Library's alone");
}

/// A show whose source lists no episodes holds one a scan numbered. Its daily
/// refresh takes that answer.
#[tokio::test(start_paused = true)]
async fn a_show_whose_source_never_listed_its_episodes_is_refreshed() {
    let start = now();
    let world = World::new();
    let source = Arc::new(ChangingSource::default());
    let empty = common::show("Quiet Harbor", 7300, ShowStatus::Continuing, &[]);
    source.set(empty.clone());
    let id = world.wanted_show(&empty, "any").await;
    let held = id.clone();
    world
        .store
        .call(move |c| {
            let at = PartNumber {
                season: 1,
                number: 1,
            };
            let part = want::show_part(c, &held, &FileNumbering::Numbered(at))?;
            want::set_part_state(c, &part, PartState::Available)?;
            common::hold(
                c,
                &part,
                "films",
                "Quiet Harbor/Quiet.Harbor.S01E01.mkv",
                4,
                r#"{"source":"web_dl","resolution":"1080p","modifier":null}"#,
            )?;
            Ok(())
        })
        .await
        .unwrap();
    filled_at(&world, &id, start - 200 * DAY).await;
    let rig = Rig::with(world, json!({}), |plugins| {
        plugins.metadata_source = source.clone();
    });

    run(&rig, start).await;
    assert_eq!(source.lookups(&empty), 1);

    run(&rig, start + 23 * HOUR).await;
    assert_eq!(source.lookups(&empty), 1, "it rests a day");
    // The refresh stamps the wall clock, which can be past `start`.
    run(&rig, start + DAY + 60).await;
    run(&rig, start + 2 * DAY + 60).await;
    assert_eq!(source.lookups(&empty), 3, "the answer counts: no backoff");
}

/// Run now on `metadata_refresh` looks up every held film, one per start spacing (the default
/// minute), and once each. A restart and an on-time run in the middle drop nothing.
/// Then the Run now is over and age applies.
#[tokio::test(start_paused = true)]
async fn run_now_looks_up_every_held_title_once_one_a_minute_across_a_restart() {
    let start = now();
    let (mut library, _) = Library::new(&films("Dock Film", 7600, 5), start, DAY).await;
    library.rig.settings = EngineSettings::default();
    library.rig.restart();
    let due = library.engine.refresh_titles_since(start, true);
    assert_eq!(due.await.unwrap(), 5, "Run now");
    let mut seen = Vec::new();
    for seconds in [0, 30, 60, 90, 120, 180, 240, 300, 3600, 7200] {
        if seconds == 120 {
            library.rig.restart();
            let resumed = library.engine.refresh_titles_since(start, true);
            assert_eq!(resumed.await.unwrap(), 3, "what is left");
        }
        library.engine.pace_at(start + seconds).await;
        seen.push((seconds, library.source.total()));
        if seconds == 120 {
            let on_time = library.engine.refresh_titles_since(start + 150, false);
            on_time.await.unwrap();
        }
    }
    assert_eq!(
        seen,
        [
            (0, 1),
            (30, 1),
            (60, 2),
            (90, 2),
            (120, 3),
            (180, 4),
            (240, 5),
            (300, 5),
            (3600, 5),
            (7200, 5)
        ],
        "(seconds, lookups in all), a restart at 120"
    );
    let each: Vec<u32> = (7600..7605).map(|id| library.source.lookups(id)).collect();
    assert_eq!(each, [1; 5], "each film once");

    run(&library, start + DAY).await;
    assert_eq!(library.source.total(), 5, "an on-time run waits the age");
    run(&library, start + 181 * DAY).await;
    assert_eq!(library.source.total(), 6, "age applies again");
}

/// Titles an older build filled have no facts for Tag rules: a run takes those once, and one whose
/// lookup fails again a day later, then two.
#[tokio::test]
async fn a_title_with_no_stored_facts_is_looked_up_once_at_the_next_run() {
    let start = now();
    let (library, ids) = Library::new(&films("Quay Film", 7700, 3), start, DAY).await;
    let without = ids[..2].to_vec();
    (library.store)
        .call(move |c| {
            for id in &without {
                c.execute(
                    "UPDATE title SET body = json_remove(body, '$.facts') WHERE id = ?1",
                    [id],
                )?;
            }
            Ok(())
        })
        .await
        .unwrap();
    library.source.down.lock().unwrap().insert(7701);
    let mut seen = Vec::new();
    for day in [0, 1, 3] {
        if day == 3 {
            library.source.down.lock().unwrap().clear();
        }
        run(&library, start + day * DAY).await;
        library.engine.pace_at(start + day * DAY + HOUR).await;
        seen.push([7700, 7701, 7702].map(|id| library.source.lookups(id)));
    }
    assert_eq!(seen, [[1, 1, 0], [1, 2, 0], [1, 3, 0]]);
    run(&library, start + 4 * DAY).await;
    assert_eq!(library.source.total(), 4, "all have their facts");
}
