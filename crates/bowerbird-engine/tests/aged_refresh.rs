//! BEHAVIORS.md 6.15: a filled Title's stored metadata is looked up again from
//! five months old, or at once with a Run now, spread so a library never bursts, and one
//! Warning names those past six months. A removed film is looked up by age too, silently.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

use crate::common;

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Deref;
use std::sync::{Arc, Mutex};

use bowerbird_core::id::TitleId;
use bowerbird_core::plugin::{
    MetadataSource, PartMetadata, Rating, ReleaseDates, ShowStatus, TitleMetadata, TitleQuery,
};
use bowerbird_core::{
    ErrorKind, ExternalIds, FileNumbering, Kind, OperationError, PartNumber, PartState, Scope,
    WarningKind, date,
};
use bowerbird_engine::EngineSettings;
use bowerbird_wants::want::{self, NewWant};
use common::{ChangingSource, DAY, Rig, World, now};
use futures::FutureExt as _;
use futures::future::{self, BoxFuture};
use serde_json::json;

const HOUR: i64 = 3600;

/// Films by TMDB id, each looked up as last set; the ids in `down` fail. Counts lookups.
#[derive(Default)]
struct Films {
    titles: Mutex<BTreeMap<u64, TitleMetadata>>,
    down: Mutex<BTreeSet<u64>>,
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
        } else {
            Ok(self.titles.lock().unwrap().get(&id).cloned().unwrap())
        };
        future::ready(answer).boxed()
    }

    fn requests_sent(&self) -> u64 {
        0
    }
}

/// A film out since 2000, so nothing but its age looks it up again.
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

/// The `title_refresh` run at `at`, and the worker's pace then.
async fn run(rig: &Rig, at: i64) {
    rig.engine.refresh_titles_since(at, false).await.unwrap();
    rig.engine.pace_at(at).await;
}

/// The Titles each open `metadata_expired` names.
async fn expired(world: &World) -> Vec<Vec<TitleId>> {
    let open = world.open_warnings(WarningKind::MetadataExpired).await;
    (open.into_iter())
        .map(|warning| warning.titles.into_iter().map(|t| t.id).collect())
        .collect()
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

/// A film four months and 29 days old is left alone; a day later, before six months, it is
/// looked up once, and no Warning shows. It takes the source's name, rating and genre, which
/// it was stored without. A studio Tag an older build gave goes; a Tag a person added
/// stays, and one a person removed stays removed.
#[tokio::test(start_paused = true)]
async fn a_title_is_refreshed_at_five_months_and_takes_what_the_source_says() {
    let start = now();
    let (library, ids) = Library::new(&[film("Lantern Bay", 7001)], start, 149 * DAY).await;
    let tags = json!({"film": "classifier", "2000s": "classifier", "harbor-pictures": "classifier",
        "keeper": "added", "drama": "removed"});
    tagged(&library, &ids[0], tags).await;
    run(&library, start).await;
    assert_eq!(library.source.lookups(7001), 0, "under five months");

    let mut rated = film("Lantern Bay Returns", 7001);
    rated.facts.rating = Rating::out_of_ten(8.3, 100);
    rated.facts.genres = vec!["Drama".into()];
    library.source.set(rated);
    run(&library, start + DAY + 1).await;
    assert_eq!(library.source.lookups(7001), 1, "five months old");
    let title = library.title(&ids[0]).await;
    assert_eq!(title.name, "Lantern Bay Returns", "five months old");
    assert_eq!(title.rating, Rating::out_of_ten(8.3, 1), "five months old");
    assert_eq!(title.genre.as_deref(), Some("Drama"), "five months old");
    let tags: Vec<&str> = title.tags.iter().map(|tag| tag.as_str()).collect();
    assert_eq!(
        tags,
        ["2000s", "film", "keeper"],
        "studio gone, a person's kept"
    );
    assert!(expired(&library).await.is_empty(), "before six months");

    run(&library, start + 2 * DAY).await;
    assert_eq!(library.source.lookups(7001), 1, "refreshed, so young again");
}

/// A library due at once is looked up one film at a time, 30 days over its films apart, each
/// once: 30 films a year old at a first start, and 20 five months old. One Warning
/// names every film past six months at once, and closes with the last.
#[tokio::test(start_paused = true)]
async fn an_old_library_is_refreshed_one_at_a_time_and_never_bursts() {
    for (count, age, apart, warned) in [
        (30, 365 * DAY, DAY, true),
        (20, 160 * DAY, 36 * HOUR, false),
    ] {
        let start = now();
        let (library, ids) = Library::new(&films("Harbor Film", 7100, count), start, age).await;
        // Twelve-hour steps: a lookup before its turn still shows.
        let mut times: Vec<i64> = (0..30 * DAY).step_by(12 * 3600).collect();
        times.extend([60, HOUR, apart - 1]);
        times.sort_unstable();
        for later in times {
            run(&library, start + later).await;
            let due = u32::try_from((later / apart + 1).min(ids.len() as i64)).unwrap();
            let total = library.source.total();
            assert_eq!(total, due, "{count} films, {later} s on");
            if later == 0 {
                let named = if warned {
                    vec![ids.clone()]
                } else {
                    Vec::new()
                };
                assert_eq!(
                    expired(&library).await,
                    named,
                    "{count} films, at the start"
                );
            }
        }
        let once = (7100..7100 + count).all(|tmdb| library.source.lookups(tmdb) == 1);
        assert!(once, "{count} films, each once");
        // The Warning reads the store before the round's refresh.
        run(&library, start + 30 * DAY).await;
        assert!(
            expired(&library).await.is_empty(),
            "{count} films, all done"
        );
        assert_eq!(u64::from(library.source.total()), count, "all done");
    }
}

/// The oldest film's source is down: its stored name stays, and it is tried again after a
/// day, then two, while the others go on at the spacing (12 hours over 60 films). The
/// Warning names it alone: the others are not six months old.
#[tokio::test(start_paused = true)]
async fn a_failing_refresh_keeps_the_stored_data_and_backs_off() {
    let start = now();
    let (library, ids) = Library::new(&films("Quay Film", 7200, 60), start, 160 * DAY).await;
    filled_at(&library, &ids[0], start - 200 * DAY).await;
    library.source.down.lock().unwrap().insert(7200);
    library.source.set(film("Quay Film Renamed", 7200));

    let mut seen = Vec::new();
    for hours in [0, 12, 24, 36, 48, 60, 72] {
        run(&library, start + hours * HOUR).await;
        seen.push((hours, library.source.lookups(7200), library.source.total()));
    }
    assert_eq!(
        seen,
        [
            (0, 1, 1),
            (12, 1, 2),
            (24, 2, 3),
            (36, 2, 4),
            (48, 2, 5),
            (60, 2, 6),
            (72, 3, 7),
        ],
        "(hours, tries of the failing film, lookups in all)"
    );
    let title = library.title(&ids[0]).await;
    assert_eq!(title.name, "Quay Film 0", "stored data kept");
    assert_eq!(expired(&library).await, [vec![ids[0].clone()]]);
}

/// A removed film is looked up again at five months, not a day before, and takes what the source
/// says. It leaves no Event and no Warning, a Run now passes it by, and an id it learns that a
/// film in the Library holds merges nothing.
#[tokio::test(start_paused = true)]
async fn a_removed_film_is_refreshed_at_five_months_and_says_nothing() {
    let start = now();
    let films = [film("Lantern Bay", 7801), film("Tide Clock", 7802)];
    let (library, ids) = Library::new(&films, start, 149 * DAY).await;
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
    assert_eq!(library.source.lookups(7801), 0, "under five months");
    let mut renamed = film("Lantern Bay Returns", 7801);
    renamed.ids.imdb_id = Some("tt9007801".into());
    renamed.poster = Some("https://image.example/new.jpg".into());
    library.source.set(renamed);
    run(&library, start + DAY + 1).await;
    assert_eq!(library.source.lookups(7801), 1, "five months old");

    let title = library.title(gone).await;
    assert_eq!(title.name, "Lantern Bay Returns", "refreshed");
    assert!(title.removed, "still removed");
    assert_eq!(title.ids.imdb_id, None, "the film in the Library keeps it");
    assert_eq!(library.title(held).await.name, "Tide Clock", "not merged");

    library.source.down.lock().unwrap().insert(7801);
    filled_at(&library, gone, start - 200 * DAY).await;
    run(&library, start + 20 * DAY).await;
    assert_eq!(library.source.lookups(7801), 2, "past six months, tried");
    assert!(expired(&library).await.is_empty(), "no Warning names it");
    assert_eq!(events().await.unwrap(), before, "no Event");

    let due = library.engine.refresh_titles_since(start + 21 * DAY, true);
    assert_eq!(due.await.unwrap(), 1, "Run now takes the Library's alone");
}

/// A show whose source lists no episodes holds one a scan numbered. Its weekly
/// refresh takes that answer, so it no longer reads Expired.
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
    assert_eq!(expired(&rig).await, [vec![id.clone()]], "past six months");
    assert_eq!(source.lookups(&empty), 1);

    run(&rig, start + DAY).await;
    assert!(expired(&rig).await.is_empty(), "refreshed");
    assert_eq!(
        source.lookups(&empty),
        1,
        "a show with more to come rests a week"
    );
    run(&rig, start + 7 * DAY).await;
    assert_eq!(source.lookups(&empty), 2);
}

/// Run now on `title_refresh` looks up every held film, one per start spacing (the default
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
            library.engine.resume_run_now(start).await;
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
    run(&library, start + 151 * DAY).await;
    assert_eq!(library.source.total(), 6, "age applies again");
}

/// Titles an older build filled have no facts for Tag rules: each run takes those once, and one
/// whose lookup fails again at the next run.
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
    for day in 0..3 {
        if day == 2 {
            library.source.down.lock().unwrap().clear();
        }
        run(&library, start + day * DAY).await;
        library.engine.pace_at(start + day * DAY + HOUR).await;
        seen.push([7700, 7701, 7702].map(|id| library.source.lookups(id)));
    }
    assert_eq!(seen, [[1, 1, 0], [1, 2, 0], [1, 3, 0]]);
    run(&library, start + 3 * DAY).await;
    assert_eq!(library.source.total(), 4, "all have their facts");
}
