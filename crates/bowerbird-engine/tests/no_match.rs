//! BEHAVIORS.md 1.39: a Want's ids each looked up alone, and its `no_match` Warning.
//! 1.2: a Title with no id is not matched; a Want not matched is never
//! searched.
#![allow(clippy::unwrap_used, reason = "tests")]

use crate::common;

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::{ProfileId, TitleId, WantId};
use bowerbird_core::plugin::{MetadataSource, PartMetadata, TitleMetadata, TitleQuery};
use bowerbird_core::{
    ErrorKind, ExternalIds, Kind, OperationError, PartState, Scope, Want, WantState, WarningKind,
};
use bowerbird_wants::want::{self, NewWant};
use common::{DAY, Rig, Uncached, World, levels, now};
use futures::FutureExt as _;
use futures::future::BoxFuture;
use serde_json::{Value, json};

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

/// An Engine over `world` that asks `source`, under the Profile `p`.
fn asking(world: World, source: Arc<dyn MetadataSource>) -> Rig {
    let profiles = json!({ "p": levels(&["1080p"]) });
    Rig::with(world, profiles, |plugins| plugins.metadata_source = source)
}

/// [`asking`] a source that knows no film, with a Tracker.
fn searching(world: World) -> (Rig, Arc<FakeFeed>) {
    let feed = FakeFeed::new(false);
    let profiles = json!({ "p": levels(&["1080p"]) });
    let rig = Rig::with(world, profiles, |plugins| {
        plugins.metadata_source = Arc::new(OneIdSource::default());
        plugins.indexers = common::indexers(vec![("tracker", feed.clone())]);
    });
    (rig, feed)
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

async fn wanted(world: &World, name: &str, ids: ExternalIds) -> WantId {
    let bus = world.bus.clone();
    let new = NewWant {
        year: Some(2003),
        ids,
        ..film(name)
    };
    (world.store)
        .call(move |c| Ok(want::add(c, &bus, new, "local")?.id))
        .await
        .unwrap()
}

/// Three tries in a row finding nothing by id raise one Warning per Want naming the ids tried,
/// one id or both; a fourth raises none. A Want with no id raises none. The source then has
/// the film only under its IMDb id: the Want carrying both ids matches, which closes its own.
#[tokio::test]
async fn a_want_whose_ids_find_nothing_three_times_warns_once_until_one_of_them_matches() {
    let source = Arc::new(OneIdSource::default());
    let rig = asking(World::new(), source.clone());
    let one_id = ExternalIds {
        tmdb_id: Some(TMDB),
        ..ExternalIds::default()
    };
    let both_ids = ExternalIds {
        imdb_id: Some(IMDB.into()),
        ..one_id.clone()
    };
    let both = wanted(&rig, NAME, both_ids).await;
    let other = ExternalIds {
        tmdb_id: Some(TMDB + 1),
        ..one_id
    };
    let one = wanted(&rig, "Quiet Harbor", other).await;
    wanted(&rig, "Paper Lanterns", ExternalIds::default()).await;
    // A try in the second the Want was added reads as before it, and is forgotten.
    let start = now() + 1;
    let open = || rig.open_warnings(WarningKind::NoMatch);
    for round in 0..2 {
        rig.engine.pace_at(start + round * DAY).await;
    }
    assert!(open().await.is_empty(), "two tries raise nothing");
    rig.engine.pace_at(start + 2 * DAY).await;
    let warned = open().await;
    let mut named: Vec<_> = (warned.iter())
        .map(|open| {
            let name = open.title.as_ref().unwrap().name.as_str();
            (name, open.want_id.as_ref(), open.reason.as_deref())
        })
        .collect();
    named.sort_unstable_by_key(|&(name, ..)| name);
    let (tried_both, tried_one) = (
        format!("tmdb:{TMDB}, imdb:{IMDB}"),
        format!("tmdb:{}", TMDB + 1),
    );
    assert_eq!(
        named,
        [
            (NAME, Some(&both), Some(tried_both.as_str())),
            ("Quiet Harbor", Some(&one), Some(tried_one.as_str())),
        ],
        "a third try warns"
    );
    rig.engine.pace_at(start + 3 * DAY).await;
    assert_eq!(open().await, warned, "a fourth try raises none");

    source.knows();
    rig.engine.pace_at(start + 4 * DAY).await;
    let id = both.clone();
    let matched = rig.store.call(move |c| want::get(c, &id)).await.unwrap();
    assert!(matched.matched, "by its IMDb id: {matched:#?}");
    let left: Vec<_> = (open().await.into_iter())
        .map(|open| open.want_id)
        .collect();
    assert_eq!(left, [Some(one)], "the match closes its own");
}

/// The film `name` as an older build left it: `metadata_at` and no id, its file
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

/// A day of the worker's rounds from `start`, its searches included.
async fn a_day(rig: &Rig, start: i64) {
    rig.engine.follow(start).await;
    for at in (0..DAY).step_by(common::LOOK) {
        rig.pace(start + at).await;
    }
}

/// Every Want, Title and Part row as stored, less the mark that its look-up is still to queue.
async fn rows(world: &World) -> Vec<(String, String)> {
    (world.store)
        .call(|c| {
            let mut statement = c.prepare(
                "SELECT 'want ' || id, json_remove(body, '$.look_up_asked') FROM want UNION ALL SELECT 'title ' || id, body FROM title
                 UNION ALL SELECT 'part ' || id, body FROM part ORDER BY 1",
            )?;
            let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
            Ok(rows.collect::<Result<_, _>>()?)
        })
        .await
        .unwrap()
}

async fn set_ids(world: &World, title_id: &TitleId, ids: &Value) {
    let (id, ids) = (title_id.clone(), ids.to_string());
    (world.store)
        .call(move |c| {
            c.execute(
                "UPDATE title SET body = json_set(body, '$.ids', json(?2)) WHERE id = ?1",
                (&id, ids),
            )?;
            Ok(())
        })
        .await
        .unwrap();
}

/// Two Titles an older build left with `metadata_at` and no id: "Nora Quill Evergreen",
/// its Want stored as matched, and "Glass Orchard Bonus Disc", asked for only now. Both Wants need a
/// match and wait in the match list, and the start and the tries rewrite no stored row.
/// Neither the worker, Search now, its plan nor Choose searches for one (1.2, 8.38).
#[tokio::test]
async fn a_want_on_a_title_with_no_id_needs_a_match_and_is_never_searched() {
    let world = World::new();
    let quill = left_without_id(&world, "Nora Quill Evergreen", true).await;
    let bonus = left_without_id(&world, "Glass Orchard Bonus Disc", false).await;
    let bus = world.bus.clone();
    (world.store)
        .call(move |c| want::add(c, &bus, film("Glass Orchard Bonus Disc"), "local"))
        .await
        .unwrap();
    let before = rows(&world).await;
    let (rig, feed) = searching(world);
    let start = now() + 1;
    a_day(&rig, start).await;

    assert_eq!(rows(&rig).await, before, "a day: no stored row changed");
    assert_eq!(feed.searches(), 0, "a day");
    for title_id in [&quill, &bonus] {
        let want = want_of(&rig, title_id).await;
        assert_eq!(want.state, WantState::NotMatched, "a day: {want:#?}");
        let one = json!({ "title_id": title_id });
        let listed = rig.call("match_attempt_list", one).await;
        assert_eq!(listed["total"], 1, "a day: {listed:#}");
    }

    for input in [
        json!({"title_id": quill}),
        json!({"title_id": quill, "plan": true}),
        json!({"title_id": quill, "release_name": "Nora.Quill.Evergreen.2017.1080p.WEB.h264"}),
    ] {
        let picks = input.get("release_name").is_some();
        let operation = if picks {
            "title_set_pick"
        } else {
            "title_search"
        };
        let answer = rig.call(operation, input.clone()).await;
        assert_eq!(answer["not_searched"], "not_matched", "{input} {answer:#}");
        assert_eq!(answer["jobs"], json!([]), "{input} {answer:#}");
        assert_eq!(answer["part_ids"], json!([]), "{input} {answer:#}");
    }
    let listed = rig.try_call("title_list_releases", json!({"title_id": quill}));
    assert_eq!(listed.await.unwrap_err().kind, ErrorKind::Conflict);
    let want_id = want_of(&rig, &quill).await.id;
    let got = rig.call("title_read", json!({"want_id": want_id})).await;
    assert_eq!(got["want"]["not_searched"], "not_matched", "{got:#}");
    assert_eq!(rig.engine.search_title(quill).await.unwrap(), Vec::new());
    a_day(&rig, start + DAY).await;
    assert_eq!(feed.searches(), 0, "a day after it was asked");
}

/// One id from any source is enough; none is not, whatever is stored beside it.
#[tokio::test]
async fn a_title_with_one_id_stays_matched() {
    let world = World::new();
    let title_id = left_without_id(&world, NAME, true).await;
    for (ids, matched) in [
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
    ] {
        set_ids(&world, &title_id, &ids).await;
        assert_eq!(want_of(&world, &title_id).await.matched, matched, "{ids}");
    }
}

/// [`left_without_id`] matched, and marked done on 2026-12-18 by the older build that read
/// it as matched.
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

/// "Glass Orchard Bonus Disc", done and matched by an older build with no id, reads open and
/// Needs a match, with a next match time. The next round tries it once, and it is listed with
/// its reason and counted waiting. The start and the try rewrite no stored row.
#[tokio::test]
async fn a_done_want_on_a_title_with_no_id_reads_open_and_is_tried_for_a_match() {
    let world = World::new();
    let title_id = left_done_without_id(&world, "Glass Orchard Bonus Disc").await;
    let before = rows(&world).await;
    let source = Arc::new(Uncached::new(Arc::new(OneIdSource::default())));
    let rig = asking(world, source.clone());

    let listed = rig.call("title_list_wanted", json!({})).await;
    assert_eq!(listed["open"], 1, "at the start: {listed:#}");
    let item = &listed["items"][0];
    assert_eq!(item["title"]["id"], title_id.as_str(), "{listed:#}");
    assert_eq!(item["state"], "not_matched", "at the start");
    assert!(item["match_at"].is_string(), "at the start: {listed:#}");

    rig.engine.pace_at(now() + 1).await;
    assert_eq!(source.requests_sent(), 1, "one search by name");
    assert_eq!(rows(&rig).await, before, "no stored row changed");
    let listed = rig.call("match_attempt_list", json!({})).await;
    assert_eq!(listed["total"], 1, "tried: {listed:#}");
    let item = &listed["items"][0];
    assert_eq!(item["title_id"], title_id.as_str(), "tried: {listed:#}");
    let reason = item["reason"].as_str();
    assert!(reason.is_some_and(|reason| !reason.is_empty()), "tried");
    assert_eq!(listed["wants_waiting"], 1, "tried: {listed:#}");
}

/// "Evergreen Nora Quill" (2017) with an id, as the source lists it, also known as
/// "Nora Quill Evergreen". Any search and any lookup finds it.
#[derive(Default)]
struct EvergreenSource {
    searches: AtomicU32,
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
        self.searches.fetch_add(1, Ordering::Relaxed);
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

/// "Nora Quill Evergreen" left kept apart from "Evergreen Nora Quill" as an older build left
/// it, with a source that finds the other.
async fn kept_apart() -> (TitleId, Rig, Arc<EvergreenSource>) {
    let world = World::new();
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
    let title_id = left_done_without_id(&world, "Nora Quill Evergreen").await;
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
    let source = Arc::new(EvergreenSource::default());
    let rig = asking(world, source.clone());
    (title_id, rig, source)
}

/// "Nora Quill Evergreen", done and matched by an older build with no id, is kept
/// apart from "Evergreen Nora Quill", which holds its id under a Want of its own. Its try
/// is refused, listed with the reason, and waits out the backoff like a miss. The Want's last
/// attempt reads Refused, not No answer. An open `not_merged` waits on a person, so the
/// Want reads `not_merged` everywhere, not `not_matched` (8.17).
#[tokio::test]
async fn a_title_kept_apart_from_the_wanted_one_reads_refused_and_not_merged() {
    let (title_id, rig, source) = kept_apart().await;
    let searches = || source.searches.load(Ordering::Relaxed);

    rig.engine.pace_at(now() + 1).await;
    assert_eq!(searches(), 1, "tried");
    rig.engine.pace_at(now() + 60).await;
    assert_eq!(searches(), 1, "backs off like a miss");

    let want = want_of(&rig, &title_id).await;
    assert!(!want.matched, "refused");
    let listed = rig.call("match_attempt_list", json!({})).await;
    let item = &listed["items"][0];
    assert_eq!(item["title_id"], title_id.as_str(), "{listed:#}");
    let reason = item["reason"].as_str().unwrap();
    assert!(reason.contains("already wanted"), "{reason}");
    assert_eq!(listed["wants_waiting"], 1, "{listed:#}");

    let row = |answer: &Value, id: &str, of: &str| -> Value {
        let mut items = answer["items"].as_array().unwrap().iter();
        let row = items.find(|item| item.pointer(id).is_some_and(|id| id == of));
        row.unwrap().clone()
    };
    let listed = rig.call("title_list_wanted", json!({})).await;
    let got = rig.call("title_read", json!({"want_id": want.id})).await;
    for want in [&row(&listed, "/id", want.id.as_str()), &got["want"]] {
        assert_eq!(want["last_attempt"]["outcome"], "refused", "{want:#}");
        assert_eq!(want["state"], "not_merged", "{want:#}");
    }
    let titles = rig.call("title_list", json!({})).await;
    let title = row(&titles, "/title/id", title_id.as_str());
    assert_eq!(title["want_state"], "not_merged", "{title:#}");
}

/// A Job started on "Nora Quill Evergreen" while it read matched, as an older build
/// started one, ends canceled at its next step once it reads not matched, and asks
/// no Tracker.
#[tokio::test]
async fn a_job_left_running_on_a_want_not_matched_ends_canceled() {
    let world = World::new();
    let title_id = left_without_id(&world, "Nora Quill Evergreen", true).await;
    let (rig, feed) = searching(world);
    let one_id = json!({"tmdb_id": EVERGREEN_TMDB, "imdb_id": null, "tvdb_id": null});
    set_ids(&rig, &title_id, &one_id).await;
    let jobs = rig.engine.search_title(title_id.clone()).await.unwrap();
    assert_eq!(jobs.len(), 1, "{jobs:#?}");
    let none = json!({"tmdb_id": null, "imdb_id": null, "tvdb_id": null});
    set_ids(&rig, &title_id, &none).await;

    rig.engine.tick_at(now() + 1).await.unwrap();

    assert_eq!(feed.searches(), 0);
    let got = rig.call("job_get", json!({"job_id": jobs[0].id})).await;
    assert_eq!(got["job"]["state"], "canceled", "{got:#}");
}
