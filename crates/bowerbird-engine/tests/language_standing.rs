//! BEHAVIORS.md 2.9 (#2103): `engine.upgrade_language_when_done` says whether a done Want takes
//! a copy in a language with more points from a Feed. The film is English, `original` at 200
//! points and `hungarian` at 100.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

mod common;

use std::sync::Arc;

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::{PartId, TitleId, UserId};
use bowerbird_core::{
    CallContext, Caller, Language, LanguagePoints, PartState, Release, Tag, TagOrigin, WantState,
};
use bowerbird_engine::{Engine, EngineSettings, Plugins};
use bowerbird_rules::Profiles;
use bowerbird_wants::{tag, want};
use common::{World, now};
use serde_json::{Value, json};

const HOUR: i64 = 3600;
const DAY: i64 = 24 * HOUR;
const GB: u64 = 1_000_000_000;

const DUB: &str = "Arrow.Lake.2019.2160p.WEB-DL.HUN-GROUP";
/// Hungarian named first, English, the film's own, beside it (#2049).
const BESIDE: &str = "Arrow.Lake.2019.2160p.WEB-DL.HUN.ENG-GROUP";
const ORIGINAL: &str = "Arrow.Lake.2019.2160p.WEB-DL.ENG-OTHER";
/// More than one language, none listed (#2135).
const MULTI: &str = "Arrow.Lake.2019.2160p.WEB-DL.MULTi-GROUP";

/// 2160p in any size, then 1080p.
fn profiles() -> Profiles {
    common::profiles(json!({"two": {
        "levels": [
            { "resolution": "2160p" },
            { "resolution": "1080p", "target": "4GB/h" },
        ],
    }}))
}

fn release(name: &str, seeders: u32) -> Release {
    Release {
        bytes: Some(20 * GB),
        seeders: Some(seeders),
        ..common::release_from("tracker", name)
    }
}

fn context() -> CallContext {
    CallContext {
        caller: Caller::User(UserId::generate()),
    }
}

struct Harness {
    world: World,
    indexer: Arc<FakeFeed>,
    engine: Engine,
}

impl Harness {
    fn new(upgrade_language_when_done: bool, indexer: Arc<FakeFeed>) -> Self {
        let world = World::new();
        let settings = EngineSettings {
            upgrade_language_when_done,
            languages: vec![
                LanguagePoints::new(Language::Original, 200),
                LanguagePoints::new(Language::Hungarian, 100),
            ],
            ..world.settings()
        };
        let plugins = Plugins {
            indexers: common::indexers(vec![("tracker", indexer.clone())]),
            profiles: profiles(),
            ..world.plugins()
        };
        let engine = world.engine(settings, plugins);
        Self {
            world,
            indexer,
            engine,
        }
    }

    /// The English film Arrow Lake, missing.
    async fn film(&self) -> (TitleId, PartId) {
        let (want, part) = self
            .world
            .matched_film("Arrow Lake", 2019, "two", PartState::Missing, Some(120))
            .await;
        self.english(&want.title.id).await;
        (want.title.id, part)
    }

    async fn english(&self, title_id: &TitleId) {
        let id = title_id.clone();
        self.world
            .store
            .call(move |c| tag::set(c, &id, &Tag::new("english").unwrap(), TagOrigin::Added))
            .await
            .unwrap();
    }

    /// `part` held at `resolution`, `bytes` over two hours, placed from `release_name`.
    async fn hold(
        &self,
        part: PartId,
        path: &str,
        release_name: &str,
        (resolution, bytes): (&str, u64),
    ) {
        let path = path.to_owned();
        let on_disk = self.world.path("films").join(&path);
        std::fs::create_dir_all(on_disk.parent().unwrap()).unwrap();
        std::fs::write(&on_disk, b"").unwrap();
        let release_name = release_name.to_owned();
        let quality =
            format!(r#"{{"source":"web_dl","resolution":"{resolution}","modifier":null}}"#);
        self.world
            .store
            .call(move |c| {
                want::set_part_state(c, &part, PartState::Available)?;
                c.execute(
                    "UPDATE part SET body = json_set(body, '$.running_minutes', 120) WHERE id = ?1",
                    [&part],
                )?;
                let file = common::hold(c, &part, "films", &path, bytes, &quality)?;
                c.execute(
                    "UPDATE media_file SET body = json_set(body, '$.release_name', ?2)
                     WHERE id = ?1",
                    (&file, &release_name),
                )?;
                let title_id = want::part(c, &part)?.title_id;
                want::fulfill(c, &title_id)?;
                Ok(())
            })
            .await
            .unwrap();
    }

    async fn state(&self, title_id: &TitleId) -> WantState {
        let id = title_id.clone();
        let want = self.world.store.call(move |c| want::of_title(c, &id));
        want.await.unwrap().unwrap().state
    }

    /// The film held at 2160p from `release_name`, its Want done.
    async fn done_film(&self, release_name: &str) -> TitleId {
        let (title_id, part) = self.film().await;
        let path = "Arrow Lake (2019)/Arrow Lake (2019).mkv";
        self.hold(part, path, release_name, ("2160p", 20 * GB))
            .await;
        self.engine.tick_at(now()).await.unwrap();
        assert_eq!(self.state(&title_id).await, WantState::Available, "done");
        title_id
    }

    fn registry(&self) -> bowerbird_core::Registry {
        self.world.registry_with(&profiles(), &self.engine)
    }

    async fn call(&self, operation: &str, input: Value) -> Value {
        (self.registry().call(context(), operation, input).await)
            .unwrap_or_else(|error| panic!("{operation}: {}", error.message))
    }

    /// `title_get`'s `wants_better` of the one file.
    async fn wants_better(&self, title_id: &TitleId) -> bool {
        let got = self
            .call("title_get", json!({ "title_id": title_id, "seasons": [1] }))
            .await;
        got["media_files"][0]["wants_better"] == true
    }

    /// A day of the schedule, then `releases` from the Feed.
    async fn a_day_then_feed(&self, start: i64, releases: Vec<Release>) {
        self.engine.follow(start).await;
        for at in (0..DAY).step_by(15 * 60) {
            self.engine.pace_at(start + at).await;
            self.engine.tick_at(start + at).await.unwrap();
        }
        self.indexer.publish(releases);
        self.engine.follow(start + DAY).await;
        self.engine.tick_at(start + DAY).await.unwrap();
        self.engine.tick_at(start + DAY).await.unwrap();
    }

    fn taken(&self) -> Vec<String> {
        let added = self.world.client.added().into_iter();
        added.map(|release| release.name).collect()
    }
}

/// Switched on, a done film in Hungarian takes the original from a Feed, alone or beside
/// another language, and no search runs. Switched off, it takes nothing and wants nothing
/// better.
///
/// Mutation: `wants_better_when_done` ignoring `when_done`: the off case wants better.
#[tokio::test(start_paused = true)]
async fn the_switch_says_whether_a_done_film_swaps_for_a_language_with_more_points() {
    for offered in [ORIGINAL, BESIDE, MULTI] {
        for on in [true, false] {
            let h = Harness::new(on, FakeFeed::new(true));
            let title_id = h.done_film(DUB).await;
            assert_eq!(h.wants_better(&title_id).await, on, "{offered} on: {on}");
            h.a_day_then_feed(now(), vec![release(offered, 5)]).await;
            assert_eq!(h.indexer.searches(), 0, "{offered} on: {on}");
            let expected: &[&str] = if on { &[offered] } else { &[] };
            assert_eq!(h.taken(), expected, "{offered} on: {on}");
        }
    }
}

/// A film held beside another language is in its own: nothing swaps it for its own alone.
///
/// Mutation: `Languages::of` taking the first language stated: the file wants better.
#[tokio::test(start_paused = true)]
async fn a_done_film_held_beside_another_language_is_never_swapped() {
    for held in [BESIDE, MULTI] {
        let h = Harness::new(true, FakeFeed::new(true));
        let title_id = h.done_film(held).await;
        assert!(!h.wants_better(&title_id).await, "{held}");
        h.a_day_then_feed(now(), vec![release(ORIGINAL, 500), release(DUB, 500)])
            .await;
        assert_eq!(h.taken(), Vec::<String>::new(), "{held}");
    }
}

/// Locked wins over the switch.
///
/// Mutation: `judge_held` skipping `is_kept_as_is`: the file wants better.
#[tokio::test(start_paused = true)]
async fn a_locked_film_is_never_swapped_for_a_language() {
    let h = Harness::new(true, FakeFeed::new(true));
    let title_id = h.done_film(DUB).await;
    let set = json!({ "title_id": title_id, "locked": true });
    h.call("title_set", set).await;
    assert!(!h.wants_better(&title_id).await);
    h.a_day_then_feed(now(), vec![release(ORIGINAL, 5)]).await;
    assert_eq!(h.taken(), Vec::<String>::new());
}
