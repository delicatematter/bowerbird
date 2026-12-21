//! BEHAVIORS.md 1.39 (#2815): a Want's ids each looked up alone, and its `no_match` Warning.
//! 1.2 (#2870): a Title with no id is not matched; (#2904) a Want not matched is never
//! searched.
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
            ids: ExternalIds {
                imdb_id: Some(IMDB.into()),
                ..ExternalIds::default()
            },
            parts: vec![PartMetadata::default()],
            ..TitleMetadata::new(Kind::Film, NAME, Some(2003))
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

/// [`left_without_id`] matched, and marked done on 2026-12-18 by the older build that read
/// it as matched (#2885).
async fn left_done_without_id(world: &World, name: &str) -> TitleId {
    let title_id = left_without_id(world, name, true).await;
    let id = title_id.clone();
    (world.store)
        .call(move |c| {
            c.execute(
                "UPDATE want SET body = json_set(body, '$.done_at', '2026-12-18T00:00:00Z')
                 WHERE title_id = ?1",
                [&id],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    title_id
}

async fn call(world: &World, engine: &Engine, name: &str) -> serde_json::Value {
    call_with(world, engine, name, json!({})).await.unwrap()
}

async fn call_with(
    world: &World,
    engine: &Engine,
    name: &str,
    input: serde_json::Value,
) -> Result<serde_json::Value, OperationError> {
    let registry = world.registry_with(&profiles(), engine);
    let context = CallContext {
        caller: Caller::User(UserId::generate()),
    };
    registry.call(context, name, input).await
}

/// #2885: "Glass Orchard Bonus Disc", done and matched by an older build with no id, is tried for a
/// match at the next round. The start and the try rewrite no stored row.
#[tokio::test]
async fn a_done_want_on_a_title_with_no_id_is_tried_for_a_match() {
    let world = World::new();
    let title_id = left_done_without_id(&world, "Glass Orchard Bonus Disc").await;
    let before = rows(&world).await;
    let source = Arc::new(common::Uncached::new(Arc::new(OneIdSource::default())));
    let plugins = Plugins {
        metadata_source: source.clone(),
        profiles: profiles(),
        ..world.plugins()
    };
    let engine = world.engine(world.settings(), plugins);

    engine.pace_at(now() + 1).await;

    assert_eq!(source.requests_sent(), 1, "one search by name");
    assert_eq!(rows(&world).await, before, "no stored row changed");
    let listed = call(&world, &engine, "match_attempt_list").await;
    assert_eq!(
        listed["items"][0]["title_id"],
        title_id.as_str(),
        "{listed:#}"
    );
}

/// #2885: after its try the done Want is listed with its reason and counted waiting.
#[tokio::test]
async fn a_done_unmatched_want_is_listed_and_counted_waiting() {
    let world = World::new();
    left_done_without_id(&world, "Glass Orchard Bonus Disc").await;
    let engine = engine(&world, &Arc::new(OneIdSource::default()));

    engine.pace_at(now() + 1).await;

    let listed = call(&world, &engine, "match_attempt_list").await;
    assert_eq!(listed["total"], 1, "{listed:#}");
    assert!(
        listed["items"][0]["reason"]
            .as_str()
            .is_some_and(|reason| !reason.is_empty())
    );
    assert_eq!(listed["wants_waiting"], 1, "{listed:#}");
}

/// #2885: the same stored Want reads open and Needs a match, with a next match time.
#[tokio::test]
async fn an_unmatched_want_never_reads_done() {
    let world = World::new();
    let title_id = left_done_without_id(&world, "Glass Orchard Bonus Disc").await;
    let engine = engine(&world, &Arc::new(OneIdSource::default()));

    let listed = call(&world, &engine, "want_list").await;

    assert_eq!(listed["open"], 1, "{listed:#}");
    let item = &listed["items"][0];
    assert_eq!(item["title"]["id"], title_id.as_str(), "{listed:#}");
    assert_eq!(item["state"], "not_matched");
    assert!(item["match_at"].is_string(), "{listed:#}");
}

/// "Evergreen Nora Quill" (2017) with an id, as the source lists it, also known as
/// "Nora Quill Evergreen". Any search and any lookup finds it.
struct EvergreenSource {
    searches: std::sync::atomic::AtomicU32,
}

const EVERGREEN_TMDB: u64 = 900_003;

fn evergreen() -> TitleMetadata {
    TitleMetadata {
        ids: ExternalIds {
            tmdb_id: Some(EVERGREEN_TMDB),
            ..ExternalIds::default()
        },
        parts: vec![PartMetadata::default()],
        aliases: vec!["Nora Quill Evergreen".into()],
        ..TitleMetadata::new(Kind::Film, "Evergreen Nora Quill", Some(2017))
    }
}

impl MetadataSource for EvergreenSource {
    fn search<'a>(
        &'a self,
        _: &'a TitleQuery,
    ) -> BoxFuture<'a, Result<Vec<TitleMetadata>, OperationError>> {
        (self.searches).fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        futures::future::ready(Ok(vec![evergreen()])).boxed()
    }

    fn lookup<'a>(
        &'a self,
        _: Kind,
        _: &'a ExternalIds,
    ) -> BoxFuture<'a, Result<TitleMetadata, OperationError>> {
        futures::future::ready(Ok(evergreen())).boxed()
    }

    fn requests_sent(&self) -> u64 {
        0
    }
}

/// #2885: "Nora Quill Evergreen", done and matched by an older build with no id, is kept
/// apart from "Evergreen Nora Quill", which holds its id under a Want of its own. Its try
/// is refused, listed with the reason, and waits out the backoff like a miss.
#[tokio::test]
async fn a_kept_apart_title_with_no_id_is_listed_with_its_reason() {
    let world = World::new();
    let (title_id, engine, source) = kept_apart(&world).await;
    let searches = || source.searches.load(std::sync::atomic::Ordering::Relaxed);

    engine.pace_at(now() + 1).await;
    assert_eq!(searches(), 1);
    engine.pace_at(now() + 60).await;
    assert_eq!(searches(), 1, "backs off like a miss");

    assert!(!want_of(&world, &title_id).await.matched);
    let listed = call(&world, &engine, "match_attempt_list").await;
    let item = &listed["items"][0];
    assert_eq!(item["title_id"], title_id.as_str(), "{listed:#}");
    let reason = item["reason"].as_str().unwrap();
    assert!(reason.contains("already wanted"), "{reason}");
    assert_eq!(listed["wants_waiting"], 1, "{listed:#}");
}

/// "Nora Quill Evergreen" left kept apart from "Evergreen Nora Quill" as an older build left
/// it, with the engine whose source finds the other.
async fn kept_apart(world: &World) -> (TitleId, Engine, Arc<EvergreenSource>) {
    let bus = world.bus.clone();
    let holder = (world.store)
        .call(move |c| {
            let new = NewWant {
                year: Some(2017),
                ids: ExternalIds {
                    tmdb_id: Some(EVERGREEN_TMDB),
                    ..ExternalIds::default()
                },
                ..film("Evergreen Nora Quill")
            };
            let want = want::add(c, &bus, new, "local")?;
            c.execute(
                "UPDATE want SET body = json_set(body, '$.matched_at', '2026-12-18T00:00:00Z')
                 WHERE id = ?1",
                [&want.id],
            )?;
            Ok(want.title.id)
        })
        .await
        .unwrap();
    let title_id = left_done_without_id(world, "Nora Quill Evergreen").await;
    let (id, other) = (title_id.clone(), holder.clone());
    (world.store)
        .call(move |c| {
            let reason = "Evergreen Nora Quill (2017) has a request";
            bowerbird_wants::warning::not_merged(
                c,
                &id,
                &other,
                (bowerbird_core::KeptApart::HasWant, reason),
                reason.into(),
            )?;
            Ok(())
        })
        .await
        .unwrap();
    let source = Arc::new(EvergreenSource {
        searches: Default::default(),
    });
    let plugins = Plugins {
        metadata_source: source.clone(),
        profiles: profiles(),
        ..world.plugins()
    };
    let engine = world.engine(world.settings(), plugins);
    (title_id, engine, source)
}

/// #2904: the match "Nora Quill Evergreen" tried is refused, as "Evergreen Nora Quill" is
/// wanted by another Want (8.17): `want_list` and `want_get` read Refused, not No answer.
#[tokio::test]
async fn a_match_refused_as_already_wanted_reads_refused() {
    let world = World::new();
    let (title_id, engine, _) = kept_apart(&world).await;

    engine.pace_at(now() + 1).await;

    let want_id = want_of(&world, &title_id).await.id;
    let listed = call(&world, &engine, "want_list").await;
    let item = (listed["items"].as_array().unwrap().iter())
        .find(|item| item["id"] == want_id.as_str())
        .unwrap();
    assert_eq!(item["last_attempt"]["outcome"], "refused", "{item:#}");
    let got = call_with(&world, &engine, "want_get", json!({"want_id": want_id}))
        .await
        .unwrap();
    assert_eq!(got["want"]["last_attempt"]["outcome"], "refused", "{got:#}");
}

/// "Nora Quill Evergreen", kept apart from "Evergreen Nora Quill" by an open `not_merged`,
/// waits on a person: its Want reads `not_merged` in `want_list`, `want_get` and the Title's
/// `title_list` row, not `not_matched` (8.17). Mutation: the fact unread: all three read
/// `not_matched`.
#[tokio::test]
async fn a_want_kept_apart_reads_not_merged() {
    let world = World::new();
    let (title_id, engine, _) = kept_apart(&world).await;

    engine.pace_at(now() + 1).await;

    let want_id = want_of(&world, &title_id).await.id;
    let listed = call(&world, &engine, "want_list").await;
    let item = (listed["items"].as_array().unwrap().iter())
        .find(|item| item["id"] == want_id.as_str())
        .unwrap();
    assert_eq!(item["state"], "not_merged", "{item:#}");
    let got = call_with(&world, &engine, "want_get", json!({"want_id": want_id}))
        .await
        .unwrap();
    assert_eq!(got["want"]["state"], "not_merged", "{got:#}");
    let titles = call(&world, &engine, "title_list").await;
    let row = (titles["items"].as_array().unwrap().iter())
        .find(|item| item["title"]["id"] == title_id.as_str())
        .unwrap();
    assert_eq!(row["want_state"], "not_merged", "{row:#}");
}

/// #2904: "Nora Quill Evergreen", its Want not matched, is searched by neither Search now,
/// its plan nor Pick Release, and no Tracker is asked (1.2).
#[tokio::test]
async fn a_want_not_matched_is_never_searched_when_asked() {
    let world = World::new();
    let feed = FakeFeed::new(false);
    let engine = searching(&world, &feed);
    let title_id = left_without_id(&world, "Nora Quill Evergreen", true).await;

    for input in [
        json!({"title_id": title_id}),
        json!({"title_id": title_id, "plan": true}),
        json!({"title_id": title_id, "release_name": "Nora.Quill.Evergreen.2017.1080p.WEB.h264"}),
    ] {
        let answer = call_with(&world, &engine, "want_search", input.clone())
            .await
            .unwrap();
        assert_eq!(answer["not_searched"], "not_matched", "{input} {answer:#}");
        assert_eq!(answer["jobs"], json!([]), "{input} {answer:#}");
        assert_eq!(answer["part_ids"], json!([]), "{input} {answer:#}");
    }
    let listed = call_with(
        &world,
        &engine,
        "release_list",
        json!({"title_id": title_id}),
    )
    .await;
    assert_eq!(listed.unwrap_err().kind, ErrorKind::Conflict);
    let want_id = want_of(&world, &title_id).await.id;
    let got = call_with(&world, &engine, "want_get", json!({"want_id": want_id}))
        .await
        .unwrap();
    assert_eq!(got["want"]["not_searched"], "not_matched", "{got:#}");
    assert_eq!(engine.search_title(title_id).await.unwrap(), Vec::new());
    a_day(&engine, now() + 1).await;

    assert_eq!(feed.searches(), 0);
}

/// #2904: a Job started on "Nora Quill Evergreen" while it read matched, as an older build
/// started one, ends canceled at its next step once it reads not matched, and asks
/// no Tracker.
#[tokio::test]
async fn a_job_left_running_on_a_want_not_matched_ends_canceled() {
    let world = World::new();
    let feed = FakeFeed::new(false);
    let engine = searching(&world, &feed);
    let title_id = left_without_id(&world, "Nora Quill Evergreen", true).await;
    let set_ids = |ids: serde_json::Value| {
        let (id, ids) = (title_id.clone(), ids.to_string());
        (world.store).call(move |c| {
            c.execute(
                "UPDATE title SET body = json_set(body, '$.ids', json(?2)) WHERE id = ?1",
                (&id, ids),
            )?;
            Ok(())
        })
    };
    set_ids(json!({"tmdb_id": EVERGREEN_TMDB, "imdb_id": null, "tvdb_id": null}))
        .await
        .unwrap();
    let jobs = engine.search_title(title_id.clone()).await.unwrap();
    assert_eq!(jobs.len(), 1, "{jobs:#?}");
    set_ids(json!({"tmdb_id": null, "imdb_id": null, "tvdb_id": null}))
        .await
        .unwrap();

    engine.tick_at(now() + 1).await.unwrap();

    assert_eq!(feed.searches(), 0);
    let got = call_with(&world, &engine, "job_get", json!({"job_id": jobs[0].id}))
        .await
        .unwrap();
    assert_eq!(got["job"]["state"], "canceled", "{got:#}");
}
