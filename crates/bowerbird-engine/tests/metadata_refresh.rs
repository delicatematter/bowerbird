//! BEHAVIORS.md 6.3 and 6.15: a `metadata_refresh` run queues each filled Title whose stored
//! metadata is too old for its release date as a background Task,
//! and the worker looks them up at its own pace, so a library never bursts.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

use crate::common;

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Deref;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::TitleId;
use bowerbird_core::plugin::{
    MetadataSource, PartMetadata, Rating, ReleaseDates, ShowStatus, TitleMetadata, TitleQuery,
};
use bowerbird_core::{
    ErrorKind, ExternalIds, FileNumbering, Kind, OperationError, PartNumber, PartState, Scope, date,
};
use bowerbird_wants::want::{self, NewWant};
use common::{ChangingSource, DAY, Rig, World, levels, now, show};
use futures::FutureExt as _;
use futures::future::{self, BoxFuture};
use serde_json::json;

const HOUR: i64 = 3600;

/// Films by TMDB id, each looked up as last set; the ids in `down` get no answer, those in `gone`
/// are not known, and those in `held` are held back with that Retry-After. Counts lookups.
#[derive(Default)]
struct Films {
    titles: Mutex<BTreeMap<u64, TitleMetadata>>,
    down: Mutex<BTreeSet<u64>>,
    gone: Mutex<BTreeSet<u64>>,
    held: Mutex<BTreeMap<u64, Option<Duration>>>,
    lookups: Mutex<BTreeMap<u64, u32>>,
    /// The calls each lookup costs.
    calls_each: AtomicU64,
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
        } else if self.gone.lock().unwrap().contains(&id) {
            Err(OperationError::new(ErrorKind::NotFound, "no such film"))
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
        u64::from(self.total()) * self.calls_each.load(Ordering::Relaxed)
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

/// The `metadata_refresh` run at `at`, and the background Tasks of the seconds after.
async fn run(rig: &Rig, at: i64) {
    rig.engine.refresh_titles_since(at).await.unwrap();
    for second in 0..5 {
        rig.engine.work_background_at(at + second).await.unwrap();
    }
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

/// A run over an old library: one lookup a second, each film once, and an hourly run meanwhile
/// queues none twice. The film not out yet goes first, though its facts are the youngest.
#[tokio::test(start_paused = true)]
async fn an_old_library_is_looked_up_one_a_second_newest_first() {
    let start = now();
    let mut listed = films("Harbor Film", 7100, 150);
    let mut coming = film("Tide Clock", 7300);
    coming.parts[0].release_dates.digital = Some("2099-01-01".into());
    listed.push(coming);
    let (library, ids) = Library::new(&listed, start, 365 * DAY).await;
    filled_at(&library, &ids[150], start - 8 * DAY).await;
    let due = async |at| library.engine.refresh_titles_since(at).await;
    assert_eq!(due(start).await.unwrap(), 151);
    for second in 0..151 {
        if second == 60 {
            assert_eq!(
                due(start + second).await.unwrap(),
                0,
                "what is left waits already"
            );
        }
        let at = start + second;
        library.engine.work_background_at(at).await.unwrap();
        let looked_up = library.source.total();
        assert_eq!(i64::from(looked_up), second + 1, "second {second}");
        assert_eq!(library.source.lookups(7300), 1, "not out yet, so first");
    }
    library
        .engine
        .work_background_at(start + 151)
        .await
        .unwrap();
    let once = (7100..7250).all(|tmdb| library.source.lookups(tmdb) == 1);
    assert!(once, "each once");
    assert_eq!(due(start + HOUR).await.unwrap(), 0);
}

/// Look-ups that cost calls keep to the budget first matches have, 100 a minute, whatever the
/// second: here three a look-up.
#[tokio::test(start_paused = true)]
async fn look_ups_that_cost_calls_keep_below_the_sources_limit() {
    let start = now();
    let (library, _) = Library::new(&films("Harbor Film", 7400, 80), start, 200 * DAY).await;
    library.source.calls_each.store(3, Ordering::Relaxed);
    let run = library.engine.refresh_titles_since(start).await;
    run.unwrap();
    for second in 0..=60 {
        let at = start + second;
        library.engine.work_background_at(at).await.unwrap();
    }
    let calls = library.source.requests_sent();
    // A minute of the budget, its burst of 10, and the last look-up's overdraft.
    assert!((100..=112).contains(&calls), "{calls} calls in a minute");
}

/// A film its source no longer knows keeps its stored name and is tried again after a day, then
/// two, at hourly runs. The other film goes on.
#[tokio::test(start_paused = true)]
async fn a_failing_refresh_keeps_the_stored_data_and_backs_off() {
    let start = now();
    let (mut library, ids) = Library::new(&films("Quay Film", 7200, 2), start, 200 * DAY).await;
    library.source.gone.lock().unwrap().insert(7200);
    library.source.set(film("Quay Film Renamed", 7200));

    let mut tried = Vec::new();
    for hour in 0..=74 {
        // Its backoff is stored.
        if hour == 30 {
            library.rig.restart();
        }
        let before = library.source.lookups(7200);
        run(&library, start + hour * HOUR).await;
        if library.source.lookups(7200) > before {
            tried.push(hour);
        }
    }
    assert_eq!(tried, [0, 24, 72], "the hours it was tried");
    assert_eq!(library.source.lookups(7201), 1, "the other film");
    let title = library.title(&ids[0]).await;
    assert_eq!(title.name, "Quay Film 0", "stored data kept");
}

/// While its source is down, a film waits 5 minutes more after each failure, never over an hour.
/// The first answer ends that, and the next outage starts at 5 minutes again.
#[tokio::test(start_paused = true)]
async fn a_source_that_is_down_is_asked_again_within_the_hour() {
    let start = now();
    let (library, _) = Library::new(&films("Quay Film", 7250, 1), start, 200 * DAY).await;
    let down = |is: bool| {
        let mut down = library.source.down.lock().unwrap();
        if is {
            down.insert(7250)
        } else {
            down.remove(&7250)
        }
    };
    down(true);
    let growing = [0, 5, 10, 15, 20, 25, 30, 35, 40, 45, 50, 55, 60, 60, 60, 60];
    assert_eq!(waits(&library, 7250, start, 570).await, growing);
    down(false);
    assert_eq!(
        waits(&library, 7250, start + DAY, 120).await,
        [0],
        "it answered"
    );
    down(true);
    assert_eq!(
        waits(&library, 7250, start + 200 * DAY, 30).await,
        [0, 5, 10, 15]
    );
}

/// Tries the film of `id` each minute after a run; how long each try waited.
async fn waits(library: &Library, id: u64, from: i64, minutes: i64) -> Vec<i64> {
    let run = library.engine.refresh_titles_since(from).await;
    run.unwrap();
    let (mut tried, mut waits) = (0, Vec::new());
    for minute in 0..=minutes {
        let before = library.source.lookups(id);
        let at = from + minute * 60;
        library.engine.work_background_at(at).await.unwrap();
        if library.source.lookups(id) > before {
            waits.push(minute - tried);
            tried = minute;
        }
    }
    waits
}

/// Three failures by an outage add nothing to the wait for a film the source does not know: that
/// is a day, then two. An outage after it starts at 5 minutes.
#[tokio::test(start_paused = true)]
async fn an_outage_and_an_unknown_title_wait_by_their_own_counts() {
    const DAY_MINUTES: i64 = 24 * 60;
    let start = now();
    let (library, _) = Library::new(&films("Quay Film", 7260, 1), start, 200 * DAY).await;
    let answers = |down: bool, gone: bool| {
        let source = &library.source;
        for (set, is) in [(&source.down, down), (&source.gone, gone)] {
            let mut set = set.lock().unwrap();
            if is {
                set.insert(7260)
            } else {
                set.remove(&7260)
            };
        }
    };
    answers(true, false);
    assert_eq!(waits(&library, 7260, start, 29).await, [0, 5, 10]);
    answers(false, true);
    let mut tried = Vec::new();
    for minute in 30..=30 + 3 * DAY_MINUTES {
        if minute == 30 + 3 * DAY_MINUTES {
            answers(true, false);
        }
        let before = library.source.lookups(7260);
        let at = start + minute * 60;
        library.engine.work_background_at(at).await.unwrap();
        if library.source.lookups(7260) > before {
            tried.push(minute - 30);
        }
    }
    assert_eq!(tried, [0, DAY_MINUTES, 3 * DAY_MINUTES]);
    let at = start + (35 + 3 * DAY_MINUTES) * 60;
    let before = library.source.lookups(7260);
    library.engine.work_background_at(at - 1).await.unwrap();
    assert_eq!(library.source.lookups(7260), before);
    library.engine.work_background_at(at).await.unwrap();
    assert_eq!(library.source.lookups(7260), before + 1, "5 minutes on");
}

/// A database that refuses the answer costs the film 5 minutes, and one that refuses the Task's
/// end leaves it to run again.
#[tokio::test(start_paused = true)]
async fn a_database_error_holds_a_title_for_minutes() {
    let start = now();
    let (library, _) = Library::new(&films("Quay Film", 7270, 1), start, 200 * DAY).await;
    let sql = async |sql: &'static str| {
        let ran = library.rig.store.call(move |c| Ok(c.execute_batch(sql)?));
        ran.await.unwrap();
    };
    sql("CREATE TRIGGER no_title BEFORE UPDATE ON title BEGIN SELECT RAISE(ABORT, 'no'); END")
        .await;
    assert_eq!(waits(&library, 7270, start, 20).await, [0, 5, 10]);
    sql("DROP TRIGGER no_title;
         CREATE TRIGGER no_end BEFORE UPDATE ON task
         WHEN json_extract(new.body, '$.state') = 'done'
         BEGIN SELECT RAISE(ABORT, 'no'); END")
    .await;
    let at = start + 30 * 60;
    library.engine.work_background_at(at).await.unwrap_err();
    sql("DROP TRIGGER no_end").await;
    library.engine.work_background_at(at + 1).await.unwrap();
    let (counts, ..) = listed(&library, json!({})).await;
    assert_eq!(counts, [0, 1, 0], "it ended");
}

/// A show whose source once lists no episodes keeps those it has, and is asked again in 5
/// minutes, past the File cache, which holds that answer.
#[tokio::test(start_paused = true)]
async fn a_show_answered_with_no_episodes_is_asked_again_in_minutes() {
    let start = now() + 2 * DAY;
    let world = World::new();
    let source = Arc::new(ChangingSource::default());
    let answer = |episodes| common::show("Quiet Harbor", 7280, ShowStatus::Continuing, episodes);
    let full = answer(&[(1, 1, "2099-03-01")]);
    source.set(full.clone());
    world.wanted_show(&full, "any").await;
    let rig = Rig::with(world, json!({}), |plugins| {
        plugins.metadata_source = source.clone();
    });
    source.set(answer(&[]));
    let run = rig.engine.refresh_titles_since(start).await;
    run.unwrap();
    let mut seen = Vec::new();
    for minute in [0, 4, 5] {
        if minute == 5 {
            source.set(full.clone());
        }
        rig.engine
            .work_background_at(start + minute * 60)
            .await
            .unwrap();
        let past = source.past_the_cache.load(Ordering::Relaxed);
        seen.push((source.lookups(&full), past));
    }
    assert_eq!(seen, [(1, 0), (1, 0), (2, 1)]);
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
                let run = library.engine.refresh_titles_since(at).await;
                run.unwrap();
            }
            let before = library.source.lookups(7200);
            library.engine.work_background_at(at).await.unwrap();
            library.engine.work_background_at(at + 1).await.unwrap();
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
/// says. It leaves no Event, and an id it learns that a film in the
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

    let queued = rig.engine.refresh_titles_since(start).await.unwrap();
    assert_eq!(queued, 1);
    run(&rig, start).await;
    assert_eq!(source.lookups(&empty), 1);

    run(&rig, start + 23 * HOUR).await;
    assert_eq!(source.lookups(&empty), 1, "it rests a day");
    run(&rig, start + DAY + 60).await;
    run(&rig, start + 2 * DAY + 60).await;
    assert_eq!(source.lookups(&empty), 3, "the answer counts: no backoff");
}

/// A second run while Tasks wait queues none twice, and a restart drops none. A film whose facts
/// are young is left out of each run.
#[tokio::test(start_paused = true)]
async fn runs_queue_each_due_title_once_across_a_restart() {
    let start = now();
    let films = films("Dock Film", 7600, 6);
    let (mut library, ids) = Library::new(&films, start, 200 * DAY).await;
    filled_at(&library, &ids[5], start - 2 * DAY).await;
    for queued in [5, 0] {
        let run = library.engine.refresh_titles_since(start).await;
        assert_eq!(run.unwrap(), queued);
    }
    for second in 0..10 {
        if second == 2 {
            library.rig.restart();
        }
        let at = start + second;
        library.engine.work_background_at(at).await.unwrap();
        let looked_up = i64::from(library.source.total());
        assert_eq!(looked_up, (second + 1).min(5), "second {second}");
    }
    let each: Vec<u32> = (7600..7606).map(|id| library.source.lookups(id)).collect();
    assert_eq!(each, [1, 1, 1, 1, 1, 0]);
}

/// Deleting the caches makes every Title due once: one with young facts, and one that waits because
/// its source did not know it, which a run before leaves waiting and does not count. A removed
/// film is left out.
#[tokio::test(start_paused = true)]
async fn deleting_the_caches_makes_every_title_due_once() {
    let start = now();
    let (library, ids) = Library::new(&films("Dock Film", 7650, 3), start, DAY).await;
    filled_at(&library, &ids[1], start - 200 * DAY).await;
    library.source.gone.lock().unwrap().insert(7651);
    let removed = ids[2].clone();
    let removing = library.store.call(move |c| {
        let transaction = c.transaction()?;
        want::remove_title(&transaction, &removed, "local")?;
        Ok(transaction.commit()?)
    });
    removing.await.unwrap();
    let due = async |at| library.engine.refresh_titles_since(at).await.unwrap();
    let lookups = || [7650, 7651, 7652].map(|id| library.source.lookups(id));
    let work = async |from| {
        for second in 0..5 {
            let at = from + second;
            library.engine.work_background_at(at).await.unwrap();
        }
    };
    assert_eq!(due(start).await, 1);
    work(start).await;
    assert_eq!(due(start + 10).await, 0, "it waits");
    assert_eq!(lookups(), [0, 1, 0]);

    library.source.gone.lock().unwrap().clear();
    library.engine.make_titles_due().await.unwrap();
    work(start + 20).await;
    assert_eq!(lookups(), [0, 1, 0], "the delete looks nothing up");
    assert_eq!(due(start + 30).await, 2);
    work(start + 30).await;
    assert_eq!(lookups(), [1, 2, 0]);
    assert_eq!(due(start + HOUR).await, 0, "once");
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
        seen.push([7700, 7701, 7702].map(|id| library.source.lookups(id)));
    }
    assert_eq!(seen, [[1, 1, 0], [1, 2, 0], [1, 3, 0]]);
    run(&library, start + 4 * DAY).await;
    assert_eq!(library.source.total(), 4, "all have their facts");
}

/// What `task_list` answers: its counts queued, done and failed, its total, and each Task's
/// Title with whether it is in the background.
async fn listed(rig: &Rig, input: serde_json::Value) -> ([u32; 3], u32, Vec<(String, bool)>) {
    let input = serde_json::from_value(input).unwrap();
    let list = rig.engine.list_tasks(input).await.unwrap();
    let tasks = list.page.items.into_iter();
    let tasks = tasks.map(|task| (task.name, task.background)).collect();
    (
        [list.queued, list.done, list.failed],
        list.page.total,
        tasks,
    )
}

/// A run changes nothing in the list a page reads: not its Tasks, its counts or its ended
/// ones. Without the filter every Task is there, paged past the others. A failed one keeps why and
/// waits to run again. Cancel all leaves them.
#[tokio::test(start_paused = true)]
async fn background_tasks_are_listed_only_without_the_filter_and_no_page_counts_them() {
    let start = now();
    let (library, ids) = Library::new(&films("Quay Film", 7900, 3), start, 200 * DAY).await;
    let shown = || json!({"without_background": true, "waiting": true, "titles": true});
    // One Task a person queued, ended: a newer run in the background does not take its place.
    let changes = serde_json::from_value(
        json!([{"kind": "title.set_locked", "title_id": ids[0], "locked": true}]),
    );
    let added = (library.engine).add_tasks(changes.unwrap(), "ada".into(), false, false);
    added.await.unwrap();
    library.engine.run_tasks().await;
    let before = listed(&library, shown()).await;
    let locked = ("Quay Film 0".to_owned(), false);
    assert_eq!(before, ([0, 1, 0], 1, vec![locked.clone()]));

    library.source.down.lock().unwrap().insert(7900);
    let run = library.engine.refresh_titles_since(start).await;
    assert_eq!(run.unwrap(), 3);
    assert_eq!(listed(&library, shown()).await, before, "queued");
    assert_eq!(library.engine.cancel_queued_tasks().await.unwrap(), 0);
    library.engine.run_tasks().await;
    assert_eq!(library.source.total(), 0, "the Task worker runs none");

    let film = |n: u32| (format!("Quay Film {n}"), true);
    let (counts, total, tasks) = listed(&library, json!({})).await;
    assert_eq!((counts, total), ([3, 1, 0], 4));
    assert_eq!(tasks, [locked.clone(), film(0), film(1), film(2)]);
    let (_, _, page) = listed(&library, json!({"offset": 2, "limit": 1})).await;
    assert_eq!(page, [film(1)], "a page past the others");

    for second in 0..3 {
        let at = start + second;
        library.engine.work_background_at(at).await.unwrap();
    }
    assert_eq!(library.source.total(), 3);
    assert_eq!(listed(&library, shown()).await, before, "ended");
    assert_eq!(listed(&library, json!({})).await.0, [1, 3, 0]);
    let all = library.engine.list_tasks(Default::default()).await.unwrap();
    let failed = (all.page.items.into_iter()).find_map(|task| task.reason);
    assert_eq!(failed.as_deref(), Some("down"));
}

/// A Task a person asked for runs though a background one of its Title was queued first.
#[tokio::test(start_paused = true)]
async fn a_background_task_holds_back_no_task_of_its_title() {
    let start = now();
    let (library, ids) = Library::new(&films("Quay Film", 7950, 1), start, 200 * DAY).await;
    let run = library.engine.refresh_titles_since(start).await;
    run.unwrap();
    let queued = library.engine.queue_searches(ids, "ada").await;
    assert_eq!(queued.unwrap(), 1);
    library.engine.run_tasks().await;
    let (counts, total, _) = listed(&library, json!({"without_background": true})).await;
    assert_eq!((counts[0], total), (0, 1), "it ran");
    assert_eq!(library.source.total(), 0, "before the background one");
}

/// A season a background Task finds is searched as any other missing one: by a Job, which pages
/// show, and by nothing in the background.
#[tokio::test(start_paused = true)]
async fn a_season_a_background_task_finds_is_searched_by_an_ordinary_job() {
    let start = now() + 2 * DAY;
    let world = World::new();
    let source = Arc::new(ChangingSource::default());
    let tracker = FakeFeed::new(false);
    let aired = |seasons: &[(u32, u32, &str)]| {
        show("Paper Lanterns", 900_301, ShowStatus::Continuing, seasons)
    };
    source.set(aired(&[(1, 1, "2099-03-01")]));
    world
        .wanted_show(&aired(&[(1, 1, "2099-03-01")]), "hd")
        .await;
    let rig = Rig::with(world, json!({"hd": levels(&["any"])}), |plugins| {
        plugins.metadata_source = source.clone();
        plugins.indexers = common::indexers(vec![("tracker-0", tracker.clone())]);
    });
    source.set(aired(&[(1, 1, "2099-03-01"), (2, 1, "2025-03-01")]));
    let run = rig.engine.refresh_titles_since(start).await;
    let queued = run.unwrap();
    assert_eq!(queued, 1);
    rig.engine.work_background_at(start).await.unwrap();
    assert_eq!(tracker.searches(), 0, "the look-up searches nothing");
    rig.engine.pace_at(start + 60).await;
    rig.engine.round_at(start + 60).await.unwrap();
    assert_eq!(rig.jobs_made().await, 1, "season 2 is searched");
    assert_ne!(tracker.searches(), 0);
    let ended = ([0, 1, 0], 1, vec![("Paper Lanterns".to_owned(), true)]);
    assert_eq!(listed(&rig, json!({})).await, ended);
}

/// A Title that keeps failing holds its run open; the Tasks that ended go after 30 days all the
/// same, and the counts follow.
#[tokio::test(start_paused = true)]
async fn ended_background_tasks_go_after_30_days_though_one_still_waits() {
    let start = now();
    let (library, _) = Library::new(&films("Quay Film", 7970, 3), start, 200 * DAY).await;
    library.source.down.lock().unwrap().insert(7972);
    let run = library.engine.refresh_titles_since(start).await;
    run.unwrap();
    for second in 0..3 {
        let at = start + second;
        library.engine.work_background_at(at).await.unwrap();
    }
    library.engine.prune_tasks(now() + 29 * DAY).await;
    assert_eq!(listed(&library, json!({})).await.0, [1, 2, 0]);
    library.engine.prune_tasks(now() + 31 * DAY).await;
    // The run's first Task stays with it.
    let (counts, total, _) = listed(&library, json!({})).await;
    assert_eq!((counts, total), ([1, 1, 0], 2));
}
