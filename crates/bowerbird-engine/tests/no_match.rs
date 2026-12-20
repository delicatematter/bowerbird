//! BEHAVIORS.md 1.39 (#2815): a Want's ids each looked up alone, and its `no_match` Warning.
//! 1.2 (#2870): a Title with no id is not matched.
#![allow(clippy::unwrap_used, reason = "tests")]

mod common;

use std::sync::{Arc, Mutex};

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::{ProfileId, TitleId, UserId, WantId};
use bowerbird_core::plugin::{MetadataSource, PartMetadata, TitleMetadata, TitleQuery};
use bowerbird_core::{
    CallContext, Caller, ErrorKind, ExternalIds, Kind, OperationError, PartState, Scope, Want,
    WantState, WarningKind,
};
use bowerbird_engine::{Engine, Plugins};
use bowerbird_rules::Profiles;
use bowerbird_wants::want::{self, NewWant};
use common::{DAY, World, now};
use futures::FutureExt as _;
use futures::future::BoxFuture;
use serde_json::json;

const NAME: &str = "Bill Burr: Comedy Central Presents";
const TMDB: u64 = 693_423;
const IMDB: &str = "tt0476972";

/// A hand-written source: reads TMDB's id before IMDb's, and knows the film, when set, by its
/// IMDb id only.
#[derive(Default)]
struct OneIdSource {
    film: Mutex<Option<TitleMetadata>>,
}

impl OneIdSource {
    fn knows(&self) {
        *self.film.lock().unwrap() = Some(TitleMetadata {
            kind: Kind::Film,
            name: NAME.into(),
            year: Some(2003),
            ids: ExternalIds {
                imdb_id: Some(IMDB.into()),
                ..ExternalIds::default()
            },
            parts: vec![PartMetadata::default()],
            poster: None,
            aliases: Vec::new(),
            original_name: None,
            overview: None,
            status: None,
            facts: Default::default(),
            orders: Vec::new(),
        });
    }
}

impl MetadataSource for OneIdSource {
    fn search<'a>(
        &'a self,
        _: &'a TitleQuery,
    ) -> BoxFuture<'a, Result<Vec<TitleMetadata>, OperationError>> {
        futures::future::ready(Ok(Vec::new())).boxed()
    }

    fn lookup<'a>(
        &'a self,
        _: Kind,
        ids: &'a ExternalIds,
    ) -> BoxFuture<'a, Result<TitleMetadata, OperationError>> {
        let film = self.film.lock().unwrap().clone();
        let found = match (ids.tmdb_id, &ids.imdb_id) {
            (Some(_), _) => None,
            (None, Some(imdb)) => film.filter(|film| film.ids.imdb_id.as_ref() == Some(imdb)),
            (None, None) => None,
        };
        let found = found.ok_or_else(|| OperationError::new(ErrorKind::NotFound, "nothing"));
        futures::future::ready(found).boxed()
    }

    fn requests_sent(&self) -> u64 {
        0
    }
}

fn profiles() -> Profiles {
    common::profiles(json!({"p": {"levels": [{"resolution": "1080p"}]}}))
}

fn engine(world: &World, source: &Arc<OneIdSource>) -> Engine {
    let plugins = Plugins {
        metadata_source: source.clone(),
        profiles: profiles(),
        ..world.plugins()
    };
    world.engine(world.settings(), plugins)
}

async fn wanted(world: &World, name: &str, ids: ExternalIds) -> WantId {
    let bus = world.bus.clone();
    let new = NewWant {
        kind: Kind::Film,
        name: name.into(),
        year: Some(2003),
        ids,
        scope: Scope::default(),
        profile_id: ProfileId::new("p"),
    };
    (world.store)
        .call(move |c| Ok(want::add(c, &bus, new, "local")?.id))
        .await
        .unwrap()
}

fn both_ids() -> ExternalIds {
    ExternalIds {
        tmdb_id: Some(TMDB),
        imdb_id: Some(IMDB.into()),
        tvdb_id: None,
    }
}

async fn matched(world: &World, id: &WantId) -> bool {
    let id = id.clone();
    (world.store)
        .call(move |c| Ok(want::get(c, &id)?.matched))
        .await
        .unwrap()
}

/// The source has the film only under its IMDb id: the Want carrying both matches.
#[tokio::test]
async fn a_want_not_found_by_its_tmdb_id_matches_by_its_imdb_id() {
    let world = World::new();
    let source = Arc::new(OneIdSource::default());
    source.knows();
    let engine = engine(&world, &source);
    let id = wanted(&world, NAME, both_ids()).await;
    engine.pace_at(now()).await;
    assert!(matched(&world, &id).await);
}

/// Three tries in a row finding nothing by id raise one Warning naming the ids tried; a
/// fourth raises none; a match closes it. A Want with no id raises none.
#[tokio::test]
async fn a_want_whose_ids_find_nothing_three_times_warns_once_until_it_matches() {
    let world = World::new();
    let source = Arc::new(OneIdSource::default());
    let engine = engine(&world, &source);
    let id = wanted(&world, NAME, both_ids()).await;
    wanted(&world, "Paper Lanterns", ExternalIds::default()).await;
    // A try in the second the Want was added reads as before it, and is forgotten.
    let start = now() + 1;
    let open = || world.open_warnings(WarningKind::NoMatch);
    for round in 0..2 {
        engine.pace_at(start + round * DAY).await;
    }
    assert!(open().await.is_empty(), "two tries raise nothing");
    engine.pace_at(start + 2 * DAY).await;
    let warned = open().await;
    assert_eq!(warned.len(), 1);
    assert_eq!(warned[0].want_id.as_ref(), Some(&id));
    assert_eq!(warned[0].title.as_ref().unwrap().name, NAME);
    let tried = format!("tmdb:{TMDB}, imdb:{IMDB}");
    assert_eq!(warned[0].reason.as_deref(), Some(tried.as_str()));
    engine.pace_at(start + 3 * DAY).await;
    let again = open().await;
    assert_eq!(again, warned, "a fourth try raises none");

    source.knows();
    engine.pace_at(start + 4 * DAY).await;
    assert!(matched(&world, &id).await);
    assert!(open().await.is_empty(), "the match closes it");
}

/// A Want with one id: its Warning names that id.
#[tokio::test]
async fn a_want_with_one_id_names_it_in_its_warning() {
    let world = World::new();
    let source = Arc::new(OneIdSource::default());
    let engine = engine(&world, &source);
    let ids = ExternalIds {
        tmdb_id: Some(TMDB),
        ..ExternalIds::default()
    };
    wanted(&world, NAME, ids).await;
    let start = now() + 1;
    for round in 0..3 {
        engine.pace_at(start + round * DAY).await;
    }
    let warned = world.open_warnings(WarningKind::NoMatch).await;
    assert_eq!(warned.len(), 1);
    let tried = format!("tmdb:{TMDB}");
    assert_eq!(warned[0].reason.as_deref(), Some(tried.as_str()));
}

/// [`engine`] with a Tracker, knowing no film.
fn searching(world: &World, feed: &Arc<FakeFeed>) -> Engine {
    let plugins = Plugins {
        metadata_source: Arc::new(OneIdSource::default()),
        indexers: common::indexers(vec![("tracker", feed.clone())]),
        profiles: profiles(),
        ..world.plugins()
    };
    world.engine(world.settings(), plugins)
}

fn film(name: &str) -> NewWant {
    NewWant {
        kind: Kind::Film,
        name: name.into(),
        year: Some(2017),
        ids: ExternalIds::default(),
        scope: Scope::default(),
        profile_id: ProfileId::new("p"),
    }
}

/// The film `name` as an older build left it (#2870): `metadata_at` and no id, its file
/// held at 720p, below `p`. Its Want has `matched_at` when `matched`; else it has none.
async fn left_without_id(world: &World, name: &str, matched: bool) -> TitleId {
    let (bus, name) = (world.bus.clone(), name.to_owned());
    let path = format!("{name}.mkv");
    std::fs::write(world.path("films").join(&path), b"").unwrap();
    (world.store)
        .call(move |c| {
            let want = want::add(c, &bus, film(&name), "local")?;
            let title_id = want.title.id.clone();
            c.execute(
                "UPDATE title SET body = json_set(body, '$.metadata_at', '2026-12-14T00:00:00Z')
                 WHERE id = ?1",
                [&title_id],
            )?;
            if matched {
                c.execute(
                    "UPDATE want SET body = json_set(body, '$.matched_at', '2026-12-18T00:00:00Z')
                     WHERE id = ?1",
                    [&want.id],
                )?;
            } else {
                c.execute("DELETE FROM want WHERE id = ?1", [&want.id])?;
            }
            let part = want::film_part(c, &title_id)?;
            want::set_part_state(c, &part, PartState::Available)?;
            let quality = r#"{"source":"web_dl","resolution":"720p","modifier":null}"#;
            common::hold(c, &part, "films", &path, 4_000_000_000, quality)?;
            Ok(title_id)
        })
        .await
        .unwrap()
}

async fn want_of(world: &World, title_id: &TitleId) -> Want {
    let id = title_id.clone();
    (world.store)
        .call(move |c| Ok(want::of_title(c, &id)?.unwrap()))
        .await
        .unwrap()
}

/// A day of the worker's rounds from `start`, the backlog search's included.
async fn a_day(engine: &Engine, start: i64) {
    engine.follow(start).await;
    for at in (0..DAY).step_by(15 * 60) {
        engine.pace_at(start + at).await;
        engine.tick_at(start + at).await.unwrap();
    }
}

/// Every Want, Title and Part row as stored.
async fn rows(world: &World) -> Vec<(String, String)> {
    (world.store)
        .call(|c| {
            let mut statement = c.prepare(
                "SELECT 'want ' || id, body FROM want UNION ALL SELECT 'title ' || id, body FROM title
                 UNION ALL SELECT 'part ' || id, body FROM part ORDER BY 1",
            )?;
            let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
            Ok(rows.collect::<Result<_, _>>()?)
        })
        .await
        .unwrap()
}

/// #2870: asked for, "Glass Orchard Bonus Disc", which has `metadata_at` and no id, gets a Want
/// that needs a match, and no Tracker is searched for it (1.2, 8.38).
#[tokio::test]
async fn a_want_on_a_title_with_no_id_reads_needs_a_match_and_searches_nothing() {
    let world = World::new();
    let feed = FakeFeed::new(false);
    let engine = searching(&world, &feed);
    let title_id = left_without_id(&world, "Glass Orchard Bonus Disc", false).await;
    let bus = world.bus.clone();
    (world.store)
        .call(move |c| want::add(c, &bus, film("Glass Orchard Bonus Disc"), "local"))
        .await
        .unwrap();

    a_day(&engine, now() + 1).await;

    let want = want_of(&world, &title_id).await;
    assert_eq!(want.state, WantState::NotMatched, "{want:#?}");
    assert_eq!(feed.searches(), 0);
}

/// #2870: "Nora Quill Evergreen", stored matched by an older build with no id, reads
/// Needs a match after a start, waits in the match list, and is not searched. The start
/// rewrites nothing.
#[tokio::test]
async fn a_matched_want_on_a_title_with_no_id_is_unmatched_at_start() {
    let world = World::new();
    let title_id = left_without_id(&world, "Nora Quill Evergreen", true).await;
    let before = rows(&world).await;
    let feed = FakeFeed::new(false);
    let engine = searching(&world, &feed);
    a_day(&engine, now() + 1).await;

    assert_eq!(rows(&world).await, before, "no stored row changed");
    assert_eq!(feed.searches(), 0);
    let want = want_of(&world, &title_id).await;
    assert_eq!(want.state, WantState::NotMatched, "{want:#?}");
    let registry = world.registry_with(&profiles(), &engine);
    let context = CallContext {
        caller: Caller::User(UserId::generate()),
    };
    let listed = registry
        .call(context, "match_attempt_list", json!({}))
        .await
        .unwrap();
    assert_eq!(
        listed["items"][0]["title_id"],
        title_id.as_str(),
        "{listed:#}"
    );
}

/// One id from any source is enough; none is not, whatever is stored beside it.
#[tokio::test]
async fn a_title_with_one_id_stays_matched() {
    let world = World::new();
    let title_id = left_without_id(&world, NAME, true).await;
    let cases = [
        (
            json!({"tmdb_id": null, "imdb_id": null, "tvdb_id": 81_189}),
            true,
        ),
        (
            json!({"tmdb_id": null, "imdb_id": IMDB, "tvdb_id": null}),
            true,
        ),
        (
            json!({"tmdb_id": null, "imdb_id": null, "tvdb_id": null}),
            false,
        ),
    ];
    for (ids, matched) in cases {
        let (id, stored) = (title_id.clone(), ids.to_string());
        (world.store)
            .call(move |c| {
                c.execute(
                    "UPDATE title SET body = json_set(body, '$.ids', json(?2)) WHERE id = ?1",
                    (&id, stored),
                )?;
                Ok(())
            })
            .await
            .unwrap();
        assert_eq!(want_of(&world, &title_id).await.matched, matched, "{ids}");
    }
}
