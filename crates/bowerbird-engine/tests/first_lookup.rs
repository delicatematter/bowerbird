//! `title.lookup` Tasks: the first metadata of a Title not matched yet.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use bowerbird_core::fake::FakeMetadataSource;
use bowerbird_core::id::{ProfileId, TitleId};
use bowerbird_core::plugin::{MetadataSource, PartMetadata, TitleMetadata, TitleQuery};
use bowerbird_core::{ErrorKind, ExternalIds, Kind, OperationError, Scope, date};
use bowerbird_titles::want::{self, NewWant};
use futures::future::{self, BoxFuture};
use serde_json::{Value, json};

use crate::common::{DAY, Rig, World, levels, now};

const HOUR: i64 = 3600;

/// Who made the Want a film has, if it has one.
#[derive(Clone, Copy, PartialEq)]
enum From {
    /// None: a scan found the file.
    Scan,
    Import,
    /// A folder a person matched on the Import tab.
    Folder,
    Person,
}

struct Lookups {
    rig: Rig,
}

impl Lookups {
    /// The source knows each of `films`, by name and TMDB id.
    fn new(films: &[(&str, u64)]) -> Self {
        let titles = films.iter().map(|&(name, tmdb)| TitleMetadata {
            ids: ExternalIds {
                tmdb_id: Some(tmdb),
                ..ExternalIds::default()
            },
            ..TitleMetadata::new(Kind::Film, name, Some(2019))
        });
        Self::over(Arc::new(FakeMetadataSource {
            titles: titles.collect(),
        }))
    }

    fn over(source: Arc<dyn MetadataSource>) -> Self {
        let profiles = json!({ "hd": levels(&["1080p"]) });
        let rig = Rig::with(World::new(), profiles, |plugins| {
            plugins.metadata_source = source;
        });
        Self { rig }
    }

    async fn film(&self, name: &'static str, from: From) -> TitleId {
        let bus = self.rig.bus.clone();
        self.rig
            .store
            .call(move |c| {
                let ids = ExternalIds::default();
                if from == From::Scan {
                    let found = want::title_for(c, Kind::Film, name, Some(2019), &ids)?;
                    let (id, _) = found.unwrap();
                    let part = want::film_part(c, &id)?;
                    let path = format!("{name} (2019)/{name}.mkv");
                    let quality = r#"{"source":"web_dl","resolution":"1080p","modifier":null,"three_d":false,"interlaced":false}"#;
                    crate::common::hold(c, &part, "films", &path, 4, quality)?;
                    return Ok(id);
                }
                let new = NewWant {
                    kind: Kind::Film,
                    name: name.into(),
                    year: Some(2019),
                    ids,
                    scope: Scope::default(),
                    profile_id: ProfileId::new("hd"),
                };
                let want = want::add(c, &bus, new, "local")?;
                match from {
                    From::Import => want::set_imported(c, &want.id)?,
                    From::Folder => want::set_from_disk(c, &want.id)?,
                    From::Scan | From::Person => {}
                }
                Ok(want.title.id)
            })
            .await
            .unwrap()
    }

    async fn queue(&self, at: i64) {
        self.rig.engine.queue_lookups(at).await.unwrap();
    }

    async fn tasks(&self) -> Vec<Value> {
        let list = self.rig.engine.list_tasks(Default::default()).await;
        let list = list.unwrap().page.items;
        list.iter().map(|task| json!(task)).collect()
    }

    /// The queued ones: each one's Title, whether it is in the background, and the seconds from
    /// `at` it waits.
    async fn queued(&self, at: i64) -> Vec<(String, bool, i64)> {
        let tasks = self.tasks().await;
        let queued = tasks.iter().filter(|task| task["state"] == "queued");
        let mut queued: Vec<_> = queued
            .map(|task| {
                let until = task["not_before"].as_str().and_then(date::seconds);
                let name = task["name"].as_str().unwrap().to_owned();
                let background = task["background"].as_bool().unwrap();
                (name, background, until.map_or(0, |until| until - at))
            })
            .collect();
        queued.sort();
        queued
    }

    /// What the one Want's last try came to.
    async fn last_outcome(&self) -> Value {
        let listed = self.rig.call("title_list_wanted", json!({})).await;
        listed["items"][0]["last_attempt"]["outcome"].clone()
    }

    /// Run now on the one Task queued, then its run at `at`.
    async fn run_now(&self, at: i64) {
        let tasks = self.tasks().await;
        let id = serde_json::from_value(tasks[0]["id"].clone()).unwrap();
        let queued = self.rig.engine.run_task_now(id).await.unwrap();
        assert!(queued, "its task waits");
        self.look_up(at).await;
    }

    async fn look_up(&self, at: i64) {
        self.rig.engine.look_up_at(at).await.unwrap();
    }

    async fn matched(&self, id: &TitleId) -> bool {
        let id = id.clone();
        let title = self.rig.store.call(move |c| want::title(c, &id)).await;
        title.unwrap().ids.tmdb_id.is_some()
    }
}

/// What a person asks for, or matches a folder to, is an ordinary Task, one starting each
/// second. What a scan or an Import brought is in the background, until a person asks for it too.
#[tokio::test]
async fn only_what_came_in_bulk_is_looked_up_in_the_background() {
    let l = Lookups::new(&[]);
    l.film("Arrow Lake", From::Scan).await;
    l.film("Bright Harbor", From::Import).await;
    l.film("Copper Tide", From::Person).await;
    l.film("Dry Dock", From::Folder).await;
    let at = now();
    let is = |name: &str, background, wait| (name.to_owned(), background, wait);
    let expected = [
        is("Arrow Lake", true, 0),
        is("Bright Harbor", true, 0),
        is("Copper Tide", false, 0),
        is("Dry Dock", false, 1),
    ];
    for look in ["queued", "none twice"] {
        l.queue(at).await;
        assert_eq!(l.queued(at).await, expected, "{look}");
    }

    l.film("Arrow Lake", From::Person).await;
    l.queue(at).await;
    let queued = l.queued(at).await;
    assert_eq!(queued.len(), 4, "{queued:?}");
    assert_eq!(queued[0], is("Arrow Lake", false, 2), "asked for");
}

/// One background Task runs a second. First look-ups go in the order the films came, and before
/// any refresh, though that was queued first.
#[tokio::test]
async fn first_look_ups_go_one_a_second_before_refreshes() {
    let l = Lookups::new(&[("Arrow Lake", 1), ("Bright Harbor", 2), ("Copper Tide", 3)]);
    let old = l.film("Copper Tide", From::Person).await;
    let at = now();
    l.rig.engine.look_up_at(at).await.unwrap();
    assert!(l.matched(&old).await);
    let refreshes = l.rig.engine.refresh_titles_since(at + 400 * DAY).await;
    assert_eq!(refreshes.unwrap(), 1);

    let first = l.film("Bright Harbor", From::Scan).await;
    let second = l.film("Arrow Lake", From::Scan).await;
    l.queue(at).await;
    let mut seen = Vec::new();
    for n in 0..3 {
        l.rig.engine.work_background_at(at + n).await.unwrap();
        let left = l.queued(at).await.len();
        seen.push((l.matched(&first).await, l.matched(&second).await, left));
    }
    assert_eq!(seen, [(true, false, 2), (true, true, 1), (true, true, 0)]);
}

/// A film the source does not know keeps its one Task, put off an hour, then two. A restart
/// changes neither.
#[tokio::test]
async fn a_miss_waits_in_its_task_through_a_restart() {
    let mut l = Lookups::new(&[]);
    l.film("Arrow Lake", From::Scan).await;
    let at = now();
    let mut tried_at = at;
    for wait in [HOUR, 2 * HOUR] {
        l.queue(tried_at).await;
        l.rig.engine.work_background_at(tried_at).await.unwrap();
        l.rig.restart();
        l.queue(tried_at + 60).await;
        let waits = [("Arrow Lake".to_owned(), true, wait)];
        assert_eq!(l.queued(tried_at).await, waits, "put off");
        let early = tried_at + wait - 1;
        l.rig.engine.work_background_at(early).await.unwrap();
        assert_eq!(l.queued(tried_at).await, waits, "not sooner");
        tried_at += wait;
    }
    assert_eq!(l.tasks().await.len(), 1, "the same task");
}

/// The Task worker puts a miss off with its reason. Canceled, the film gets no other look-up
/// for a day.
#[tokio::test]
async fn a_canceled_look_up_comes_back_a_day_later() {
    let l = Lookups::new(&[]);
    l.film("Arrow Lake", From::Person).await;
    let at = now();
    l.queue(at).await;
    l.rig.engine.run_tasks().await;
    let tasks = l.tasks().await;
    assert_eq!(tasks.len(), 1);
    assert_eq!(tasks[0]["state"], "queued", "tried again later");
    assert!(tasks[0]["reason"].is_string() && tasks[0]["not_before"].is_string());

    let task = serde_json::from_value(tasks[0]["id"].clone()).unwrap();
    l.rig.engine.cancel_task(task).await.unwrap();
    l.queue(at + DAY - HOUR).await;
    assert_eq!(l.queued(at).await, [], "within the day");
    l.queue(at + DAY + HOUR).await;
    assert_eq!(l.queued(at).await.len(), 1, "a day later");
}

/// A cancel counts until the film is asked for again, by a person or a List: then it is looked
/// up at once, as is one that waits after a miss. Asking names a Scope or none, of a film that
/// is wanted or was canceled too.
#[tokio::test]
async fn a_film_asked_for_again_is_looked_up_at_once() {
    let film = json!({ "kind": "film", "name": "Arrow Lake", "year": 2019, "profile_id": "hd" });
    let mut scoped = film.clone();
    scoped["scope"] = json!({});
    for look_up_canceled in [true, false] {
        for film_canceled in [true, false] {
            for asked in [Some(&film), Some(&scoped), None] {
                let case = format!("{look_up_canceled} {film_canceled} {asked:?}");
                let l = Lookups::new(&[]);
                let at = now();
                let added = l.rig.call("title_create", film.clone()).await;
                l.look_up(at).await;
                assert_eq!(l.queued(at).await[0].2, HOUR, "missed: {case}");
                if look_up_canceled {
                    let tasks = l.tasks().await;
                    let id = serde_json::from_value(tasks[0]["id"].clone()).unwrap();
                    l.rig.engine.cancel_task(id).await.unwrap();
                    l.queue(at).await;
                    assert_eq!(l.queued(at).await, [], "canceled: {case}");
                    assert_eq!(l.last_outcome().await, "canceled", "{case}");
                    let reason = &l.tasks().await[0]["reason"];
                    assert_eq!(*reason, Value::Null, "it waits no more: {case}");
                }
                if film_canceled {
                    let title = json!({ "title_id": added["title"]["id"] });
                    l.rig.call("title_cancel", title).await;
                    l.queue(at).await;
                }
                match asked {
                    Some(asked) => {
                        let again = l.rig.call("title_create", asked.clone()).await;
                        let due = again["match_at"].as_str().and_then(date::seconds).unwrap();
                        assert!(due <= now(), "the answer says at once: {case}");
                    }
                    None => drop(l.film("Arrow Lake", From::Person).await),
                }
                l.queue(at).await;
                let queued = l.queued(at).await;
                assert_eq!((queued.len(), queued[0].2), (1, 0), "{case}");
                assert_eq!(
                    l.last_outcome().await,
                    Value::Null,
                    "none ended yet: {case}"
                );
            }
        }
    }
}

/// An imported film that an agent asks for by itself is looked up at once, in sight, and what its
/// match finds missing is asked for: with no Scope as with its own, before a first look-up and
/// after a miss. The other imported films stay in the background.
#[tokio::test]
async fn an_imported_film_asked_for_by_itself_is_an_ordinary_ask() {
    for scope in [None, Some(json!({}))] {
        for missed in [false, true] {
            let case = format!("{scope:?} {missed}");
            let known = Arc::new(Flaky {
                source: FakeMetadataSource {
                    titles: vec![TitleMetadata {
                        ids: ExternalIds {
                            tmdb_id: Some(1),
                            ..ExternalIds::default()
                        },
                        parts: vec![PartMetadata::default()],
                        ..TitleMetadata::new(Kind::Film, "Copper Tide", Some(2019))
                    }],
                },
                down: AtomicBool::new(missed),
            });
            let l = Lookups::over(known.clone());
            let at = now();
            l.film("Arrow Lake", From::Import).await;
            l.film("Bright Harbor", From::Import).await;
            let id = l.film("Copper Tide", From::Import).await;
            l.queue(at).await;
            if missed {
                l.look_up(at).await;
            }
            known.down.store(false, Ordering::Relaxed);
            let mut asked =
                json!({ "kind": "film", "name": "Copper Tide", "year": 2019, "profile_id": "hd" });
            if let Some(scope) = &scope {
                asked["scope"] = scope.clone();
            }
            l.rig.call("title_create", asked).await;
            for look in ["asked", "it stays so"] {
                l.queue(at).await;
                let queued = l.queued(at).await;
                let background: Vec<bool> = queued.iter().map(|task| task.1).collect();
                assert_eq!(background, [true, true, false], "{look}: {case}");
                assert_eq!(queued[2].2, 0, "{look}: {case}");
            }
            l.rig.engine.look_up_at(at).await.unwrap();
            assert!(l.matched(&id).await, "{case}");
            let found_missing: Option<i64> = (l.rig.store)
                .call(move |c| {
                    let sql = "SELECT json_extract(body, '$.found_missing_at') FROM part
                               WHERE title_id = ?1";
                    Ok(c.query_row(sql, [&id], |row| row.get(0))?)
                })
                .await
                .unwrap();
            assert_eq!(found_missing, None, "searched as asked for: {case}");
        }
    }
}

/// The import that runs every hour asks for no film anew: its look-up stays in the background.
#[tokio::test]
async fn an_import_that_runs_again_leaves_a_look_up_as_it_is() {
    let l = Lookups::new(&[]);
    let id = l.film("Arrow Lake", From::Import).await;
    let at = now();
    l.look_up(at).await;
    (l.rig.store)
        .call(move |c| {
            let want = want::of_title(c, &id)?.unwrap();
            let today = date::today();
            want::widen_imported(c, &want.id, &Scope::default(), &today, None).map(drop)
        })
        .await
        .unwrap();
    l.queue(at).await;
    assert_eq!(l.queued(at).await, [("Arrow Lake".into(), true, HOUR)]);
}

/// A source that can be down: it then refuses every call.
struct Flaky {
    source: FakeMetadataSource,
    down: AtomicBool,
}

impl MetadataSource for Flaky {
    fn search<'a>(
        &'a self,
        query: &'a TitleQuery,
    ) -> BoxFuture<'a, Result<Vec<TitleMetadata>, OperationError>> {
        if self.down.load(Ordering::Relaxed) {
            let refused = OperationError::new(ErrorKind::Unavailable, "connection refused");
            return Box::pin(future::ready(Err(refused)));
        }
        self.source.search(query)
    }

    fn lookup<'a>(
        &'a self,
        kind: Kind,
        ids: &'a ExternalIds,
    ) -> BoxFuture<'a, Result<TitleMetadata, OperationError>> {
        self.source.lookup(kind, ids)
    }

    fn requests_sent(&self) -> u64 {
        0
    }
}

fn flaky() -> (Lookups, Arc<Flaky>) {
    let source = Arc::new(Flaky {
        source: FakeMetadataSource { titles: Vec::new() },
        down: true.into(),
    });
    (Lookups::over(source.clone()), source)
}

/// A source whose every search crashes.
struct Crashing;

impl MetadataSource for Crashing {
    fn search<'a>(
        &'a self,
        query: &'a TitleQuery,
    ) -> BoxFuture<'a, Result<Vec<TitleMetadata>, OperationError>> {
        Box::pin(async move { panic!("no answer for {}", query.name) })
    }

    fn lookup<'a>(
        &'a self,
        _: Kind,
        _: &'a ExternalIds,
    ) -> BoxFuture<'a, Result<TitleMetadata, OperationError>> {
        Box::pin(async { panic!("no answer") })
    }

    fn requests_sent(&self) -> u64 {
        0
    }
}

/// A look-up that crashes is tried again after 5 minutes and says why, in the background too.
#[tokio::test]
async fn a_look_up_that_crashes_is_tried_again_with_its_text() {
    for from in [From::Scan, From::Person] {
        let l = Lookups::over(Arc::new(Crashing));
        l.film("Arrow Lake", from).await;
        let at = now();
        l.queue(at).await;
        l.look_up(at).await;
        let wait = ("Arrow Lake".to_owned(), from == From::Scan, 5 * 60);
        assert_eq!(l.queued(at).await, [wait]);
        assert_eq!(l.tasks().await[0]["reason"], "no answer for Arrow Lake");
    }
}

/// While the source does not answer, a look-up waits 5 minutes, then 10. Its first answer about
/// any film makes the others due, once each.
#[tokio::test]
async fn a_source_that_is_back_ends_the_wait_of_every_look_up_that_failed() {
    let (l, source) = flaky();
    l.film("Arrow Lake", From::Person).await;
    let mut at = now();
    for wait in [5 * 60, 10 * 60] {
        l.look_up(at).await;
        assert_eq!(l.queued(at).await, [("Arrow Lake".into(), false, wait)]);
        at += wait;
    }
    l.look_up(at).await;

    source.down.store(false, Ordering::Relaxed);
    l.film("Bright Harbor", From::Person).await;
    l.look_up(at).await;
    l.queue(at).await;
    let waits = l.queued(at).await;
    assert_eq!((waits[0].2, waits[1].2), (0, HOUR), "{waits:?}");

    // It fails again, though the source answers for the other: it waits its turn.
    source.down.store(true, Ordering::Relaxed);
    l.look_up(at).await;
    source.down.store(false, Ordering::Relaxed);
    l.film("Bright Harbor", From::Person).await;
    l.look_up(at).await;
    l.queue(at).await;
    assert_eq!(l.queued(at).await[0].2, 20 * 60);
}

/// Run now that finds nothing new leaves the next try at its time, after no answer as after a
/// miss, however often it is pressed.
#[tokio::test]
async fn run_now_adds_nothing_to_the_wait() {
    for (down, wait) in [(true, 5 * 60), (false, HOUR)] {
        let (l, source) = flaky();
        source.down.store(down, Ordering::Relaxed);
        l.film("Arrow Lake", From::Person).await;
        let at = now();
        l.look_up(at).await;
        for pressed in [30, 60] {
            l.run_now(at + pressed).await;
            assert_eq!(l.queued(at).await[0].2, wait, "down: {down}");
        }
        l.look_up(at + wait).await;
        let next = l.queued(at + wait).await[0].2;
        assert_eq!(next, 2 * wait, "down: {down}, the second in a row");
    }
}

/// A film matched by other means, or let go, leaves no Task behind.
#[tokio::test]
async fn a_look_up_no_longer_needed_ends() {
    let l = Lookups::new(&[]);
    let id = l.film("Arrow Lake", From::Scan).await;
    let at = now();
    l.queue(at).await;
    assert_eq!(l.queued(at).await.len(), 1);
    (l.rig.store)
        .call(move |c| {
            c.execute(
                "UPDATE title SET body = json_set(body, '$.ids.tmdb_id', 7,
                    '$.metadata_at', '2026-12-11T00:00:00Z') WHERE id = ?1",
                [&id],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    l.queue(at).await;
    assert_eq!(l.queued(at).await, []);
}

/// Never answers.
struct Silent;

impl MetadataSource for Silent {
    fn search<'a>(
        &'a self,
        _: &'a TitleQuery,
    ) -> BoxFuture<'a, Result<Vec<TitleMetadata>, OperationError>> {
        Box::pin(future::pending())
    }

    fn lookup<'a>(
        &'a self,
        _: Kind,
        _: &'a ExternalIds,
    ) -> BoxFuture<'a, Result<TitleMetadata, OperationError>> {
        Box::pin(future::pending())
    }

    fn requests_sent(&self) -> u64 {
        0
    }
}

/// Look-ups that wait on a slow source leave a place for a move or a removal.
#[tokio::test(start_paused = true)]
async fn look_ups_never_take_every_place() {
    let l = Lookups::over(Arc::new(Silent));
    for name in ["Arrow Lake", "Bright Harbor", "Copper Tide", "Dry Dock"] {
        l.film(name, From::Person).await;
    }
    l.queue(now()).await;
    let working = l.rig.engine.run_tasks();
    let ended = tokio::time::timeout(std::time::Duration::from_secs(10), working).await;
    assert!(ended.is_err());
    let tasks = l.tasks().await;
    let running = tasks.iter().filter(|task| task["state"] == "running");
    assert_eq!((running.count(), tasks.len()), (3, 4));
}
