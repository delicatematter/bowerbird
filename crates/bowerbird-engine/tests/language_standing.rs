//! BEHAVIORS.md 2.9 and 4.3 (#2103): a Release in a wanted language alone stands above one
//! holding it beside another, and `engine.upgrade_language_when_done` says whether a done Want
//! takes such a copy from a Feed. The film is English, under the default `[original]`.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

mod common;

use std::sync::Arc;

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::{PartId, TitleId, UserId};
use bowerbird_core::{CallContext, Caller, PartState, Release, Tag, TagOrigin, WantState};
use bowerbird_engine::{Engine, EngineSettings, Plugins};
use bowerbird_rules::Profiles;
use bowerbird_wants::{tag, want};
use common::{World, now};
use serde_json::{Value, json};

const HOUR: i64 = 3600;
const DAY: i64 = 24 * HOUR;
const GB: u64 = 1_000_000_000;

const BESIDE: &str = "Arrow.Lake.2019.2160p.WEB-DL.ENG.HUN-GROUP";
/// The issue.s own case: Hungarian named first, English, the film.s own, beside it (#2049).
const HUN_FIRST: &str = "Arrow.Lake.2019.2160p.WEB-DL.HUN.ENG-GROUP";
const ALONE: &str = "Arrow.Lake.2019.2160p.WEB-DL.ENG-OTHER";
/// More than one language, none listed (#2135).
const MULTI: &str = "Arrow.Lake.2019.2160p.WEB-DL.MULTi-GROUP";
const DUAL_AUDIO: &str = "Arrow.Lake.2019.2160p.WEB-DL.Dual.Audio-GROUP";

/// 2160p in any size, then 1080p.
fn profiles() -> Profiles {
    common::profiles(json!({"two": {
        "levels": [
            { "resolution": "2160p" },
            { "resolution": "1080p", "target": "4GB/h" },
        ],
        "choose_after": "0s",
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

    /// An open Want of the English show Copper Street, its one episode held at 1080p, off
    /// target, from `release_name`.
    async fn open_show(&self, release_name: &str) -> TitleId {
        let want = self
            .world
            .matched_show("Copper Street", 2019, "two", &[(1, 1)], Some(120))
            .await;
        self.english(&want.title.id).await;
        let title_id = want.title.id.clone();
        let parts = self.world.store.call(move |c| want::parts(c, &title_id));
        let part = parts.await.unwrap().remove(0).id;
        let path = "Copper Street (2019)/Season 01/Copper Street - S01E01.mkv";
        self.hold(part, path, release_name, ("1080p", 12 * GB))
            .await;
        assert_ne!(
            self.state(&want.title.id).await,
            WantState::Available,
            "open"
        );
        want.title.id
    }

    fn registry(&self) -> bowerbird_core::Registry {
        let mut registry = self.world.registry_with(&profiles(), &self.engine);
        bowerbird_rules::register(
            &mut registry,
            &profiles(),
            bowerbird_wants::testing::default_languages(),
            bowerbird_wants::want::title_of(self.world.store.clone()),
            self.engine.decide_of(),
        )
        .unwrap();
        registry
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

/// An open Want ranks English alone above English beside Hungarian at the same Level and
/// size, though the other is better seeded. The pick list, `release_explain` and the
/// search agree.
///
/// Mutation: `standing` without its `alone` rung: the better-seeded `ENG.HUN` is best.
#[tokio::test(start_paused = true)]
async fn an_open_want_ranks_a_language_alone_above_it_beside_another() {
    ranks_alone_first(BESIDE).await;
}

/// A `MULTi` or Dual Audio name listing no language is the original beside others, so it
/// ranks below the original alone in every reader (#2135).
///
/// Mutation: `spoken_of` ignoring `several_tracks`: the better-seeded `MULTi` is best.
#[tokio::test(start_paused = true)]
async fn an_open_want_ranks_a_multi_or_dual_audio_name_below_a_language_alone() {
    for beside in [MULTI, DUAL_AUDIO] {
        ranks_alone_first(beside).await;
    }
}

/// [`ALONE`] is best against `beside`, better seeded, in the pick list, `release_explain`
/// and the search.
async fn ranks_alone_first(beside: &str) {
    let found = vec![release(beside, 500), release(ALONE, 5)];
    let h = Harness::new(true, FakeFeed::finding(found.clone()));
    let (title_id, _) = h.film().await;

    let list = h
        .call("release_list", json!({ "title_id": title_id }))
        .await;
    let best: Vec<&Value> = (list["releases"].as_array().unwrap().iter())
        .filter(|row| row["best"] == true)
        .map(|row| &row["name"])
        .collect();
    assert_eq!(best, [ALONE], "{beside}: the pick list: {list:#}");

    let releases: Vec<Value> = (found.iter())
        .map(|r| json!({ "name": r.name, "bytes": r.bytes, "seeders": r.seeders }))
        .collect();
    let explained = h
        .call(
            "release_explain",
            json!({
                "profile_id": "two", "name": "Arrow Lake", "year": 2019,
                "own_languages": ["english"], "running": "2h", "releases": releases,
            }),
        )
        .await;
    let first = &explained["releases"][0];
    assert_eq!(
        first["name"], ALONE,
        "{beside}: release_explain: {explained:#}"
    );
    assert!(
        first["why"]
            .as_str()
            .unwrap()
            .contains("Original audio alone"),
        "{first:#}"
    );

    h.engine.search_title(title_id).await.unwrap();
    h.engine.tick_at(now()).await.unwrap();
    assert_eq!(h.taken(), [ALONE], "{beside}: the search");
}

/// Switched on, a done film held beside another language, named first or second, takes the
/// copy alone from a Feed, and no search runs. Switched off, it takes nothing and wants
/// nothing better.
///
/// Mutation: `wants_better_when_done` ignoring `when_done`: the off case wants better.
/// `can_stand_better` without the beside-another case: the on case takes nothing.
#[tokio::test(start_paused = true)]
async fn the_switch_says_whether_a_done_film_swaps_for_a_language_alone() {
    swaps_only_with_the_switch(&[BESIDE, HUN_FIRST]).await;
}

/// A done film held from a `MULTi` or Dual Audio name holds more than its original, so with
/// the switch on it takes the original alone from a Feed (#2135).
///
/// Mutation: `spoken_of` ignoring `several_tracks`: the on case takes nothing.
#[tokio::test(start_paused = true)]
async fn a_done_film_held_from_a_multi_or_dual_audio_name_swaps_with_the_switch() {
    swaps_only_with_the_switch(&[MULTI, DUAL_AUDIO]).await;
}

/// The issue's own case: switched on, a done film held from `ENG.HUN` takes no `MULTi` or
/// Dual Audio copy, which holds no fewer languages (#2135).
///
/// Mutation: `spoken_of` ignoring `several_tracks`: the `MULTi` copy is taken.
#[tokio::test(start_paused = true)]
async fn a_done_film_never_swaps_for_a_multi_or_dual_audio_name() {
    let h = Harness::new(true, FakeFeed::new(true));
    h.done_film(BESIDE).await;
    h.a_day_then_feed(now(), vec![release(MULTI, 500), release(DUAL_AUDIO, 500)])
        .await;
    assert_eq!(h.taken(), Vec::<String>::new());
}

/// A done film held from each of `held` takes [`ALONE`] from a Feed only when switched on.
async fn swaps_only_with_the_switch(held: &[&str]) {
    for &held in held {
        for on in [true, false] {
            let h = Harness::new(on, FakeFeed::new(true));
            let title_id = h.done_film(held).await;
            assert_eq!(h.wants_better(&title_id).await, on, "{held} on: {on}");
            h.a_day_then_feed(now(), vec![release(ALONE, 5)]).await;
            assert_eq!(h.indexer.searches(), 0, "{held} on: {on}");
            let expected: &[&str] = if on { &[ALONE] } else { &[] };
            assert_eq!(h.taken(), expected, "{held} on: {on}");
        }
    }
}

/// Never upgrade wins over the switch.
///
/// Mutation: `judge_held` skipping `is_kept_as_is`: the file wants better.
#[tokio::test(start_paused = true)]
async fn a_never_upgraded_film_is_never_swapped_for_a_language() {
    let h = Harness::new(true, FakeFeed::new(true));
    let title_id = h.done_film(BESIDE).await;
    let set = json!({ "title_id": title_id, "never_upgrade": true });
    h.call("title_set", set).await;
    assert!(!h.wants_better(&title_id).await);
    h.a_day_then_feed(now(), vec![release(ALONE, 5)]).await;
    assert_eq!(h.taken(), Vec::<String>::new());
}

/// A worse language standing never replaces a better one, though it is on target where the
/// file is not. An open Want's episode held alone off target takes no copy beside another
/// language, and the same copy alone replaces it.
///
/// Mutation: `standing` without its `alone` rung: the on-target copy beside Hungarian is
/// taken.
#[tokio::test(start_paused = true)]
async fn a_language_beside_another_never_replaces_it_alone() {
    let h = Harness::new(true, FakeFeed::new(true));
    let title_id = h
        .open_show("Copper.Street.S01E01.1080p.WEB-DL.ENG-GROUP")
        .await;
    assert!(h.wants_better(&title_id).await, "off target");
    let on_target = |name: &str| Release {
        bytes: Some(8 * GB),
        ..release(name, 500)
    };
    let beside = "Copper.Street.S01E01.1080p.WEB-DL.ENG.HUN-OTHER";
    h.a_day_then_feed(now(), vec![on_target(beside)]).await;
    assert_eq!(h.taken(), Vec::<String>::new());

    let alone = "Copper.Street.S01E01.1080p.WEB-DL.ENG-OTHER";
    h.a_day_then_feed(now() + DAY, vec![on_target(alone)]).await;
    assert_eq!(h.taken(), [alone]);
}
