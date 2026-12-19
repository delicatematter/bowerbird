//! BEHAVIORS.md 1.39 (#2815): a Want's ids each looked up alone, and its `no_match` Warning.
#![allow(clippy::unwrap_used, reason = "tests")]

mod common;

use std::sync::{Arc, Mutex};

use bowerbird_core::id::{ProfileId, WantId};
use bowerbird_core::plugin::{MetadataSource, PartMetadata, TitleMetadata, TitleQuery};
use bowerbird_core::{ErrorKind, ExternalIds, Kind, OperationError, Scope, WarningKind};
use bowerbird_engine::{Engine, Plugins};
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

fn engine(world: &World, source: &Arc<OneIdSource>) -> Engine {
    let plugins = Plugins {
        metadata_source: source.clone(),
        profiles: common::profiles(json!({"p": {"levels": [{"resolution": "1080p"}]}})),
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
