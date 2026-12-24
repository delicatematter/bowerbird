//! Titles a Library scan adopted get their metadata from the worker, as a Want's would.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

use crate::common;

use std::ops::Deref;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};
use std::time::Duration;

use bowerbird_core::fake::{FakeMetadataSource, LongNameMissingSource};
use bowerbird_core::id::{PartId, ProfileId, TitleId};
use bowerbird_core::plugin::{
    MetadataSource, PartMetadata, Rating, ReleaseDates, TitleFacts, TitleMetadata, TitleQuery,
};
use bowerbird_core::title::comparable;
use bowerbird_core::{
    ErrorKind, Event, ExternalIds, FileNumbering, Kind, Namesakes, OperationError, Part,
    PartNumber, PartState, Registry, Scope, Tag, Title, Want, WarningKind,
};
use bowerbird_engine::EngineSettings;
use bowerbird_library::media_file;
use bowerbird_wants::want::{self, NewWant};
use common::{DAY, Rig, Uncached, World, now};
use futures::future::BoxFuture;
use serde_json::{Value, json};

const HOUR: i64 = 3_600;
/// A held file's quality.
const WEB_1080P: &str = r#"{"source":"web_dl","resolution":"1080p","modifier":null}"#;

fn film(name: &str, year: u16, tmdb_id: u64, imdb_id: &str) -> TitleMetadata {
    TitleMetadata {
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
        facts: TitleFacts {
            genres: vec!["Science Fiction".into(), "Adventure".into()],
            rating: Rating::out_of_ten(7.8, 1200),
            ..TitleFacts::default()
        },
        ..TitleMetadata::new(Kind::Film, name, Some(year))
    }
}

fn unrated(mut title: TitleMetadata) -> TitleMetadata {
    title.facts.rating = None;
    title
}

/// A show whose episodes are `(season, number)`, each aired in `year`.
fn show(name: &str, year: u16, tmdb_id: u64, episodes: &[(u32, u32)]) -> TitleMetadata {
    TitleMetadata {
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
        ..TitleMetadata::new(Kind::Show, name, Some(year))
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
    rig: Rig,
    source: Arc<dyn MetadataSource>,
}

impl Deref for Harness {
    type Target = Rig;

    fn deref(&self) -> &Rig {
        &self.rig
    }
}

impl Harness {
    /// Over [`catalog`], a second apart.
    fn new() -> Self {
        Self::over(catalog(), 1)
    }

    /// `start_spacing_seconds` apart, as many per poll as `poll_interval_seconds` allows.
    fn over(source: Arc<dyn MetadataSource>, start_spacing_seconds: u64) -> Self {
        let world = World::new();
        let settings = EngineSettings {
            start_spacing_seconds,
            ..world.settings()
        };
        let rig = Rig::with_settings(world, settings, json!({}), |plugins| {
            plugins.metadata_source = source.clone();
            plugins.download_client = Arc::new(|| None);
        });
        Self { rig, source }
    }

    /// The engine's operations and the metadata area's.
    fn registry(&self) -> Registry {
        let mut registry = self.rig.registry();
        bowerbird_metadata::register(
            &mut registry,
            &self.source,
            &self.store,
            &self.bus,
            &self.library_config,
            &bowerbird_http::cache::Caches::new(self.path("cache")),
            &bowerbird_wants::testing::served(),
            bowerbird_core::Mode::Active,
            &bowerbird_wants::testing::no_refresh_queue(),
        )
        .unwrap();
        registry
    }

    async fn call(&self, name: &str, input: Value) -> Value {
        common::call(&self.registry(), name, input).await
    }

    async fn try_call(&self, name: &str, input: Value) -> Result<Value, OperationError> {
        common::try_call(&self.registry(), name, input).await
    }

    /// The match attempts `filter` keeps.
    async fn attempts(&self, filter: Value) -> Value {
        self.call("match_attempt_list", filter).await
    }

    async fn match_adopted(&self, at: i64) {
        self.engine.match_adopted_at(at).await.unwrap();
    }

    /// How many adopted Titles wait for a match.
    async fn waiting(&self) -> u32 {
        let progress = self.store.call(|c| want::adopted_progress(c)).await;
        progress.unwrap().waiting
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
                want::set_part_state(c, &part_id, PartState::Available)?;
                common::hold(c, &part_id, "films", &path, 4, WEB_1080P)?;
                Ok(title_id)
            })
            .await
            .unwrap()
    }

    /// As a scan adopts the show `name`: a Title with no year, and a Part and a file for each
    /// `(season, number)`.
    async fn adopt_show(
        &self,
        name: &'static str,
        episodes: &'static [(u32, u32)],
    ) -> (TitleId, Vec<PartId>) {
        self.store
            .call(move |c| {
                let ids = ExternalIds::default();
                let (id, _) = want::title_for(c, Kind::Show, name, None, &ids)?.unwrap();
                let mut parts = Vec::new();
                for &(season, number) in episodes {
                    let at = FileNumbering::Numbered(PartNumber { season, number });
                    let part_id = want::show_part(c, &id, &at)?;
                    want::set_part_state(c, &part_id, PartState::Available)?;
                    let path = format!("{name}/Season {season}/S{season:02}E{number:02}.mkv");
                    common::hold(c, &part_id, "tv", &path, 4, WEB_1080P)?;
                    parts.push(part_id);
                }
                Ok((id, parts))
            })
            .await
            .unwrap()
    }

    async fn title(&self, id: &TitleId) -> Title {
        let id = id.clone();
        self.store.call(move |c| want::title(c, &id)).await.unwrap()
    }

    async fn parts(&self, id: &TitleId) -> Vec<Part> {
        let id = id.clone();
        self.store.call(move |c| want::parts(c, &id)).await.unwrap()
    }

    /// A Want as a person adds one, under `hd`.
    async fn want(&self, kind: Kind, name: &str, year: Option<u16>, ids: ExternalIds) -> Want {
        let bus = self.bus.clone();
        let new = NewWant {
            kind,
            name: name.into(),
            year,
            ids,
            scope: Scope::default(),
            profile_id: ProfileId::new("hd"),
        };
        self.store
            .call(move |c| want::add(c, &bus, new, "local"))
            .await
            .unwrap()
    }
}

fn tmdb(id: u64) -> ExternalIds {
    ExternalIds {
        tmdb_id: Some(id),
        ..ExternalIds::default()
    }
}

/// The episode at `season` and `number`.
fn episode(parts: &[Part], season: u32, number: u32) -> &Part {
    let at = (Some(season), Some(number));
    let mut parts = parts.iter();
    parts.find(|part| (part.season, part.number) == at).unwrap()
}

/// One film fits by name and year; an id read from a file is looked up whatever its name. Each
/// gets the source's ids, poster and Tags, and a genre and rating `title_read` and `title_list`
/// serve; a source with no score gives none.
#[tokio::test]
async fn an_adopted_film_with_one_fit_gets_what_the_source_says_and_serves_it() {
    let h = Harness::new();
    let id = h.adopt("dune", 2021, ExternalIds::default()).await;
    let unrated = h
        .adopt("Night Raid Second Strike", 2024, ExternalIds::default())
        .await;
    let ids = ExternalIds {
        imdb_id: Some("tt0095016".into()),
        ..ExternalIds::default()
    };
    let by_id = h.adopt("stirb langsam", 1988, ids).await;
    let mut events = h.bus.subscribe();

    h.match_adopted(now()).await;

    let title = h.title(&id).await;
    assert_eq!(title.name, "Dune");
    assert_eq!(title.ids.tmdb_id, Some(438_631), "{title:?}");
    assert_eq!(title.ids.imdb_id.as_deref(), Some("tt1160419"));
    assert!(title.poster.is_some(), "{title:?}");
    let tag = Tag::new("science fiction").unwrap();
    assert!(title.tags.contains(&tag), "{title:?}");
    assert_eq!(events.recv().await.unwrap().event.name(), "title_changed");
    let part = h.parts(&id).await.remove(0);
    assert_eq!(part.state, PartState::Available, "a file on disk stays so");
    assert_eq!(part.release_dates.cinema.as_deref(), Some("2021-06-01"));
    let title = h.title(&by_id).await;
    let found = (title.name.as_str(), title.ids.tmdb_id);
    assert_eq!(found, ("Die Hard", Some(562)), "by its file's id");
    let listed = h.attempts(json!({})).await;
    assert_eq!(listed["adopted_waiting"], 0, "{listed:#}");

    let got = h.call("title_read", json!({"title_id": id})).await;
    let listed = h.call("title_list", json!({})).await;
    let row = |id: &TitleId| {
        let mut items = listed["items"].as_array().unwrap().iter();
        let row = items.find(|item| item["title"]["id"] == id.as_str());
        &row.unwrap()["title"]
    };
    for title in [&got["title"], row(&id)] {
        assert_eq!(title["genre"], "Science Fiction", "{title}");
        assert_eq!(title["rating"], 7.8, "{title}");
    }
    let none = row(&unrated);
    let rating = none.get("rating");
    assert!(rating.is_none(), "a source with no score: {none}");
}

/// The folder's name finds nothing; the file's finds the film, asked by the worker or
/// by `title_refresh` without an id.
#[tokio::test]
async fn a_folder_name_that_finds_nothing_tries_the_files() {
    for asked in ["the worker", "title_refresh"] {
        let h = Harness::new();
        let path = "Night Raid 2 ()/Night Raid Second Strike (2024).mkv";
        let ids = ExternalIds::default();
        let id = h
            .adopt_at("Night Raid 2", Some(2024), ids, false, path)
            .await;

        if asked == "title_refresh" {
            h.call(asked, json!({"title_id": id})).await;
        } else {
            h.match_adopted(now()).await;
        }

        let title = h.title(&id).await;
        assert_eq!(title.name, "Night Raid Second Strike", "{asked}");
        assert_eq!(title.ids.tmdb_id, Some(900_002), "{asked}: {title:?}");
    }
}

/// The source finds nothing for the folder's whole name, and finds it by its start.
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
    let h = Harness::over(source.clone(), 1);
    let (id, _) = h.adopt_show(long, &[(1, 1)]).await;

    h.match_adopted(now()).await;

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

/// The source lists the best-known first, so an exact tie of name and year takes it
/// and says so. Wanting the second by its id makes it its own Title, placed second, so its
/// folder will carry the id.
#[tokio::test]
async fn an_exact_tie_takes_the_sources_first_and_a_want_for_the_second_is_its_own_title() {
    let h = Harness::new();
    let id = h.adopt("Halloween", 2007, ExternalIds::default()).await;
    let mut events = h.bus.subscribe();

    h.match_adopted(now()).await;

    let title = h.title(&id).await;
    assert_eq!((title.ids.tmdb_id, title.needs_pick), (Some(2082), false));
    assert_eq!(title.namesakes, Some(Namesakes { place: 1, of: 2 }));
    let logged = events.recv().await.unwrap();
    // An Event holds no Described text.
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

    let added = h.want(Kind::Film, "Halloween", Some(2007), tmdb(900_001));
    let added = added.await.title.id;
    assert_ne!(added, id, "the first is another film");
    h.engine.pace_at(now() + 1).await;
    let title = h.title(&added).await;
    assert_eq!(title.ids.tmdb_id, Some(900_001), "matched: {title:?}");
    assert_eq!(title.namesakes, Some(Namesakes { place: 2, of: 2 }));
}

/// A film with no year that fits several still needs a match; title_refresh records the
/// attempt with the mark, so the Unmatched tab has the candidates to pick from.
#[tokio::test]
async fn a_film_with_no_year_waits_for_a_match_and_takes_one() {
    let h = Harness::new();
    let id = h
        .adopt_from("Dune", None, ExternalIds::default(), false)
        .await;

    let unpicked = h.try_call("title_refresh", json!({"title_id": id})).await;
    assert_eq!(unpicked.unwrap_err().kind, ErrorKind::Conflict);

    assert!(h.title(&id).await.needs_pick);
    let picks = h.attempts(json!({"needs_pick": true})).await;
    assert_eq!(picks["total"], 1, "{picks:#}");
    let attempt = &picks["items"][0];
    assert_eq!(attempt["reason"], "2 results have this name");
    assert_eq!(attempt["candidates"].as_array().map(Vec::len), Some(2));

    // Asking again only asks the same question: no second try, even a day later.
    h.match_adopted(now() + DAY).await;
    let listed = h.attempts(json!({})).await;
    assert_eq!(listed["items"][0]["attempts"], 1, "{listed:#}");

    let picked = json!({"title_id": id, "match_ids": {"tmdb_id": 841}});
    h.call("title_update", picked).await;
    let title = h.title(&id).await;
    assert_eq!((title.ids.tmdb_id, title.needs_pick), (Some(841), false));
}

/// A folder's id is matched by a lookup, then placed by one search, beside a plain
/// folder of the same name and year, which takes the source's first.
#[tokio::test]
async fn a_folder_id_is_looked_up_and_placed_and_the_plain_folder_takes_the_first() {
    let source = Arc::new(Uncached::new(Arc::new(FakeMetadataSource {
        titles: vec![
            film("Halloween", 2007, 2082, "tt0373883"),
            film("Halloween", 2007, 900_001, "tt9000001"),
        ],
    })));
    let h = Harness::over(source.clone(), 1);
    let plain = h.adopt("Halloween", 2007, ExternalIds::default()).await;
    h.match_adopted(now()).await;
    assert_eq!(h.title(&plain).await.ids.tmdb_id, Some(2082));

    let named = h
        .adopt_from("Halloween", Some(2007), tmdb(900_001), true)
        .await;
    assert_ne!(named, plain, "a Title of its own");
    let before = source.requests_sent();
    h.match_adopted(now() + 1).await;

    assert_eq!(source.requests_sent() - before, 2, "a lookup and a search");
    let title = h.title(&named).await;
    assert_eq!(title.ids.tmdb_id, Some(900_001), "{title:?}");
    assert_eq!(title.namesakes, Some(Namesakes { place: 2, of: 2 }));
    assert!(title.poster.is_some(), "matched: {title:?}");
}

/// A Title the source cannot fit stays as it is, waiting, with the reason, and is not due
/// again until the match backoff has passed: a name it does not know, an id it does not know,
/// and "Glass Orchard Bonus Disc", which an older build left with `metadata_at` and no id and
/// so is not matched.
#[tokio::test]
async fn a_title_the_source_does_not_know_stays_as_it_is_with_the_reason() {
    let h = Harness::new();
    let unknown_id = h.adopt("Halloween", 2007, tmdb(404)).await;
    let id = h.adopt("Home Video", 2019, ExternalIds::default()).await;
    let stamped = h
        .adopt("Glass Orchard Bonus Disc", 2019, ExternalIds::default())
        .await;
    let title_id = stamped.clone();
    h.store
        .call(move |c| {
            c.execute(
                "UPDATE title SET body = json_set(body, '$.metadata_at', '2026-12-14T00:00:00Z')
                 WHERE id = ?1",
                [&title_id],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    let listed = h.attempts(json!({})).await;
    assert_eq!(listed["adopted_waiting"], 3, "before: {listed:#}");
    let before = h.title(&id).await;
    let at = now();

    h.match_adopted(at).await;
    h.match_adopted(at + 1).await;

    assert_eq!(h.title(&id).await, before);
    let guessed = h.title(&unknown_id).await.ids.tmdb_id;
    assert_eq!(guessed, Some(404), "nothing guessed");
    for (id, name) in [
        (&unknown_id, "an id not known"),
        (&id, "a name not known"),
        (&stamped, "metadata_at and no id"),
    ] {
        let listed = h.attempts(json!({ "title_id": id })).await;
        let attempt = &listed["items"][0];
        assert_eq!(attempt["title_id"], id.as_str(), "{name}: {listed:#}");
        assert_eq!(attempt["attempts"], 1, "{name}: {listed:#}");
        let reason = attempt["reason"].as_str().unwrap();
        if id == &unknown_id {
            assert!(!reason.is_empty(), "{name}: {listed:#}");
        } else {
            assert_eq!(reason, "the metadata source found nothing", "{name}");
            assert_eq!(attempt["not_found"], true, "{name}: {listed:#}");
        }
    }
    let listed = h.attempts(json!({})).await;
    assert_eq!(listed["adopted_waiting"], 3, "tried: {listed:#}");
    let picks = h.attempts(json!({"needs_pick": true})).await;
    assert_eq!(picks["total"], 0, "{picks:#}");
    let not_found = json!({"not_found": true, "title_id": id});
    let listed = h.attempts(not_found.clone()).await;
    assert_eq!(listed["total"], 1, "{listed:#}");

    // Its only file gone, nobody is asked what it is; file_gone asks the rest.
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
    let listed = h.attempts(not_found).await;
    assert_eq!(listed["total"], 0, "its file gone: {listed:#}");
}

/// An imported film has a Want. Without a match it is listed as one with no Want is, by name
/// and by pick, with its file; a Want that holds no file is on neither list.
#[tokio::test]
async fn a_held_film_with_a_want_and_no_match_is_listed_as_no_match() {
    let h = Harness::new();
    let unknown = h.adopt("Home Video", 2019, ExternalIds::default()).await;
    let several = h
        .adopt_from("Dune", None, ExternalIds::default(), false)
        .await;
    h.want(Kind::Film, "Home Video", Some(2019), ExternalIds::default())
        .await;
    h.want(Kind::Film, "Dune", None, ExternalIds::default())
        .await;
    h.want(Kind::Film, "Lost Video", Some(2018), ExternalIds::default())
        .await;

    for second in 1..=5 {
        h.engine.pace_at(now() + second).await;
    }

    let tried = h.attempts(json!({})).await;
    assert_eq!(tried["total"], 3, "{tried:#}");
    for (filter, id) in [("not_found", &unknown), ("needs_pick", &several)] {
        let listed = h.attempts(json!({ filter: true })).await;
        assert_eq!(listed["total"], 1, "{filter}: {listed:#}");
        let attempt = &listed["items"][0];
        assert_eq!(attempt["title_id"], id.as_str(), "{filter}: {listed:#}");
        assert!(attempt["want_id"].is_string(), "{filter}: {listed:#}");
        assert_eq!(
            attempt["file"]["media_path_id"], "films",
            "{filter}: {listed:#}"
        );
    }
}

/// A library of 120 films fills in within minutes on the default budget, oldest
/// first, never faster than it, and a Want added meanwhile is matched at its own pace.
#[tokio::test]
async fn a_large_library_fills_in_within_minutes_and_wants_still_go_first() {
    let mut titles = vec![film("Dune", 2021, 438_631, "tt1160419")];
    for n in 0..120 {
        let name = format!("Film {n}");
        titles.push(film(
            &name,
            2000,
            1_000_000 + n,
            &format!("tt{}", 9_000_000 + n),
        ));
    }
    let source = FakeMetadataSource { titles };
    let h = Harness::over(Arc::new(Uncached::new(Arc::new(source))), 60);
    let mut ids = Vec::new();
    for n in 0..120 {
        ids.push(
            h.adopt(&format!("Film {n}"), 2000, ExternalIds::default())
                .await,
        );
    }
    let at = now();

    let mut want = None;
    let mut done = None;
    for second in 0..=20 * 60 {
        h.engine.pace_at(at + second).await;
        h.match_adopted(at + second).await;
        if second == 30 {
            assert!(h.waiting().await > 75, "a burst, then the budget's pace");
            let dune = h.want(Kind::Film, "Dune", Some(2021), ExternalIds::default());
            want = Some(dune.await.id);
        }
        if second == 30 + 70 {
            let want = want.clone().unwrap();
            let matched = h.store.call(move |c| want::get(c, &want)).await;
            assert!(matched.unwrap().matched, "the Want was not starved");
        }
        if second % 10 == 0 && h.waiting().await == 0 {
            done = Some(second);
            break;
        }
    }
    let done = done.expect("all matched within twenty minutes");
    // Two calls each (a search, then the film) at 100 a minute, after a burst of 10.
    assert!((2 * 60..=3 * 60).contains(&done), "matched at {done} s");
    let first = h.title(&ids[0]).await;
    assert_eq!(first.ids.tmdb_id, Some(1_000_000), "{first:?}");
}

/// An import brings a library as Wants with ids. They fill in at the budget's pace, not one
/// `start_spacing_seconds` apart, so what is missing is known in minutes.
#[tokio::test]
async fn wants_with_an_id_are_matched_by_the_budget_and_one_by_name_waits_its_turn() {
    let h = Harness::over(catalog(), 3600);
    let dune = h.want(Kind::Film, "Dune", Some(2021), tmdb(438_631)).await;
    let old = h.want(Kind::Film, "Dune", Some(1984), tmdb(841)).await;
    let by_name = h
        .want(Kind::Film, "Die Hard", Some(1988), ExternalIds::default())
        .await;
    h.engine.match_named_at(now()).await.unwrap();
    let matched = async |want: &Want| {
        let got = h.call("title_read", json!({"want_id": want.id})).await;
        got["want"]["matched"].as_bool().unwrap()
    };
    assert!(matched(&dune).await && matched(&old).await);
    assert!(!matched(&by_name).await, "by name");
}

/// A source that pauses mid-library holds the rest only until the pause ends, spaced
/// by the budget, each asked once meanwhile; a name it does not know still backs off.
#[tokio::test]
async fn a_pause_holds_adopted_titles_until_it_ends_not_an_hour() {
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
    let h = Harness::over(source.clone(), 60);
    let mut ids = Vec::new();
    for n in 0..30 {
        ids.push(
            h.adopt(&format!("Show {n}"), 2000, ExternalIds::default())
                .await,
        );
    }
    let unknown = h.adopt("Home Video", 2019, ExternalIds::default()).await;
    let at = now();

    let mut done = None;
    for second in 0..=10 * 60 {
        clock.store(at + second, Ordering::Relaxed);
        h.match_adopted(at + second).await;
        if done.is_none() && h.waiting().await == 1 {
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
    let listed = h.attempts(json!({})).await;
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
            OperationError::new(ErrorKind::Unavailable, "TheTVDB asked Bowerbird to wait");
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

/// A show matched to its namesake is matched to the right one. Files stay on the
/// Parts of the same number, an episode only the old entry had is skipped, a held one gets
/// a Warning, and the Want stays.
#[tokio::test]
async fn a_matched_show_is_matched_again_and_keeps_its_files_and_want() {
    let h = Harness::new();
    let (id, parts) = h
        .adopt_show("Copper Street", &[(1, 1), (1, 2), (3, 5)])
        .await;
    let wanted = h
        .want(Kind::Show, "Copper Street", None, ExternalIds::default())
        .await;
    assert_eq!(wanted.title.id, id, "the adopted Title is reused");
    let matched = json!({"title_id": id, "match_ids": {"tmdb_id": 7_001}});
    h.call("title_update", matched).await;
    let mut events = h.bus.subscribe();

    let again = json!({"title_id": id, "match_ids": {"tmdb_id": 7_002}});
    h.call("title_update", again.clone()).await;

    let title = h.title(&id).await;
    assert_eq!(
        (title.name.as_str(), title.year, title.ids.tmdb_id),
        ("Copper Street", Some(2005), Some(7_002))
    );
    assert_eq!(title.profile_id, Some(ProfileId::new("hd")));
    let want_id = wanted.id.clone();
    let want = h.store.call(move |c| want::get(c, &want_id)).await.unwrap();
    assert!(want.matched, "the Want stays: {want:?}");
    let after = h.parts(&id).await;
    let at = |season, number| episode(&after, season, number);
    assert_eq!((&at(1, 1).id, &at(1, 2).id), (&parts[0], &parts[1]));
    assert_eq!(at(1, 1).state.as_str(), "available");
    assert_eq!(
        at(1, 3).state.as_str(),
        "skipped",
        "only the 1963 show has it"
    );
    assert_eq!(at(2, 1).state.as_str(), "missing", "the 2005 show's own");
    let unlisted = h.open_warnings(WarningKind::PartsUnlisted).await;
    assert_eq!(unlisted.len(), 1, "{unlisted:?}");
    assert!(
        unlisted[0].message.contains("does not list: S03E05"),
        "{}",
        unlisted[0].message
    );
    let same = h.call("title_update", again).await;
    assert_eq!(same["change"], Value::Null, "the entry it has: {same}");
    assert_eq!(same["search"], Value::Null, "the entry it has: {same}");
    let changes: Vec<String> = std::iter::from_fn(|| events.try_recv().ok())
        .filter_map(|logged| match logged.event {
            Event::TitleChanged { change, .. } => Some(change),
            _ => None,
        })
        .collect();
    assert_eq!(changes, ["matched again, was Copper Street (1963)"]);

    let downloading = at(2, 1).id.clone();
    h.store
        .call(move |c| want::set_part_state(c, &downloading, PartState::Downloading))
        .await
        .unwrap();
    let back = json!({"title_id": id, "match_ids": {"tmdb_id": 7_001}});
    let refused = h.try_call("title_update", back).await.unwrap_err();
    let message = refused.message;
    assert!(message.contains("download under way"), "{message}");
}

/// `title_refresh` without an id matches an adopted show as the worker does, by the
/// episodes it holds: only the second Copper Street the source lists has S02E01.
#[tokio::test]
async fn title_refresh_matches_an_adopted_show_by_its_episodes_on_disk() {
    let h = Harness::new();
    let (id, parts) = h.adopt_show("Copper Street", &[(1, 1), (2, 1)]).await;

    let answer = h.call("title_refresh", json!({"title_id": id})).await;

    let title = h.title(&id).await;
    assert_eq!(
        (title.year, title.ids.tmdb_id, title.needs_pick),
        (Some(2005), Some(7_002), false)
    );
    assert_eq!(answer["refreshed"][0]["title_id"], json!(id));
    let after = h.parts(&id).await;
    let at = |season, number| episode(&after, season, number);
    assert_eq!((&at(1, 1).id, &at(2, 1).id), (&parts[0], &parts[1]));
    assert_eq!(at(2, 1).state.as_str(), "available");
    assert_eq!(at(1, 2).state.as_str(), "skipped", "not on disk");
}

/// Searches as TMDB does: a film is found by its name or an alias, and the answer lists no
/// aliases; only a lookup does.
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

/// A Harness over `source` whose scan took in one film file, `file`, and the one Title it
/// made.
async fn scanned(source: Arc<dyn MetadataSource>, file: &str) -> (Harness, TitleId) {
    let h = Harness::over(source, 1);
    let path = h.path(format!("films/{file}"));
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, b"video").unwrap();
    h.engine.scan_library().await.unwrap().unwrap();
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

/// A file named exactly as an alternative title of the one result of its year
/// matches that result, though the search answer lists no alternative titles. Two such
/// results stay a question listing both; the search found them, so it is not `not_found`.
#[tokio::test]
async fn an_alternative_title_matches_when_one_result_of_the_year_has_it() {
    let harbor = ["Harbor Lights", "The Harbor Lights"];
    let harbor = [3_011, 3_012]
        .into_iter()
        .zip(harbor)
        .map(|(id, name)| aliased(name, 2020, id, &["Lights Over the Harbor"]))
        .collect();
    for (titles, file, found) in [
        (ada_vale(), SPECIAL, vec![3_001]),
        (
            harbor,
            "Lights Over the Harbor (2020).mkv",
            vec![3_011, 3_012],
        ),
    ] {
        let (h, id) = scanned(Arc::new(AliasesOnLookup(titles)), file).await;

        h.match_adopted(now()).await;

        let title = h.title(&id).await;
        let listed = h.attempts(json!({})).await;
        if let [only] = found[..] {
            let matched = (title.ids.tmdb_id, title.needs_pick);
            assert_eq!(matched, (Some(only), false), "{file}: {title:?}");
            assert_eq!(listed["total"], 0, "{file}: {listed:#}");
            continue;
        }
        let matched = (title.ids.tmdb_id, title.needs_pick);
        assert_eq!(matched, (None, true), "{file}: {title:?}");
        let picks = h.attempts(json!({"needs_pick": true})).await;
        let attempt = &picks["items"][0];
        assert_eq!(attempt["not_found"], false, "{file}: {picks:#}");
        let candidates: Vec<&Value> = (attempt["candidates"].as_array().unwrap().iter())
            .map(|c| &c["ids"]["tmdb_id"])
            .collect();
        assert_eq!(candidates, [3_011, 3_012], "{file}: {picks:#}");
        let not_found = h.attempts(json!({"not_found": true})).await;
        assert_eq!(not_found["total"], 0, "{file}: {not_found:#}");
    }
}

/// [`AliasesOnLookup`] whose lookups list no alternative titles until it `learns`: a miss
/// recorded before the source, or Bowerbird, could tell the name was one.
struct LearnsAliases {
    source: AliasesOnLookup,
    learned: AtomicBool,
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

/// A Harness whose scan took in [`SPECIAL`] while its source could not tell the name was
/// the 2020 film's alternative title, and whose worker missed it six times, at each wait's
/// end, then restarted: the next try is a day after the last. Returns when that was.
async fn missed_six_times() -> (Harness, Arc<LearnsAliases>, TitleId, i64) {
    let source = Arc::new(LearnsAliases {
        source: AliasesOnLookup(ada_vale()),
        learned: false.into(),
    });
    let (mut h, id) = scanned(source.clone(), SPECIAL).await;
    let mut at = now();
    for wait in [0, 1, 2, 4, 8, 16] {
        at += wait * HOUR;
        h.match_adopted(at).await;
    }
    let listed = h.attempts(json!({})).await;
    assert_eq!(listed["items"][0]["attempts"], 6, "{listed:#}");
    assert_eq!(h.title(&id).await.ids.tmdb_id, None, "missed");
    h.rig.restart();
    (h, source, id, at)
}

/// A Want for the 2020 film, matched, its Part holding `file` when given.
async fn want_the_special(h: &Harness, file: Option<&'static str>) -> TitleId {
    let name = "Ada Vale: Live Special";
    let wanted = h
        .want(Kind::Film, name, Some(2020), ExternalIds::default())
        .await;
    let matched = json!({"title_id": wanted.title.id, "match_ids": {"tmdb_id": 3_001}});
    h.call("title_update", matched).await;
    let title_id = wanted.title.id;
    if let Some(file) = file {
        let id = title_id.clone();
        h.store
            .call(move |c| {
                let part_id = want::film_part(c, &id)?;
                want::set_part_state(c, &part_id, PartState::Available)?;
                common::hold(c, &part_id, "films", file, 4, WEB_1080P)
            })
            .await
            .unwrap();
    }
    title_id
}

/// A miss recorded before the source could tell the name was an alternative title is
/// asked again when its wait ends, at most a day after the last try. A scan asks nothing.
#[tokio::test]
async fn a_recorded_miss_is_asked_again_when_its_wait_ends_not_at_a_scan() {
    let (h, source, id, last) = missed_six_times().await;
    source.learns();

    h.engine.scan_library().await.unwrap().unwrap();
    h.match_adopted(last + 60).await;
    assert_eq!(h.title(&id).await.ids.tmdb_id, None, "still waiting");
    h.match_adopted(last + DAY).await;

    let title = h.title(&id).await;
    assert_eq!(
        (title.name.as_str(), title.ids.tmdb_id),
        ("Ada Vale: Live Special", Some(3_001)),
        "{title:?}"
    );
    let listed = h.attempts(json!({})).await;
    assert_eq!(listed["total"], 0, "{listed:#}");
}

/// BEHAVIORS.md 8.17: the film a recorded miss turns out to be is already held, with no file of
/// its own; the asked-again match joins it, so the Library holds one Title for the film.
#[tokio::test]
async fn a_recorded_miss_joins_the_film_held_without_a_file() {
    let (h, source, adopted, last) = missed_six_times().await;
    let wanted = want_the_special(&h, None).await;
    source.learns();

    h.match_adopted(last + DAY).await;

    assert_eq!(only_title(&h).await, wanted, "{adopted} joined it");
    assert!(h.open_warnings(WarningKind::NotMerged).await.is_empty());
}

/// BEHAVIORS.md 8.17: both hold a file for the film, so the asked-again match keeps them two; the
/// scan's Title stays unmatched under the one `not_merged` a person's pick raised.
#[tokio::test]
async fn a_recorded_miss_of_a_film_held_with_its_own_file_stays_apart_under_one_not_merged() {
    let (h, source, adopted, last) = missed_six_times().await;
    let film_file = "Ada Vale Live Special (2020)/Ada Vale Live Special (2020).mkv";
    let wanted = want_the_special(&h, Some(film_file)).await;
    let pick = json!({"title_id": adopted, "match_ids": {"tmdb_id": 3_001}});
    let refused = h.try_call("title_update", pick).await.unwrap_err();
    let message = refused.message;
    assert!(message.contains("both hold or fetch"), "{message}");
    source.learns();

    h.match_adopted(last + DAY).await;

    assert_eq!(h.title(&adopted).await.ids.tmdb_id, None);
    assert_eq!(h.title(&wanted).await.ids.tmdb_id, Some(3_001));
    let open = h.open_warnings(WarningKind::NotMerged).await;
    assert_eq!(open.len(), 1, "{open:?}");
    let named: Vec<&TitleId> = open[0].titles.iter().map(|title| &title.id).collect();
    assert_eq!(
        (open[0].title.as_ref().map(|title| &title.id), named),
        (Some(&adopted), vec![&wanted])
    );
    let listed = h.attempts(json!({"title_id": adopted})).await;
    let attempt = &listed["items"][0];
    assert_eq!(attempt["attempts"], 7, "the worker asked: {listed:#}");
    assert!(
        (attempt["reason"].as_str()).is_some_and(|r| r.contains("both hold")),
        "{listed:#}"
    );
}
