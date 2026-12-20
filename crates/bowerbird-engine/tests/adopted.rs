//! Titles a Library scan adopted get their metadata from the worker, as a Want's would.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

mod common;

use std::sync::Arc;
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::time::Duration;

use bowerbird_core::fake::{FakeMetadataSource, LongNameMissingSource};
use bowerbird_core::id::{ProfileId, TitleId};
use bowerbird_core::plugin::{
    MetadataSource, PartMetadata, Rating, ReleaseDates, TitleFacts, TitleMetadata, TitleQuery,
};
use bowerbird_core::title::comparable;
use bowerbird_core::{
    CallContext, Caller, ErrorKind, Event, ExternalIds, FileNumbering, Kind, Namesakes,
    OperationError, PartNumber, Registry, Scope, Tag, Title, WarningKind,
};
use bowerbird_engine::{Engine, EngineSettings, Plugins};
use bowerbird_library::media_file;
use bowerbird_wants::want::{self, NewWant};
use bowerbird_wants::warning;
use common::{Uncached, World, now};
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
            genres: vec!["Science Fiction".into(), "Adventure".into()],
            rating: Rating::out_of_ten(7.8, 1200),
            ..TitleFacts::default()
        },
        orders: Vec::new(),
        language_names: Vec::new(),
    }
}

fn unrated(mut title: TitleMetadata) -> TitleMetadata {
    title.facts.rating = None;
    title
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
        orders: Vec::new(),
        language_names: Vec::new(),
    }
}

/// Two films called Dune years apart; two called Halloween the same year; Die Hard, which
/// an IMDb id finds whatever the file is called; two shows called Copper Street.
fn catalog() -> Arc<dyn MetadataSource> {
    Arc::new(FakeMetadataSource {
        titles: vec![
            film("Dune", 2021, 438_631, "tt1160419"),
            film("Dune", 1984, 841, "tt0087182"),
            film("Halloween", 2007, 2082, "tt0373883"),
            film("Halloween", 2007, 900_001, "tt9000001"),
            film("Die Hard", 1988, 562, "tt0095016"),
            unrated(film("Night Raid Second Strike", 2024, 900_002, "tt9000002")),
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
    catalog: Arc<dyn MetadataSource>,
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
            catalog: catalog(),
        }
    }

    /// A fresh Engine over the same store, as after a restart.
    fn engine(&self) -> Engine {
        let plugins = Plugins {
            metadata_source: self.catalog.clone(),
            download_client: Arc::new(|| None),
            ..self.world.plugins()
        };
        self.world.engine(self.settings.clone(), plugins)
    }

    fn registry(&self, engine: &Engine) -> Registry {
        let mut registry = Registry::default();
        bowerbird_engine::register(&mut registry, engine, &self.store).unwrap();
        bowerbird_metadata::register(
            &mut registry,
            &self.catalog,
            &self.store,
            &self.bus,
            &self.library_config,
            &bowerbird_cache::Caches::new("cache".into()),
            &bowerbird_wants::testing::served(),
            bowerbird_core::Mode::Active,
            &bowerbird_wants::testing::no_refresh_queue(),
        )
        .unwrap();
        registry
    }

    /// As a scan adopts a film: a Title by name and year, its Part, a file on disk.
    async fn adopt(&self, name: &str, year: u16, ids: ExternalIds) -> TitleId {
        self.adopt_from(name, Some(year), ids, false).await
    }

    /// [`Self::adopt`], with no year, or with `ids` read from the folder's name.
    async fn adopt_from(
        &self,
        name: &str,
        year: Option<u16>,
        ids: ExternalIds,
        from_folder: bool,
    ) -> TitleId {
        let dated = year.map(|y| format!(" ({y})")).unwrap_or_default();
        let id = if from_folder { " [id]" } else { "" };
        let path = format!("{name}{dated}{id}/{name}.mkv");
        self.adopt_at(name, year, ids, from_folder, &path).await
    }

    async fn adopt_at(
        &self,
        name: &str,
        year: Option<u16>,
        ids: ExternalIds,
        from_folder: bool,
        path: &str,
    ) -> TitleId {
        let (name, path) = (name.to_owned(), path.to_owned());
        self.store
            .call(move |c| {
                let found = if from_folder {
                    want::title_for_folder_id(c, Kind::Film, &name, year, &ids)?
                } else {
                    want::title_for(c, Kind::Film, &name, year, &ids)?
                };
                let (title_id, _) = found.unwrap();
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

#[tokio::test]
async fn a_lookup_keeps_the_genre_and_rating_and_title_get_and_title_list_serve_them() {
    let h = Harness::new(1);
    let engine = h.engine();
    let film = h.adopt("dune", 2021, ExternalIds::default()).await;
    let unrated = h
        .adopt("Night Raid Second Strike", 2024, ExternalIds::default())
        .await;

    engine.match_adopted_at(now()).await.unwrap();

    let registry = h.registry(&engine);
    let got = call(&registry, "title_get", json!({"title_id": film}))
        .await
        .unwrap();
    assert_eq!(got["title"]["genre"], "Science Fiction", "{got}");
    assert_eq!(got["title"]["rating"], 7.8, "{got}");
    let listed = call(&registry, "title_list", json!({})).await.unwrap();
    let served = |id: &TitleId| {
        listed["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|item| item["title"]["id"] == id.as_str())
            .unwrap()["title"]
            .clone()
    };
    assert_eq!(served(&film)["genre"], "Science Fiction", "{listed}");
    assert_eq!(served(&film)["rating"], 7.8, "{listed}");
    let none = served(&unrated);
    assert!(
        none.get("rating").is_none(),
        "a source with no score: {none}"
    );
}

/// #2203: the genre and rating come from the search; no lookup is sent.
#[tokio::test]
async fn a_search_answered_whole_serves_its_genre_and_rating_in_title_list() {
    let source = Arc::new(Uncached::searching_whole(catalog()));
    let mut h = Harness::new(1);
    h.catalog = source.clone();
    let engine = h.engine();
    let film = h.adopt("dune", 2021, ExternalIds::default()).await;

    engine.match_adopted_at(now()).await.unwrap();

    assert_eq!(source.requests_sent(), 1, "one search, no lookup");
    let listed = call(&h.registry(&engine), "title_list", json!({}))
        .await
        .unwrap();
    let served = &listed["items"][0]["title"];
    assert_eq!(served["id"], film.as_str(), "{listed}");
    assert_eq!(served["genre"], "Science Fiction", "{listed}");
    assert_eq!(served["rating"], 7.8, "{listed}");
}

/// #1032: the folder's name finds nothing; the file's finds the film.
#[tokio::test]
async fn a_folder_name_that_finds_nothing_tries_the_files() {
    let h = Harness::new(1);
    let engine = h.engine();
    let path = "Night Raid 2 ()/Night Raid Second Strike (2024).mkv";
    let id = h
        .adopt_at(
            "Night Raid 2",
            Some(2024),
            ExternalIds::default(),
            false,
            path,
        )
        .await;

    engine.match_adopted_at(now()).await.unwrap();

    let title = h.title(&id).await;
    assert_eq!(title.name, "Night Raid Second Strike");
    assert_eq!(title.ids.tmdb_id, Some(900_002), "{title:?}");
}

/// #2023: the source finds nothing for the folder's whole name, and finds it by its start.
#[tokio::test]
async fn a_long_show_name_is_matched_by_its_start_at_one_more_call() {
    let long = "Night Kitchen with Ada Vale";
    let source = Arc::new(LongNameMissingSource {
        titles: FakeMetadataSource {
            titles: vec![
                show("Night Kitchen", 2019, 8_001, &[(1, 1)]),
                show(long, 2019, 8_002, &[(1, 1), (1, 2)]),
            ],
        },
        ..LongNameMissingSource::default()
    });
    let h = Harness {
        catalog: source.clone(),
        ..Harness::new(1)
    };
    let engine = h.engine();
    let id = h
        .store
        .call(move |c| {
            let (id, _) =
                want::title_for(c, Kind::Show, long, None, &ExternalIds::default())?.unwrap();
            let at = FileNumbering::Numbered(PartNumber {
                season: 1,
                number: 1,
            });
            let part_id = want::show_part(c, &id, &at)?;
            common::hold(
                c,
                &part_id,
                "tv",
                &format!("{long}/Season 1/S01E01.mkv"),
                4,
                r#"{"source":"web_dl","resolution":"1080p","modifier":null}"#,
            )?;
            Ok(id)
        })
        .await
        .unwrap();

    engine.match_adopted_at(now()).await.unwrap();

    let title = h.title(&id).await;
    assert_eq!(
        (title.ids.tmdb_id, title.needs_pick),
        (Some(8_002), false),
        "{title:?}"
    );
    assert_eq!(
        source.requests_sent(),
        3,
        "the whole name, its start, the lookup"
    );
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

/// #1042: the source lists the best-known first, so an exact tie of name and year takes it
/// and says so.
#[tokio::test]
async fn an_exact_tie_takes_the_sources_first() {
    let h = Harness::new(1);
    let engine = h.engine();
    let id = h.adopt("Halloween", 2007, ExternalIds::default()).await;
    let mut events = h.bus.subscribe();

    engine.match_adopted_at(now()).await.unwrap();

    let title = h.title(&id).await;
    assert_eq!((title.ids.tmdb_id, title.needs_pick), (Some(2082), false));
    assert_eq!(title.namesakes, Some(Namesakes { place: 1, of: 2 }));
    let logged = events.recv().await.unwrap();
    // An Event holds no Described text (#2150).
    let named = Title {
        poster: None,
        genre: None,
        rating: None,
        ..title
    };
    assert_eq!(
        logged.event,
        Event::TitleChanged {
            by: None,
            title: named,
            change: "matched: 1 of 2 with this name and year".into(),
        }
    );
}

/// A film with no year that fits several still needs a match; title_refresh records the
/// attempt with the mark, so the Unmatched tab has the candidates to pick from (#265).
#[tokio::test]
async fn a_film_with_no_year_waits_for_a_match_and_takes_one() {
    let h = Harness::new(1);
    let engine = h.engine();
    let registry = h.registry(&engine);
    let id = h
        .adopt_from("Dune", None, ExternalIds::default(), false)
        .await;

    let unpicked = call(&registry, "title_refresh", json!({"title_id": id})).await;
    assert!(unpicked.unwrap_err().contains("Conflict"));

    assert!(h.title(&id).await.needs_pick);
    let picks = call(&registry, "match_attempt_list", json!({"needs_pick": true}))
        .await
        .unwrap();
    assert_eq!(picks["total"], 1, "{picks:#}");
    let attempt = &picks["items"][0];
    assert_eq!(attempt["reason"], "2 results have this name");
    assert_eq!(attempt["candidates"].as_array().map(Vec::len), Some(2));

    // Asking again only asks the same question: no second try, even a day later.
    engine.match_adopted_at(now() + 86_400).await.unwrap();
    let listed = call(&registry, "match_attempt_list", json!({}))
        .await
        .unwrap();
    assert_eq!(listed["items"][0]["attempts"], 1, "{listed:#}");

    let picked = json!({"title_id": id, "tmdb_id": 841});
    call(&registry, "title_refresh", picked).await.unwrap();
    let title = h.title(&id).await;
    assert_eq!((title.ids.tmdb_id, title.needs_pick), (Some(841), false));
}

/// #1042: wanting the second of an exact tie by its id makes it its own Title, placed second,
/// so its folder will carry the id.
#[tokio::test]
async fn a_want_for_the_second_of_a_tie_is_its_own_title_placed_second() {
    let h = Harness::new(1);
    let engine = h.engine();
    let first = h.adopt("Halloween", 2007, ExternalIds::default()).await;
    engine.match_adopted_at(now()).await.unwrap();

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
                        tmdb_id: Some(900_001),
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
    assert_ne!(added.title.id, first, "the first is another film");

    engine.pace_at(now() + 1).await;

    let title = h.title(&added.title.id).await;
    assert_eq!(title.ids.tmdb_id, Some(900_001), "matched: {title:?}");
    assert_eq!(title.namesakes, Some(Namesakes { place: 2, of: 2 }));
}

/// #1042: a folder's id is matched by a lookup, then placed by one search, beside a plain
/// folder of the same name and year, which takes the source's first.
#[tokio::test]
async fn a_folder_id_is_looked_up_and_placed_and_the_plain_folder_takes_the_first() {
    let mut h = Harness::new(1);
    let source = Arc::new(Uncached::new(Arc::new(FakeMetadataSource {
        titles: vec![
            film("Halloween", 2007, 2082, "tt0373883"),
            film("Halloween", 2007, 900_001, "tt9000001"),
        ],
    })));
    h.catalog = source.clone();
    let engine = h.engine();
    let plain = h.adopt("Halloween", 2007, ExternalIds::default()).await;
    engine.match_adopted_at(now()).await.unwrap();
    assert_eq!(h.title(&plain).await.ids.tmdb_id, Some(2082));

    let ids = ExternalIds {
        tmdb_id: Some(900_001),
        ..ExternalIds::default()
    };
    let named = h.adopt_from("Halloween", Some(2007), ids, true).await;
    assert_ne!(named, plain, "a Title of its own");
    let before = source.requests_sent();
    engine.match_adopted_at(now() + 1).await.unwrap();

    assert_eq!(source.requests_sent() - before, 2, "a lookup and a search");
    let title = h.title(&named).await;
    assert_eq!(title.ids.tmdb_id, Some(900_001), "{title:?}");
    assert_eq!(title.namesakes, Some(Namesakes { place: 2, of: 2 }));
    assert!(title.poster.is_some(), "matched: {title:?}");
}

/// #1042: an id the source does not know is a question, with the source's reason.
#[tokio::test]
async fn a_folder_id_the_source_does_not_know_says_so() {
    let h = Harness::new(1);
    let engine = h.engine();
    let registry = h.registry(&engine);
    let ids = ExternalIds {
        tmdb_id: Some(404),
        ..ExternalIds::default()
    };
    let id = h.adopt("Halloween", 2007, ids).await;

    engine.match_adopted_at(now()).await.unwrap();

    assert_eq!(h.title(&id).await.ids.tmdb_id, Some(404), "nothing guessed");
    let listed = call(&registry, "match_attempt_list", json!({}))
        .await
        .unwrap();
    let attempt = &listed["items"][0];
    assert_eq!(attempt["title_id"], id.as_str(), "{listed:#}");
    assert!(
        attempt["reason"].as_str().is_some_and(|r| !r.is_empty()),
        "{listed:#}"
    );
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

/// #2870: an older build left `metadata_at` on "Glass Orchard Bonus Disc" and no id. It is not
/// matched: it waits, and the worker tries it again.
#[tokio::test]
async fn an_adopted_title_with_no_id_is_retried_and_counted_waiting() {
    let h = Harness::new(1);
    let engine = h.engine();
    let registry = h.registry(&engine);
    let id = h
        .adopt("Glass Orchard Bonus Disc", 2019, ExternalIds::default())
        .await;
    let stamped = id.clone();
    h.store
        .call(move |c| {
            c.execute(
                "UPDATE title SET body = json_set(body, '$.metadata_at', '2026-12-14T00:00:00Z')
                 WHERE id = ?1",
                [&stamped],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    let listed = call(&registry, "match_attempt_list", json!({}))
        .await
        .unwrap();
    assert_eq!(listed["adopted_waiting"], 1, "{listed:#}");

    engine.match_adopted_at(now()).await.unwrap();

    let listed = call(&registry, "match_attempt_list", json!({}))
        .await
        .unwrap();
    assert_eq!(listed["items"][0]["title_id"], id.as_str(), "{listed:#}");
    assert_eq!(
        listed["items"][0]["reason"],
        "the metadata source found nothing"
    );
    assert_eq!(listed["adopted_waiting"], 1, "{listed:#}");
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
    h.catalog = Arc::new(Uncached::new(Arc::new(FakeMetadataSource { titles })));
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
    h.catalog = source.clone();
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

impl Harness {
    async fn want_dune(&self) -> bowerbird_core::id::WantId {
        self.want_film("Dune", 2021).await.id
    }

    async fn want_film(&self, name: &'static str, year: u16) -> bowerbird_core::Want {
        let bus = self.bus.clone();
        self.store
            .call(move |c| {
                let new = NewWant {
                    kind: Kind::Film,
                    name: name.into(),
                    year: Some(year),
                    ids: ExternalIds::default(),
                    scope: Scope::default(),
                    profile_id: ProfileId::new("hd"),
                };
                want::add(c, &bus, new, "local")
            })
            .await
            .unwrap()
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

/// #1186: `title_refresh` without an id matches an adopted show as the worker does, by the
/// episodes it holds: only the second Copper Street the source lists has S02E01.
#[tokio::test]
async fn title_refresh_matches_an_adopted_show_by_its_episodes_on_disk() {
    let h = Harness::new(1);
    let engine = h.engine();
    let registry = h.registry(&engine);
    let held = [(1, 1), (2, 1)];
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

    let answer = call(&registry, "title_refresh", json!({"title_id": id}))
        .await
        .unwrap();

    let title = h.title(&id).await;
    assert_eq!(
        (title.year, title.ids.tmdb_id, title.needs_pick),
        (Some(2005), Some(7_002), false)
    );
    assert_eq!(answer["refreshed"][0]["title_id"], json!(id));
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
    assert_eq!((&at(1, 1).id, &at(2, 1).id), (&parts[0], &parts[1]));
    assert_eq!(at(2, 1).state.as_str(), "available");
    assert_eq!(at(1, 2).state.as_str(), "skipped", "not on disk");
}

/// #1186: the folder's name finds nothing, so `title_refresh` without an id tries the
/// files' name, as the worker does.
#[tokio::test]
async fn title_refresh_tries_an_adopted_titles_files() {
    let h = Harness::new(1);
    let engine = h.engine();
    let registry = h.registry(&engine);
    let path = "Night Raid 2 ()/Night Raid Second Strike (2024).mkv";
    let id = h
        .adopt_at(
            "Night Raid 2",
            Some(2024),
            ExternalIds::default(),
            false,
            path,
        )
        .await;

    call(&registry, "title_refresh", json!({"title_id": id}))
        .await
        .unwrap();

    let title = h.title(&id).await;
    assert_eq!(title.name, "Night Raid Second Strike");
    assert_eq!(title.ids.tmdb_id, Some(900_002), "{title:?}");
}

/// Searches as TMDB does: a film is found by its name or an alias, and the answer lists no
/// aliases; only a lookup does (#2362).
struct AliasesOnLookup(Vec<TitleMetadata>);

impl MetadataSource for AliasesOnLookup {
    fn search<'a>(
        &'a self,
        query: &'a TitleQuery,
    ) -> BoxFuture<'a, Result<Vec<TitleMetadata>, OperationError>> {
        let asked = comparable(&query.name);
        let found = (self.0.iter())
            .filter(|t| t.kind == query.kind && query.year.is_none_or(|y| t.year == Some(y)))
            .filter(|t| {
                (std::iter::once(&t.name).chain(&t.aliases)).any(|n| comparable(n) == asked)
            })
            .map(|t| TitleMetadata {
                aliases: Vec::new(),
                ..t.clone()
            })
            .collect();
        Box::pin(std::future::ready(Ok(found)))
    }

    fn lookup<'a>(
        &'a self,
        kind: Kind,
        ids: &'a ExternalIds,
    ) -> BoxFuture<'a, Result<TitleMetadata, OperationError>> {
        let found = (self.0.iter())
            .find(|t| t.kind == kind && t.ids.tmdb_id == ids.tmdb_id)
            .cloned()
            .ok_or_else(|| OperationError::new(ErrorKind::NotFound, "no such id"));
        Box::pin(std::future::ready(found))
    }

    fn requests_sent(&self) -> u64 {
        0
    }
}

fn aliased(name: &str, year: u16, tmdb_id: u64, aliases: &[&str]) -> TitleMetadata {
    TitleMetadata {
        aliases: aliases.iter().map(|&a| a.into()).collect(),
        ..film(name, year, tmdb_id, &format!("tt{tmdb_id:07}"))
    }
}

/// A Harness over `catalog` whose scan took in one film file, `file`, and the one Title it
/// made.
async fn scanned(catalog: Arc<dyn MetadataSource>, file: &str) -> (Harness, TitleId) {
    let h = Harness {
        catalog,
        ..Harness::new(1)
    };
    let path = h.path(format!("films/{file}"));
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, b"video").unwrap();
    h.engine().scan_library().await.unwrap().unwrap();
    let id = only_title(&h).await;
    (h, id)
}

async fn only_title(h: &Harness) -> TitleId {
    let ids: Vec<TitleId> = h
        .store
        .call(|c| {
            let mut statement = c.prepare("SELECT id FROM title")?;
            let ids = statement.query_map([], |row| row.get(0))?;
            Ok(ids.collect::<Result<_, _>>()?)
        })
        .await
        .unwrap();
    let [id] = <[TitleId; 1]>::try_from(ids).unwrap();
    id
}

const SPECIAL: &str = "Live Special Ada Vale (2020).mp4";

/// [`SPECIAL`] names the 2020 film by its alternative title, and the 2016 one by its own.
fn ada_vale() -> Vec<TitleMetadata> {
    vec![
        aliased(
            "Ada Vale: Live Special",
            2020,
            3_001,
            &["Live Special Ada Vale"],
        ),
        aliased("Live Special Ada Vale", 2016, 3_002, &[]),
    ]
}

/// #2362: a file named exactly as an alternative title of the one result of its year
/// matches that result, though the search answer lists no alternative titles.
#[tokio::test]
async fn a_lone_alternative_title_of_the_year_matches() {
    let (h, id) = scanned(Arc::new(AliasesOnLookup(ada_vale())), SPECIAL).await;
    let engine = h.engine();

    engine.match_adopted_at(now()).await.unwrap();

    let title = h.title(&id).await;
    assert_eq!(
        (title.ids.tmdb_id, title.needs_pick),
        (Some(3_001), false),
        "{title:?}"
    );
    let listed = call(&h.registry(&engine), "match_attempt_list", json!({}))
        .await
        .unwrap();
    assert_eq!(listed["total"], 0, "{listed:#}");
}

/// #2362: two results of the year with the file's name as an alternative title stay a
/// question listing both; the search found them, so it is not `not_found`.
#[tokio::test]
async fn two_alternative_titles_of_the_year_stay_unmatched_and_list_both() {
    let titles = vec![
        aliased("Harbor Lights", 2020, 3_011, &["Lights Over the Harbor"]),
        aliased(
            "The Harbor Lights",
            2020,
            3_012,
            &["Lights Over the Harbor"],
        ),
    ];
    let (h, id) = scanned(
        Arc::new(AliasesOnLookup(titles)),
        "Lights Over the Harbor (2020).mkv",
    )
    .await;
    let engine = h.engine();
    let registry = h.registry(&engine);

    engine.match_adopted_at(now()).await.unwrap();

    let title = h.title(&id).await;
    assert_eq!(
        (title.ids.tmdb_id, title.needs_pick),
        (None, true),
        "{title:?}"
    );
    let picks = call(&registry, "match_attempt_list", json!({"needs_pick": true}))
        .await
        .unwrap();
    let attempt = &picks["items"][0];
    assert_eq!(attempt["not_found"], false, "{picks:#}");
    let listed: Vec<&Value> = (attempt["candidates"].as_array().unwrap().iter())
        .map(|c| &c["ids"]["tmdb_id"])
        .collect();
    assert_eq!(listed, [&json!(3_011), &json!(3_012)], "{picks:#}");
    let not_found = call(&registry, "match_attempt_list", json!({"not_found": true}))
        .await
        .unwrap();
    assert_eq!(not_found["total"], 0, "{not_found:#}");
}

/// [`AliasesOnLookup`] whose lookups list no alternative titles until it `learns`: a miss
/// recorded before the source, or Bowerbird, could tell the name was one (#2405).
struct LearnsAliases {
    source: AliasesOnLookup,
    learned: std::sync::atomic::AtomicBool,
}

impl LearnsAliases {
    fn learns(&self) {
        self.learned.store(true, Ordering::Relaxed);
    }
}

impl MetadataSource for LearnsAliases {
    fn search<'a>(
        &'a self,
        query: &'a TitleQuery,
    ) -> BoxFuture<'a, Result<Vec<TitleMetadata>, OperationError>> {
        self.source.search(query)
    }

    fn lookup<'a>(
        &'a self,
        kind: Kind,
        ids: &'a ExternalIds,
    ) -> BoxFuture<'a, Result<TitleMetadata, OperationError>> {
        let learned = self.learned.load(Ordering::Relaxed);
        Box::pin(async move {
            let mut found = self.source.lookup(kind, ids).await?;
            if !learned {
                found.aliases.clear();
            }
            Ok(found)
        })
    }

    fn requests_sent(&self) -> u64 {
        0
    }
}

const HOUR: i64 = 3_600;

/// A Harness whose scan took in [`SPECIAL`] while its source could not tell the name was
/// the 2020 film's alternative title, and whose worker missed it six times, at each wait's
/// end: the next try is a day after the last. Returns when that was.
async fn missed_six_times() -> (Harness, Arc<LearnsAliases>, TitleId, i64) {
    let source = Arc::new(LearnsAliases {
        source: AliasesOnLookup(ada_vale()),
        learned: false.into(),
    });
    let (h, id) = scanned(source.clone(), SPECIAL).await;
    let engine = h.engine();
    let mut at = now();
    for wait in [0, 1, 2, 4, 8, 16] {
        at += wait * HOUR;
        engine.match_adopted_at(at).await.unwrap();
    }
    let listed = call(&h.registry(&engine), "match_attempt_list", json!({}))
        .await
        .unwrap();
    assert_eq!(listed["items"][0]["attempts"], 6, "{listed:#}");
    assert_eq!(h.title(&id).await.ids.tmdb_id, None, "missed");
    (h, source, id, at)
}

/// A Want for the 2020 film, matched, its Part holding `file` when given.
async fn want_the_special(h: &Harness, registry: &Registry, file: Option<&str>) -> TitleId {
    let wanted = h.want_film("Ada Vale: Live Special", 2020).await;
    let matched = json!({"want_id": wanted.id, "tmdb_id": 3_001});
    call(registry, "want_match", matched).await.unwrap();
    let title_id = wanted.title.id.clone();
    if let Some(file) = file.map(str::to_owned) {
        let id = title_id.clone();
        h.store
            .call(move |c| {
                let part_id = want::film_part(c, &id)?;
                c.execute(
                    "UPDATE part SET body = json_set(body, '$.state', 'available') WHERE id = ?1",
                    [&part_id],
                )?;
                common::hold(
                    c,
                    &part_id,
                    "films",
                    &file,
                    4,
                    r#"{"source":"web_dl","resolution":"1080p","modifier":null}"#,
                )
            })
            .await
            .unwrap();
    }
    title_id
}

/// #2405: a miss recorded before the source could tell the name was an alternative title is
/// asked again when its wait ends, at most a day after the last try. A scan asks nothing.
#[tokio::test]
async fn a_recorded_miss_is_asked_again_when_its_wait_ends_not_at_a_scan() {
    let (h, source, id, last) = missed_six_times().await;
    source.learns();
    let engine = h.engine();

    engine.scan_library().await.unwrap().unwrap();
    engine.match_adopted_at(last + 60).await.unwrap();
    assert_eq!(h.title(&id).await.ids.tmdb_id, None, "still waiting");
    engine.match_adopted_at(last + 24 * HOUR).await.unwrap();

    let title = h.title(&id).await;
    assert_eq!(
        (title.name.as_str(), title.ids.tmdb_id),
        ("Ada Vale: Live Special", Some(3_001)),
        "{title:?}"
    );
    let listed = call(&h.registry(&engine), "match_attempt_list", json!({}))
        .await
        .unwrap();
    assert_eq!(listed["total"], 0, "{listed:#}");
}

/// #2405, 8.17: the film a recorded miss turns out to be is already held, with no file of
/// its own; the asked-again match joins it, so the Library holds one Title for the film.
#[tokio::test]
async fn a_recorded_miss_joins_the_film_held_without_a_file() {
    let (h, source, adopted, last) = missed_six_times().await;
    let engine = h.engine();
    let registry = h.registry(&engine);
    let wanted = want_the_special(&h, &registry, None).await;
    source.learns();

    engine.match_adopted_at(last + 24 * HOUR).await.unwrap();

    assert_eq!(only_title(&h).await, wanted, "{adopted} joined it");
    assert!(h.open_warnings(WarningKind::NotMerged).await.is_empty());
}

/// #2405, 8.17: both hold a file for the film, so the asked-again match keeps them two; the
/// scan's Title stays unmatched under the one `not_merged` a person's pick raised.
#[tokio::test]
async fn a_recorded_miss_of_a_film_held_with_its_own_file_stays_apart_under_one_not_merged() {
    let (h, source, adopted, last) = missed_six_times().await;
    let engine = h.engine();
    let registry = h.registry(&engine);
    let film_file = "Ada Vale Live Special (2020)/Ada Vale Live Special (2020).mkv";
    let wanted = want_the_special(&h, &registry, Some(film_file)).await;
    let pick = json!({"title_id": adopted, "tmdb_id": 3_001});
    let refused = call(&registry, "title_refresh", pick).await.unwrap_err();
    assert!(refused.contains("both hold or fetch"), "{refused}");
    source.learns();

    engine.match_adopted_at(last + 24 * HOUR).await.unwrap();

    assert_eq!(h.title(&adopted).await.ids.tmdb_id, None);
    assert_eq!(h.title(&wanted).await.ids.tmdb_id, Some(3_001));
    let open = h.open_warnings(WarningKind::NotMerged).await;
    assert_eq!(open.len(), 1, "{open:?}");
    let named: Vec<&TitleId> = open[0].titles.iter().map(|title| &title.id).collect();
    assert_eq!(
        (open[0].title.as_ref().map(|title| &title.id), named),
        (Some(&adopted), vec![&wanted])
    );
    let listed = call(
        &registry,
        "match_attempt_list",
        json!({"title_id": adopted}),
    )
    .await
    .unwrap();
    let attempt = &listed["items"][0];
    assert_eq!(attempt["attempts"], 7, "the worker asked: {listed:#}");
    assert!(
        (attempt["reason"].as_str()).is_some_and(|r| r.contains("both hold")),
        "{listed:#}"
    );
}
