//! BEHAVIORS.md 6.15 (#2140): a filled Title's stored metadata is looked up again from five
//! months old, spread so a library never bursts, and one Warning names those past six months.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

use bowerbird_core::id::TitleId;
use bowerbird_core::plugin::{
    MetadataSource, PartMetadata, ReleaseDates, ShowStatus, TitleMetadata, TitleQuery,
};
use bowerbird_core::{
    ErrorKind, ExternalIds, FileNumbering, Kind, OperationError, PartNumber, PartState, Scope,
    WarningKind, date,
};
use bowerbird_engine::{Engine, Plugins};
use bowerbird_wants::want::{self, NewWant};
use common::{ChangingSource, World, now};
use futures::FutureExt as _;
use futures::future::{self, BoxFuture};

const DAY: i64 = 86_400;

/// Films by TMDB id, each looked up as last set; the ids in `down` fail. Counts lookups.
#[derive(Default)]
struct Films {
    titles: Mutex<BTreeMap<u64, TitleMetadata>>,
    down: Mutex<BTreeSet<u64>>,
    lookups: Mutex<BTreeMap<u64, u32>>,
}

impl Films {
    fn lookups(&self, tmdb: u64) -> u32 {
        self.lookups
            .lock()
            .unwrap()
            .get(&tmdb)
            .copied()
            .unwrap_or(0)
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
        kind: Kind::Film,
        status: None,
        name: name.into(),
        year: Some(2000),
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
        poster: None,
        aliases: Vec::new(),
        original_name: None,
        overview: None,
        facts: Default::default(),
        orders: Vec::new(),
    }
}

struct Library {
    world: World,
    source: Arc<Films>,
    engine: Engine,
}

impl Library {
    /// `films` wanted and matched, each filled `age` seconds before `at`.
    async fn new(films: &[TitleMetadata], at: i64, age: i64) -> (Self, Vec<TitleId>) {
        let world = World::new();
        let source = Arc::new(Films::default());
        let mut ids = Vec::new();
        for metadata in films {
            let tmdb = metadata.ids.tmdb_id.unwrap();
            source.titles.lock().unwrap().insert(tmdb, metadata.clone());
            let id = wanted_film(&world, metadata).await;
            filled_at(&world, &id, at - age).await;
            ids.push(id);
        }
        let plugins = Plugins {
            metadata_source: source.clone(),
            ..world.plugins()
        };
        let engine = world.engine(world.settings(), plugins);
        (
            Self {
                world,
                source,
                engine,
            },
            ids,
        )
    }

    /// The `title_refresh` run at `at`, and the worker's pace then.
    async fn run(&self, at: i64) {
        self.engine.refresh_titles_since(at).await.unwrap();
        self.engine.pace_at(at).await;
    }

    async fn expired(&self) -> Vec<Vec<TitleId>> {
        let open = self.world.open_warnings(WarningKind::MetadataExpired).await;
        (open.into_iter())
            .map(|warning| warning.titles.into_iter().map(|t| t.id).collect())
            .collect()
    }

    async fn name(&self, id: &TitleId) -> String {
        let id = id.clone();
        let title = self.world.store.call(move |c| want::title(c, &id));
        title.await.unwrap().name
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

/// A film four months and 29 days old is left alone; a day later, before six months, it is
/// looked up once and takes the source's words. No Warning shows.
#[tokio::test(start_paused = true)]
async fn a_title_is_refreshed_before_its_metadata_expires() {
    let start = now();
    let (library, ids) = Library::new(&[film("Lantern Bay", 7001)], start, 149 * DAY).await;
    library.run(start).await;
    assert_eq!(library.source.lookups(7001), 0, "under five months");

    library
        .source
        .titles
        .lock()
        .unwrap()
        .insert(7001, film("Lantern Bay Returns", 7001));
    library.run(start + DAY + 1).await;
    assert_eq!(library.source.lookups(7001), 1, "five months old");
    assert_eq!(library.name(&ids[0]).await, "Lantern Bay Returns");
    assert!(library.expired().await.is_empty());

    library.run(start + 2 * DAY).await;
    assert_eq!(library.source.lookups(7001), 1, "refreshed, so young again");
}

/// A first start over a year-old library of 30 films: one Warning names all 30 at once, one
/// lookup goes out, then one a day (30 days over 30 films). Each film is looked up once, and
/// the Warning closes with the last.
#[tokio::test(start_paused = true)]
async fn an_old_library_is_refreshed_one_at_a_time_and_never_bursts() {
    let start = now();
    let films: Vec<TitleMetadata> = (0..30)
        .map(|n| film(&format!("Harbor Film {n}"), 7100 + n))
        .collect();
    let (library, ids) = Library::new(&films, start, 365 * DAY).await;

    library.run(start).await;
    assert_eq!(
        library.expired().await,
        std::slice::from_ref(&ids),
        "one Warning, all 30"
    );
    assert_eq!(library.source.total(), 1, "a first start sends one lookup");
    for later in [60, 3600, DAY - 1] {
        library.run(start + later).await;
        assert_eq!(library.source.total(), 1, "nothing more {later} s on");
    }
    library.run(start + DAY).await;
    assert_eq!(library.source.total(), 2, "the next a day on");

    for day in 2..30 {
        library.run(start + day * DAY).await;
    }
    assert_eq!(library.source.total(), 30);
    assert!(
        (7100..7130).all(|tmdb| library.source.lookups(tmdb) == 1),
        "each once"
    );
    // The Warning reads the store before the round's refresh.
    library.run(start + 30 * DAY).await;
    assert!(library.expired().await.is_empty(), "all refreshed");
    assert_eq!(library.source.total(), 30);
}

/// The oldest film's source is down: its stored name stays, and it is tried again after a
/// day, then two, while the others go on at the spacing (12 hours over 60 films). The
/// Warning names it alone: the others are not six months old.
#[tokio::test(start_paused = true)]
async fn a_failing_refresh_keeps_the_stored_data_and_backs_off() {
    let start = now();
    let films: Vec<TitleMetadata> = (0..60)
        .map(|n| film(&format!("Quay Film {n}"), 7200 + n))
        .collect();
    let (library, ids) = Library::new(&films, start, 160 * DAY).await;
    filled_at(&library.world, &ids[0], start - 200 * DAY).await;
    library.source.down.lock().unwrap().insert(7200);
    library
        .source
        .titles
        .lock()
        .unwrap()
        .insert(7200, film("Quay Film Renamed", 7200));

    let mut seen = Vec::new();
    for hours in [0, 12, 24, 36, 48, 60, 72] {
        library.run(start + hours * 3600).await;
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
    assert_eq!(
        library.name(&ids[0]).await,
        "Quay Film 0",
        "stored data kept"
    );
    assert_eq!(library.expired().await, [vec![ids[0].clone()]]);
}

/// #2170: a show whose source lists no episodes holds one a scan numbered. Its weekly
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
    let plugins = Plugins {
        metadata_source: source.clone(),
        ..world.plugins()
    };
    let library = Library {
        engine: world.engine(world.settings(), plugins),
        source: Arc::new(Films::default()),
        world,
    };

    library.run(start).await;
    assert_eq!(
        library.expired().await,
        [vec![id.clone()]],
        "past six months"
    );
    assert_eq!(source.lookups(&empty), 1);

    library.run(start + DAY).await;
    assert!(library.expired().await.is_empty(), "refreshed");
    assert_eq!(
        source.lookups(&empty),
        1,
        "a show with more to come rests a week"
    );
    library.run(start + 7 * DAY).await;
    assert_eq!(source.lookups(&empty), 2);
}
