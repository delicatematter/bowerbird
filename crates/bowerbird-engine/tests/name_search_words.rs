//! BEHAVIORS.md 3.33 (#2643): a name search sends the name as Release names spell it.
#![allow(clippy::unwrap_used, reason = "tests")]

mod common;

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::{IndexerId, ProfileId, TitleId, UserId};
use bowerbird_core::plugin::{FeedPage, FetchedLink, IndexerProtocol, PageToken, SearchQuery};
use bowerbird_core::{
    CallContext, Caller, ExternalIds, Kind, OperationError, PartState, Release, Scope, Title,
};
use bowerbird_engine::{Engine, Plugins};
use bowerbird_rules::Profiles;
use bowerbird_wants::want::{self, NewWant};
use common::{World, now};
use futures::FutureExt as _;
use futures::future::{self, BoxFuture};
use serde_json::json;

const FILM: &str = "Nora Quill: What's in a Lantern?";
const IMDB: &str = "tt99300021";
/// The only words the Tracker answers the film for.
const WORDS: &str = "Nora Quill Whats in a Lantern";
const FOUND: &str = "Nora.Quill.Whats.in.a.Lantern.2021.1080p.WEB.h264-GRP";

/// A Tracker that matches Release spelling: it finds the film only by [`WORDS`], never by
/// id or by the name with its punctuation. Its terms are the id, else the name and year.
#[derive(Default)]
struct SpellingTracker {
    asked: Mutex<Vec<SearchQuery>>,
    feed: FakeFeed,
}

impl IndexerProtocol for SpellingTracker {
    fn search<'a>(
        &'a self,
        query: &'a SearchQuery,
    ) -> BoxFuture<'a, Result<Vec<Release>, OperationError>> {
        self.asked.lock().unwrap().push(query.clone());
        let found = (query.ids.imdb_id.is_none() && query.name == WORDS)
            .then(|| common::release_from("tracker", FOUND));
        future::ready(Ok(found.into_iter().collect())).boxed()
    }

    fn search_terms<'a>(&'a self, query: &'a SearchQuery) -> BoxFuture<'a, Option<String>> {
        let terms = (query.ids.imdb_id.clone()).unwrap_or_else(|| match query.year {
            Some(year) => format!("{} {year}", query.name),
            None => query.name.clone(),
        });
        future::ready(Some(terms)).boxed()
    }

    fn has_feed(&self) -> bool {
        false
    }

    fn priority(&self) -> Option<u32> {
        None
    }

    fn used_for(&self, _title: &Title) -> bool {
        true
    }

    fn points(&self, _kind: Kind) -> i64 {
        0
    }

    fn feed_page<'a>(
        &'a self,
        next: Option<&'a PageToken>,
    ) -> BoxFuture<'a, Result<FeedPage, OperationError>> {
        self.feed.feed_page(next)
    }

    fn fetch_link<'a>(
        &'a self,
        release: &'a Release,
    ) -> BoxFuture<'a, Result<FetchedLink, OperationError>> {
        self.feed.fetch_link(release)
    }
}

fn profiles() -> Profiles {
    common::profiles(json!({"p": {
        "levels": [{"resolution": "1080p"}],
        "choose_after": "0s",
    }}))
}

fn engine(world: &World, tracker: Arc<dyn IndexerProtocol>) -> Engine {
    let plugins = Plugins {
        indexers: Arc::new(move || BTreeMap::from([(IndexerId::new("tracker"), tracker.clone())])),
        profiles: profiles(),
        ..world.plugins()
    };
    world.engine(world.settings(), plugins)
}

/// The film wanted and matched with its IMDb id.
async fn wanted_film(world: &World) -> TitleId {
    let bus = world.bus.clone();
    world
        .store
        .call(move |c| {
            let new = NewWant {
                kind: Kind::Film,
                name: FILM.into(),
                year: Some(2022),
                ids: ExternalIds {
                    imdb_id: Some(IMDB.into()),
                    ..ExternalIds::default()
                },
                scope: Scope::default(),
                profile_id: ProfileId::new("p"),
            };
            let want = want::add(c, &bus, new, "local")?;
            c.execute(
                "UPDATE want SET body = json_set(body, '$.matched_at', '2026-12-11T00:00:00Z')
                 WHERE id = ?1",
                [&want.id],
            )?;
            let part_id = want::film_part(c, &want.title.id)?;
            want::set_part_state(c, &part_id, PartState::Missing)?;
            Ok(want.title.id)
        })
        .await
        .unwrap()
}

/// `title_id` searched until its Job ends.
async fn search(engine: &Engine, title_id: TitleId) {
    engine.search_title(title_id).await.unwrap();
    let start = now();
    for at in [start, start + 1, start + 2] {
        engine.tick_at(at).await.unwrap();
    }
}

/// A Tracker that answers only `Nora Quill Whats in a Lantern` is asked
/// by id, then by those words and the year, and the film is taken.
#[tokio::test]
async fn a_film_with_punctuation_is_found_by_its_release_spelling() {
    let world = World::new();
    let tracker = Arc::new(SpellingTracker::default());
    let engine = engine(&world, tracker.clone());
    search(&engine, wanted_film(&world).await).await;
    let asked: Vec<_> = (tracker.asked.lock().unwrap().iter())
        .map(|query| (query.ids.imdb_id.clone(), query.name.clone(), query.year))
        .collect();
    assert_eq!(
        asked,
        [
            (Some(IMDB.to_owned()), WORDS.to_owned(), Some(2022)),
            (None, WORDS.to_owned(), Some(2022)),
        ]
    );
    let taken: Vec<_> = (world.client.added().into_iter())
        .map(|release| release.name)
        .collect();
    assert_eq!(taken, [FOUND]);
}

/// The pick list says the words sent, not the Title's name.
#[tokio::test]
async fn the_pick_list_serves_the_words_sent() {
    let world = World::new();
    let engine = engine(&world, Arc::new(SpellingTracker::default()));
    let title_id = wanted_film(&world).await;
    let registry = world.registry_with(&profiles(), &engine);
    let context = CallContext {
        caller: Caller::User(UserId::generate()),
    };
    let input = json!({"title_id": title_id});
    let listed = registry.call(context, "release_list", input).await.unwrap();
    assert_eq!(
        listed["terms"],
        json!([
            {"indexer_id": "tracker", "terms": IMDB, "releases": 0},
            {"indexer_id": "tracker", "terms": format!("{WORDS} 2021"), "releases": 1},
        ])
    );
}

/// A show is asked by name too, and its name goes out spelled as its Releases are.
#[tokio::test]
async fn a_show_is_asked_by_its_release_spelling() {
    let world = World::new();
    let tracker = FakeFeed::finding(Vec::new());
    let engine = engine(&world, tracker.clone());
    let want = world
        .matched_show(
            "Marvel's Agents of S.H.I.E.L.D.",
            2013,
            "p",
            &[(1, 1)],
            Some(45),
        )
        .await;
    search(&engine, want.title.id).await;
    let names: Vec<_> = (tracker.queries().into_iter())
        .map(|query| query.name)
        .collect();
    // The episode, then its season (#2784).
    assert_eq!(names, ["Marvels Agents of S H I E L D"; 2]);
}
