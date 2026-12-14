//! Titles a Library scan adopted get their metadata from the worker, as a Want's would.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

mod common;

use std::sync::Arc;
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::time::Duration;

use bowerbird_core::fake::FakeMetadataSource;
use bowerbird_core::id::{ProfileId, TitleId};
use bowerbird_core::plugin::{
    MetadataSource, PartMetadata, ReleaseDates, TitleFacts, TitleMetadata, TitleQuery,
};
use bowerbird_core::{
    CallContext, Caller, ErrorKind, Event, ExternalIds, FileNumbering, Kind, OperationError,
    PartNumber, Registry, Scope, Tag, Title, WarningKind,
};
use bowerbird_engine::{Engine, EngineSettings, Plugins};
use bowerbird_library::media_file;
use bowerbird_store::want::{self, NewWant};
use bowerbird_store::warning;
use common::{World, now};
use futures::future::BoxFuture;
use serde_json::{Value, json};

fn film(name: &str, year: u16, tmdb_id: u64, imdb_id: &str) -> TitleMetadata {
    TitleMetadata {
        kind: Kind::Film,
        status: None,
        name: name.into(),
        year: Some(year),
        ids: ExternalIds {
            tmdb_id: Some(tmdb_id),
            imdb_id: Some(imdb_id.into()),
            ..ExternalIds::default()
        },
        parts: vec![PartMetadata {
            running_minutes: None,
            release_dates: ReleaseDates {
                cinema: Some(format!("{year}-06-01")),
                ..ReleaseDates::default()
            },
            ..PartMetadata::default()
        }],
        poster: Some(format!("https://image.example/{tmdb_id}.jpg")),
        aliases: Vec::new(),
        original_name: None,
        overview: None,
        facts: TitleFacts {
            genres: vec!["Science Fiction".into()],
            ..TitleFacts::default()
        },
    }
}

/// A show whose episodes are `(season, number)`, each aired in `year`.
fn show(name: &str, year: u16, tmdb_id: u64, episodes: &[(u32, u32)]) -> TitleMetadata {
    TitleMetadata {
        kind: Kind::Show,
        status: None,
        name: name.into(),
        year: Some(year),
        ids: ExternalIds {
            tmdb_id: Some(tmdb_id),
            ..ExternalIds::default()
        },
        parts: episodes
            .iter()
            .map(|&(season, number)| PartMetadata {
                season: Some(season),
                number: Some(number),
                release_dates: ReleaseDates {
                    air: Some(format!("{year}-03-{number:02}")),
                    ..ReleaseDates::default()
                },
                ..PartMetadata::default()
            })
            .collect(),
        poster: None,
        aliases: Vec::new(),
        original_name: None,
        overview: None,
        facts: TitleFacts::default(),
    }
}

/// Two films called Dune years apart; two called Halloween the same year; Die Hard, which
/// an IMDb id finds whatever the file is called; two shows called Copper Street.
fn catalogue() -> Arc<dyn MetadataSource> {
    Arc::new(FakeMetadataSource {
        titles: vec![
            film("Dune", 2021, 438_631, "tt1160419"),
            film("Dune", 1984, 841, "tt0087182"),
            film("Halloween", 2007, 2082, "tt0373883"),
            film("Halloween", 2007, 900_001, "tt9000001"),
            film("Die Hard", 1988, 562, "tt0095016"),
            film("Night Raid Second Strike", 2024, 900_002, "tt9000002"),
            show(
                "Copper Street",
                1963,
                7_001,
                &[(1, 1), (1, 2), (1, 3), (3, 5)],
            ),
            show("Copper Street", 2005, 7_002, &[(1, 1), (1, 2), (2, 1)]),
        ],
    })
}

struct Harness {
    world: World,
    settings: EngineSettings,
    catalogue: Arc<dyn MetadataSource>,
}

impl std::ops::Deref for Harness {
    type Target = World;

    fn deref(&self) -> &World {
        &self.world
    }
}

impl Harness {
    /// `start_spacing_seconds` apart, as many per poll as `poll_interval_seconds` allows.
    fn new(start_spacing_seconds: u64) -> Self {
        let world = World::new();
        let settings = EngineSettings {
            start_spacing_seconds,
            ..world.settings()
        };
        Self {
            world,
            settings,
            catalogue: catalogue(),
        }
    }

    /// A fresh Engine over the same store, as after a restart.
    fn engine(&self) -> Engine {
        let plugins = Plugins {
            metadata_source: self.catalogue.clone(),
            download_client: None,
            ..self.world.plugins()
        };
        self.world.engine(self.settings.clone(), plugins)
    }

    fn registry(&self, engine: &Engine) -> Registry {
        let mut registry = Registry::default();
        bowerbird_engine::register(&mut registry, engine, &self.store).unwrap();
        bowerbird_metadata::register(
            &mut registry,
            &self.catalogue,
            &self.store,
            &self.bus,
            &self.placement,
            &bowerbird_cache::Caches::new("cache".into()),
        )
        .unwrap();
        registry
    }

    /// As a scan adopts a film: a Title by name and year, its Part, a file on disk.
    async fn adopt(&self, name: &str, year: u16, ids: ExternalIds) -> TitleId {
        let path = format!("{name} ({year})/{name}.mkv");
        self.adopt_at(name, year, ids, &path).await
    }

    async fn adopt_at(&self, name: &str, year: u16, ids: ExternalIds, path: &str) -> TitleId {
        let (name, path) = (name.to_owned(), path.to_owned());
        self.store
            .call(move |c| {
                let (title_id, _) =
                    want::title_for(c, Kind::Film, &name, Some(year), &ids)?.unwrap();
                let part_id = want::film_part(c, &title_id)?;
                c.execute(
                    "UPDATE part SET body = json_set(body, '$.state', 'available') WHERE id = ?1",
                    [&part_id],
                )?;
                common::hold(
                    c,
                    &part_id,
                    "films",
                    &path,
                    4,
                    r#"{"source":"web_dl","resolution":"1080p","modifier":null}"#,
                )?;
                Ok(title_id)
            })
            .await
            .unwrap()
    }

    async fn title(&self, id: &TitleId) -> Title {
        let id = id.clone();
        self.store.call(move |c| want::title(c, &id)).await.unwrap()
    }
}

async fn call(registry: &Registry, name: &str, input: Value) -> Result<Value, String> {
    let context = CallContext {
        caller: Caller::User(bowerbird_core::id::UserId::generate()),
    };
    registry
        .call(context, name, input)
        .await
        .map_err(|error| format!("{error:?}"))
}

#[tokio::test]
async fn one_fit_by_name_and_year_gets_its_ids_poster_and_tags() {
    let h = Harness::new(1);
    let engine = h.engine();
    let id = h.adopt("dune", 2021, ExternalIds::default()).await;
    let mut events = h.bus.subscribe();

    engine.match_adopted_at(now()).await.unwrap();

    let title = h.title(&id).await;
    assert_eq!(title.name, "Dune");
    assert_eq!(title.ids.tmdb_id, Some(438_631), "{title:?}");
    assert_eq!(title.ids.imdb_id.as_deref(), Some("tt1160419"));
    assert!(title.poster.is_some(), "{title:?}");
    assert!(
        title.tags.contains(&Tag::new("science fiction").unwrap()),
        "{title:?}"
    );
    assert_eq!(events.recv().await.unwrap().event.name(), "title_changed");
    let part = h
        .store
        .call(move |c| want::parts(c, &id))
        .await
        .unwrap()
        .remove(0);
    assert_eq!(
        part.state.as_str(),
        "available",
        "a file on disk stays available"
    );
    assert_eq!(part.release_dates.cinema.as_deref(), Some("2021-06-01"));
    let listed = call(&h.registry(&engine), "match_attempt_list", json!({}))
        .await
        .unwrap();
    assert_eq!(listed["adopted_waiting"], 0, "{listed:#}");
}

/// #1032: the folder's name finds nothing; the file's finds the film.
#[tokio::test]
async fn a_folder_name_that_finds_nothing_tries_the_files() {
    let h = Harness::new(1);
    let engine = h.engine();
    let path = "Night Raid 2 ()/Night Raid Second Strike (2024).mkv";
    let id = h
        .adopt_at("Night Raid 2", 2024, ExternalIds::default(), path)
        .await;

    engine.match_adopted_at(now()).await.unwrap();

    let title = h.title(&id).await;
    assert_eq!(title.name, "Night Raid Second Strike");
    assert_eq!(title.ids.tmdb_id, Some(900_002), "{title:?}");
}

#[tokio::test]
async fn an_id_read_from_the_file_is_looked_up_whatever_the_name() {
    let h = Harness::new(1);
    let engine = h.engine();
    let ids = ExternalIds {
        imdb_id: Some("tt0095016".into()),
        ..ExternalIds::default()
    };
    let id = h.adopt("stirb langsam", 1988, ids).await;

    engine.match_adopted_at(now()).await.unwrap();

    let title = h.title(&id).await;
    assert_eq!(title.name, "Die Hard");
    assert_eq!(title.ids.tmdb_id, Some(562));
}

#[tokio::test]
async fn several_fits_wait_for_a_pick_and_take_one() {
    let h = Harness::new(1);
    let engine = h.engine();
    let registry = h.registry(&engine);
    let id = h.adopt("Halloween", 2007, ExternalIds::default()).await;

    engine.match_adopted_at(now()).await.unwrap();

    let title = h.title(&id).await;
    assert!(title.needs_pick, "{title:?}");
    assert_eq!(title.ids, ExternalIds::default(), "nothing guessed");
    let listed = call(&registry, "match_attempt_list", json!({}))
        .await
        .unwrap();
    assert_eq!(
        (&listed["adopted_waiting"], &listed["adopted_needs_pick"]),
        (&json!(1), &json!(1)),
        "{listed:#}"
    );
    let attempt = &listed["items"][0];
    assert_eq!(attempt["title_id"], id.as_str());
    assert_eq!(attempt["want_id"], Value::Null);
    assert_eq!(attempt["reason"], "2 results have this name and year");
    assert_eq!(attempt["candidates"].as_array().map(Vec::len), Some(2));
    assert!(attempt["file"]["path"].is_string(), "{attempt:#}");
    let picks = call(&registry, "match_attempt_list", json!({"needs_pick": true}))
        .await
        .unwrap();
    assert_eq!(picks["total"], 1, "{picks:#}");
    let not_found = call(&registry, "match_attempt_list", json!({"not_found": true}))
        .await
        .unwrap();
    assert_eq!(not_found["total"], 0, "a pick is not a miss: {not_found:#}");

    // Asking again only asks the same question: no second try, even a day later.
    engine.match_adopted_at(now() + 86_400).await.unwrap();
    let listed = call(&registry, "match_attempt_list", json!({}))
        .await
        .unwrap();
    assert_eq!(listed["items"][0]["attempts"], 1, "{listed:#}");

    let unpicked = call(&registry, "title_refresh", json!({"title_id": id})).await;
    assert!(unpicked.unwrap_err().contains("Conflict"));
    let picked = json!({"title_id": id, "tmdb_id": 2082});
    call(&registry, "title_refresh", picked).await.unwrap();
    let title = h.title(&id).await;
    assert_eq!((title.ids.tmdb_id, title.needs_pick), (Some(2082), false));
    let listed = call(&registry, "match_attempt_list", json!({}))
        .await
        .unwrap();
    assert_eq!(listed["items"], json!([]), "{listed:#}");
}

/// #265: title_refresh, before the worker gets to it, records the attempt with the mark, so
/// the On disk page has the candidates to pick from.
#[tokio::test]
async fn title_refresh_that_needs_a_pick_records_the_attempt() {
    let h = Harness::new(1);
    let engine = h.engine();
    let registry = h.registry(&engine);
    let id = h.adopt("Halloween", 2007, ExternalIds::default()).await;

    let unpicked = call(&registry, "title_refresh", json!({"title_id": id})).await;
    assert!(unpicked.unwrap_err().contains("Conflict"));

    assert!(h.title(&id).await.needs_pick);
    let picks = call(&registry, "match_attempt_list", json!({"needs_pick": true}))
        .await
        .unwrap();
    assert_eq!(picks["total"], 1, "{picks:#}");
    let candidates = &picks["items"][0]["candidates"];
    assert_eq!(candidates.as_array().map(Vec::len), Some(2), "{picks:#}");
}

/// The usual flow on a film the library already holds: title_search, then want_add with the
/// chosen ids. The Want is matched even though the adopted Title was waiting for a pick.
#[tokio::test]
async fn a_want_with_ids_on_a_title_waiting_for_a_pick_is_matched() {
    let h = Harness::new(1);
    let engine = h.engine();
    let id = h.adopt("Halloween", 2007, ExternalIds::default()).await;
    engine.match_adopted_at(now()).await.unwrap();
    assert!(h.title(&id).await.needs_pick);

    let bus = h.bus.clone();
    let added = h
        .store
        .call(move |c| {
            want::add(
                c,
                &bus,
                NewWant {
                    kind: Kind::Film,
                    name: "Halloween".into(),
                    year: Some(2007),
                    ids: ExternalIds {
                        tmdb_id: Some(2082),
                        ..ExternalIds::default()
                    },
                    scope: Scope::default(),
                    profile_id: ProfileId::new("hd"),
                },
                "local",
            )
        })
        .await
        .unwrap();
    assert_eq!(added.title.id, id, "the adopted Title is reused");

    engine.pace_at(now() + 1).await;

    let title = h.title(&id).await;
    assert!(title.poster.is_some(), "matched: {title:?}");
    assert_eq!((title.ids.tmdb_id, title.needs_pick), (Some(2082), false));
    // Matched, and its one Part is already on disk.
    let gone = h.store.call(move |c| want::get(c, &added.id)).await;
    assert!(gone.is_err(), "fulfilled: {gone:?}");
}

#[tokio::test]
async fn no_fit_leaves_it_as_it_is_with_the_reason() {
    let h = Harness::new(1);
    let engine = h.engine();
    let registry = h.registry(&engine);
    let id = h.adopt("Home Video", 2019, ExternalIds::default()).await;
    let before = h.title(&id).await;
    let at = now();

    engine.match_adopted_at(at).await.unwrap();
    // Not due again until the match backoff has passed.
    engine.match_adopted_at(at + 1).await.unwrap();

    assert_eq!(h.title(&id).await, before);
    let listed = call(&registry, "match_attempt_list", json!({}))
        .await
        .unwrap();
    let attempt = &listed["items"][0];
    assert_eq!(attempt["reason"], "the metadata source found nothing");
    assert_eq!(attempt["attempts"], 1, "{listed:#}");
    assert_eq!(attempt["not_found"], true, "{listed:#}");
    assert_eq!(listed["adopted_waiting"], 1);
    let not_found = json!({"not_found": true, "title_id": id});
    let not_found = call(&registry, "match_attempt_list", not_found)
        .await
        .unwrap();
    assert_eq!(not_found["total"], 1, "{not_found:#}");
    let picks = call(&registry, "match_attempt_list", json!({"needs_pick": true}))
        .await
        .unwrap();
    assert_eq!(picks["total"], 0, "{picks:#}");

    // #345: its only file gone, nobody is asked what it is; file_gone asks the rest.
    let gone_id = id.clone();
    h.store
        .call(move |c| {
            for part in want::parts(c, &gone_id)? {
                for file in media_file::live(c, &part.id)? {
                    media_file::mark_gone(c, &file.media_path_id, &[file.path])?;
                }
            }
            Ok(())
        })
        .await
        .unwrap();
    let not_found = call(&registry, "match_attempt_list", json!({"not_found": true}))
        .await
        .unwrap();
    assert_eq!(not_found["total"], 0, "{not_found:#}");
}

/// #255: a library of a thousand films fills in within minutes on the default budget, oldest
/// first, never faster than it, and a Want added meanwhile is matched at its own pace.
#[tokio::test]
async fn a_large_library_fills_in_within_minutes_and_wants_still_go_first() {
    let mut h = Harness::new(60);
    let mut titles = vec![film("Dune", 2021, 438_631, "tt1160419")];
    for n in 0..650 {
        let name = format!("Film {n}");
        titles.push(film(
            &name,
            2000,
            1_000_000 + n,
            &format!("tt{}", 9_000_000 + n),
        ));
    }
    h.catalogue = Arc::new(Uncached {
        source: FakeMetadataSource { titles },
        sent: AtomicU64::new(0),
    });
    let mut ids = Vec::new();
    for n in 0..650 {
        ids.push(
            h.adopt(&format!("Film {n}"), 2000, ExternalIds::default())
                .await,
        );
    }
    let waiting = || async {
        let progress = h.store.call(|c| want::adopted_progress(c)).await.unwrap();
        progress.waiting
    };
    let engine = h.engine();
    let at = now();

    let mut want = None;
    let mut done = None;
    for second in 0..=20 * 60 {
        engine.pace_at(at + second).await;
        engine.match_adopted_at(at + second).await.unwrap();
        if second == 60 {
            assert!(waiting().await > 500, "a burst, then the budget's pace");
            want = Some(h.want_dune().await);
        }
        if second == 60 + 70 {
            let want = want.clone().unwrap();
            let matched = h.store.call(move |c| want::get(c, &want)).await;
            assert!(matched.unwrap().matched, "the Want was not starved");
        }
        if second % 30 == 0 && waiting().await == 0 {
            done = Some(second);
            break;
        }
    }
    let done = done.expect("all matched within twenty minutes");
    // Two calls each (a search, then the film) at 100 a minute, after a burst of 10.
    assert!((12 * 60..=14 * 60).contains(&done), "matched at {done} s");
    let first = h.title(&ids[0]).await;
    assert_eq!(first.ids.tmdb_id, Some(1_000_000), "{first:?}");
}

/// #573: a source that pauses mid-library holds the rest only until the pause ends, spaced
/// by the budget, each asked once meanwhile; a name it does not know still backs off.
#[tokio::test]
async fn a_pause_holds_adopted_titles_until_it_ends_not_an_hour() {
    let mut h = Harness::new(60);
    let titles = (0..30)
        .map(|n| {
            film(
                &format!("Show {n}"),
                2000,
                2_000_000 + n,
                &format!("tt{}", 8_000_000 + n),
            )
        })
        .collect();
    let clock = Arc::new(AtomicI64::new(now()));
    let source = Arc::new(Pausing {
        source: FakeMetadataSource { titles },
        clock: clock.clone(),
        sent: AtomicU64::new(0),
        refused: AtomicU64::new(0),
        paused_until: AtomicI64::new(0),
    });
    h.catalogue = source.clone();
    let mut ids = Vec::new();
    for n in 0..30 {
        ids.push(
            h.adopt(&format!("Show {n}"), 2000, ExternalIds::default())
                .await,
        );
    }
    let unknown = h.adopt("Home Video", 2019, ExternalIds::default()).await;
    let waiting = || async {
        let progress = h.store.call(|c| want::adopted_progress(c)).await.unwrap();
        progress.waiting
    };
    let engine = h.engine();
    let at = now();

    let mut done = None;
    for second in 0..=10 * 60 {
        clock.store(at + second, Ordering::Relaxed);
        engine.match_adopted_at(at + second).await.unwrap();
        if done.is_none() && waiting().await == 1 {
            done = Some(second);
        }
    }
    let paused_at = source.paused_until.load(Ordering::Relaxed) - 60 - at;
    assert!((0..=5).contains(&paused_at), "paused at {paused_at} s");
    let done = done.expect("every show matched");
    // 25 shows of two calls each after the pause: a burst of 10, then 100 a minute.
    assert!(
        (paused_at + 60..=paused_at + 60 + 40).contains(&done),
        "matched at {done} s"
    );
    let refused = source.refused.load(Ordering::Relaxed);
    assert!(
        refused <= 26,
        "each held show asked once in the pause: {refused}"
    );
    for id in &ids {
        assert!(h.title(id).await.poster.is_some(), "{id} matched");
    }
    let listed = call(&h.registry(&engine), "match_attempt_list", json!({}))
        .await
        .unwrap();
    let attempt = &listed["items"][0];
    assert_eq!(attempt["title_id"], unknown.as_str(), "{listed:#}");
    assert_eq!(
        (&attempt["attempts"], &attempt["not_found"]),
        (&json!(1), &json!(true)),
        "a name the source does not know backs off: {listed:#}"
    );
}

/// Answers ten calls, then pauses for a minute and refuses as the HTTP client does, saying
/// how long is left. A refused call counts as sent, as `MetadataClient` counts it.
struct Pausing {
    source: FakeMetadataSource,
    /// The test's Unix seconds.
    clock: Arc<AtomicI64>,
    sent: AtomicU64,
    refused: AtomicU64,
    paused_until: AtomicI64,
}

impl Pausing {
    fn refused(&self) -> Option<OperationError> {
        let sent = self.sent.fetch_add(1, Ordering::Relaxed) + 1;
        let now = self.clock.load(Ordering::Relaxed);
        if sent == 11 {
            self.paused_until.store(now + 60, Ordering::Relaxed);
        }
        let left = self.paused_until.load(Ordering::Relaxed) - now;
        if left <= 0 {
            return None;
        }
        self.refused.fetch_add(1, Ordering::Relaxed);
        let mut error =
            OperationError::new(ErrorKind::Unavailable, "Skyhook asked Bowerbird to wait");
        error.retry_after = Some(Duration::from_secs(left.unsigned_abs()));
        Some(error)
    }
}

impl MetadataSource for Pausing {
    fn search<'a>(
        &'a self,
        query: &'a TitleQuery,
    ) -> BoxFuture<'a, Result<Vec<TitleMetadata>, OperationError>> {
        match self.refused() {
            Some(error) => Box::pin(std::future::ready(Err(error))),
            None => self.source.search(query),
        }
    }

    fn lookup<'a>(
        &'a self,
        kind: Kind,
        ids: &'a ExternalIds,
    ) -> BoxFuture<'a, Result<TitleMetadata, OperationError>> {
        match self.refused() {
            Some(error) => Box::pin(std::future::ready(Err(error))),
            None => self.source.lookup(kind, ids),
        }
    }

    fn requests_sent(&self) -> u64 {
        self.sent.load(Ordering::Relaxed)
    }
}

/// A source with no File cache: every answer is a request.
struct Uncached {
    source: FakeMetadataSource,
    sent: AtomicU64,
}

impl MetadataSource for Uncached {
    fn search<'a>(
        &'a self,
        query: &'a TitleQuery,
    ) -> BoxFuture<'a, Result<Vec<TitleMetadata>, OperationError>> {
        self.sent.fetch_add(1, Ordering::Relaxed);
        self.source.search(query)
    }

    fn lookup<'a>(
        &'a self,
        kind: Kind,
        ids: &'a ExternalIds,
    ) -> BoxFuture<'a, Result<TitleMetadata, OperationError>> {
        self.sent.fetch_add(1, Ordering::Relaxed);
        self.source.lookup(kind, ids)
    }

    fn requests_sent(&self) -> u64 {
        self.sent.load(Ordering::Relaxed)
    }
}

impl Harness {
    async fn want_dune(&self) -> bowerbird_core::id::WantId {
        let bus = self.bus.clone();
        let added = self
            .store
            .call(move |c| {
                let new = NewWant {
                    kind: Kind::Film,
                    name: "Dune".into(),
                    year: Some(2021),
                    ids: ExternalIds::default(),
                    scope: Scope::default(),
                    profile_id: ProfileId::new("hd"),
                };
                want::add(c, &bus, new, "local")
            })
            .await
            .unwrap();
        added.id
    }
}

/// #1049: a show matched to its namesake is matched to the right one. Files stay on the
/// Parts of the same number, an episode only the old entry had is skipped, a held one gets
/// a Warning, and the Want stays.
#[tokio::test]
async fn a_matched_show_is_matched_again_and_keeps_its_files_and_want() {
    let h = Harness::new(1);
    let engine = h.engine();
    let registry = h.registry(&engine);
    let held = [(1, 1), (1, 2), (3, 5)];
    let (id, parts) = h
        .store
        .call(move |c| {
            let (id, _) = want::title_for(
                c,
                Kind::Show,
                "Copper Street",
                None,
                &ExternalIds::default(),
            )?
            .unwrap();
            let mut parts = Vec::new();
            for (season, number) in held {
                let at = FileNumbering::Numbered(PartNumber { season, number });
                let part_id = want::show_part(c, &id, &at)?;
                c.execute(
                    "UPDATE part SET body = json_set(body, '$.state', 'available') WHERE id = ?1",
                    [&part_id],
                )?;
                common::hold(
                    c,
                    &part_id,
                    "tv",
                    &format!("Copper Street/Season {season}/S{season:02}E{number:02}.mkv"),
                    4,
                    r#"{"source":"web_dl","resolution":"1080p","modifier":null}"#,
                )?;
                parts.push(part_id);
            }
            Ok((id, parts))
        })
        .await
        .unwrap();
    let bus = h.bus.clone();
    let wanted = h
        .store
        .call(move |c| {
            want::add(
                c,
                &bus,
                NewWant {
                    kind: Kind::Show,
                    name: "Copper Street".into(),
                    year: None,
                    ids: ExternalIds::default(),
                    scope: Scope::default(),
                    profile_id: ProfileId::new("hd"),
                },
                "local",
            )
        })
        .await
        .unwrap();
    assert_eq!(wanted.title.id, id, "the adopted Title is reused");
    let matched = json!({"want_id": wanted.id, "tmdb_id": 7_001});
    call(&registry, "want_match", matched).await.unwrap();
    let mut events = h.bus.subscribe();

    let again = json!({"title_id": id, "tmdb_id": 7_002});
    let answer = call(&registry, "title_refresh", again).await.unwrap();

    let title = h.title(&id).await;
    assert_eq!(
        (title.name.as_str(), title.year, title.ids.tmdb_id),
        ("Copper Street", Some(2005), Some(7_002))
    );
    assert_eq!(title.profile_id, Some(ProfileId::new("hd")));
    let want_id = wanted.id.clone();
    let want = h.store.call(move |c| want::get(c, &want_id)).await.unwrap();
    assert!(want.matched, "the Want stays: {want:?}");
    let title_id = id.clone();
    let after = h
        .store
        .call(move |c| want::parts(c, &title_id))
        .await
        .unwrap();
    let at = |season, number| {
        after
            .iter()
            .find(|part| (part.season, part.number) == (Some(season), Some(number)))
            .unwrap()
    };
    assert_eq!((&at(1, 1).id, &at(1, 2).id), (&parts[0], &parts[1]));
    assert_eq!(at(1, 1).state.as_str(), "available");
    assert_eq!(
        at(1, 3).state.as_str(),
        "skipped",
        "only the 1963 show has it"
    );
    assert_eq!(at(2, 1).state.as_str(), "missing", "the 2005 show's own");
    assert_eq!(answer["refreshed"][0]["unlisted"], json!([parts[2]]));
    let warnings = h.store.call(|c| warning::list(c)).await.unwrap();
    let unlisted: Vec<_> = warnings
        .iter()
        .filter(|w| w.kind == WarningKind::PartsUnlisted)
        .collect();
    assert_eq!(unlisted.len(), 1, "{warnings:?}");
    assert!(
        unlisted[0].message.contains("does not list: S03E05"),
        "{}",
        unlisted[0].message
    );
    let changes: Vec<String> = std::iter::from_fn(|| events.try_recv().ok())
        .filter_map(|logged| match logged.event {
            Event::TitleChanged { change, .. } => Some(change),
            _ => None,
        })
        .collect();
    assert_eq!(changes, ["matched again, was Copper Street (1963)"]);

    let same = json!({"title_id": id, "tmdb_id": 7_002});
    let refused = call(&registry, "title_refresh", same).await.unwrap_err();
    assert!(refused.contains("Conflict"), "{refused}");

    let downloading = at(2, 1).id.clone();
    h.store
        .call(move |c| {
            c.execute(
                "UPDATE part SET body = json_set(body, '$.state', 'downloading') WHERE id = ?1",
                [&downloading],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    let back = json!({"title_id": id, "tmdb_id": 7_001});
    let refused = call(&registry, "title_refresh", back).await.unwrap_err();
    assert!(refused.contains("download under way"), "{refused}");
}
