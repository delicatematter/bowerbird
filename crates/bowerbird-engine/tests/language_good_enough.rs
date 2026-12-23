//! BEHAVIORS.md 2.9 (#1585): a file is good enough only in the language with the most
//! points on `engine.languages`. Each file here is at the top Level, which has no target, so only its
//! language can make it want better.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

use crate::common;

use std::sync::Arc;

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::{PartId, TitleId};
use bowerbird_core::plugin::TitleFacts;
use bowerbird_core::{
    CallContext, Caller, Language, LanguagePoints, PartState, Release, Tag, TagOrigin, WantState,
};
use bowerbird_engine::{Engine, EngineSettings, Plugins};
use bowerbird_profiles::Profiles;
use bowerbird_wants::{tag, want};
use common::{World, now};
use serde_json::json;

const HOUR: i64 = 3600;
const DAY: i64 = 24 * HOUR;
const GB: u64 = 1_000_000_000;

const ORIGINAL_AND_HUNGARIAN: &[LanguagePoints] = &[
    LanguagePoints::new(Language::Original, 200),
    LanguagePoints::new(Language::Hungarian, 100),
];

/// 2160p in any size, then 1080p with a target.
fn profiles() -> Profiles {
    common::profiles(json!({"two": {
        "levels": [
            { "resolution": "2160p" },
            { "resolution": "1080p", "target": "4GB/h" },
        ],
    }}))
}

fn release(name: &str) -> Release {
    Release {
        bytes: Some(20 * GB),
        ..common::release_from("tracker", name)
    }
}

struct Harness {
    world: World,
    indexer: Arc<FakeFeed>,
    engine: Engine,
}

impl Harness {
    fn new(languages: &[LanguagePoints]) -> Self {
        let world = World::new();
        let indexer = FakeFeed::new(true);
        let settings = EngineSettings {
            languages: languages.to_vec(),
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

    /// `part` held at 2160p, placed from the Release `release_name`.
    async fn hold(&self, part: PartId, path: &str, release_name: &str) {
        let path = path.to_owned();
        let release_name = release_name.to_owned();
        let on_disk = self.world.path("films").join(&path);
        std::fs::create_dir_all(on_disk.parent().unwrap()).unwrap();
        std::fs::write(&on_disk, b"").unwrap();
        self.world
            .store
            .call(move |c| {
                want::set_part_state(c, &part, PartState::Available)?;
                c.execute(
                    "UPDATE part SET body = json_set(body, '$.running_minutes', 120) WHERE id = ?1",
                    [&part],
                )?;
                let quality = r#"{"source":"web_dl","resolution":"2160p","modifier":null}"#;
                let id = common::hold(c, &part, "films", &path, 20 * GB, quality)?;
                c.execute(
                    "UPDATE media_file SET body = json_set(body, '$.release_name', ?2)
                     WHERE id = ?1",
                    (&id, &release_name),
                )?;
                // As a placement does, so no pace sees it open first.
                let title_id = want::part(c, &part)?.title_id;
                want::fulfill(c, &title_id)?;
                Ok(())
            })
            .await
            .unwrap();
    }

    /// An open show Want, its one episode held from `release_name`.
    async fn open_show(&self, release_name: &str) -> TitleId {
        let want = self
            .world
            .matched_show("Copper Street", 2019, "two", &[(1, 1)], Some(120))
            .await;
        let title_id = want.title.id.clone();
        let parts = self.world.store.call(move |c| want::parts(c, &title_id));
        let part = parts.await.unwrap().remove(0).id;
        let path = "Copper Street (2019)/Season 01/Copper Street - S01E01.mkv";
        self.hold(part, path, release_name).await;
        assert_ne!(
            self.state(&want.title.id).await,
            WantState::Available,
            "open"
        );
        want.title.id
    }

    /// A film Want, its file held from `release_name`: Done.
    async fn done_film(&self, release_name: &str) -> TitleId {
        let (want, part) = self
            .world
            .matched_film("Arrow Lake", 2019, "two", PartState::Missing, Some(120))
            .await;
        let path = "Arrow Lake (2019)/Arrow Lake (2019).mkv";
        self.hold(part, path, release_name).await;
        self.run(now()).await;
        assert_eq!(
            self.state(&want.title.id).await,
            WantState::Available,
            "done"
        );
        want.title.id
    }

    async fn state(&self, title_id: &TitleId) -> WantState {
        let title_id = title_id.clone();
        let want = self.world.store.call(move |c| want::of_title(c, &title_id));
        want.await.unwrap().unwrap().state
    }

    async fn run(&self, now: i64) {
        self.engine.pace_at(now).await;
        self.engine.tick_at(now).await.unwrap();
    }

    async fn backlog_search_a_day(&self, start: i64) {
        for at in (0..DAY).step_by(common::LOOK) {
            self.run(start + at).await;
        }
    }

    async fn feed(&self, now: i64, releases: Vec<Release>) {
        self.indexer.publish(releases);
        self.engine.follow(now).await;
        self.engine.tick_at(now).await.unwrap();
        self.engine.tick_at(now).await.unwrap();
    }

    /// `title_get`'s `wants_better` of the Title's one file.
    async fn wants_better(&self, title_id: &TitleId) -> bool {
        let registry = self.world.registry_with(&profiles(), &self.engine);
        let context = CallContext {
            caller: Caller::User(bowerbird_core::id::UserId::generate()),
        };
        let got = registry
            .call(
                context,
                "title_get",
                json!({ "title_id": title_id, "seasons": [1] }),
            )
            .await
            .unwrap();
        got["media_files"][0]["wants_better"] == true
    }

    fn taken(&self) -> Vec<String> {
        let added = self.world.client.added().into_iter();
        added.map(|release| release.name).collect()
    }
}

/// An open Want's episode in Hungarian is searched by the backlog search at the usual pace, and the
/// original replaces it.
#[tokio::test(start_paused = true)]
async fn an_open_wants_file_in_a_language_with_fewer_points_is_searched_for_the_most() {
    let h = Harness::new(ORIGINAL_AND_HUNGARIAN);
    let start = now();
    h.engine.follow(start).await;
    let title_id = h
        .open_show("Copper.Street.S01E01.2160p.WEB-DL.HUN-GROUP")
        .await;
    assert!(h.wants_better(&title_id).await);

    h.backlog_search_a_day(start).await;
    assert_eq!(h.indexer.searches(), 2, "the episode, then its season");
    assert!(h.taken().is_empty(), "nothing better found");

    let original = "Copper.Street.S01E01.2160p.WEB-DL-GROUP";
    h.indexer.find(vec![release(original)]);
    h.backlog_search_a_day(start + DAY).await;
    assert_eq!(h.indexer.searches(), 3, "once a day");
    assert_eq!(h.taken(), [original]);
}

/// A done Want's file in Hungarian is never searched for, and takes the original from a Feed,
/// never another Hungarian copy.
#[tokio::test(start_paused = true)]
async fn a_done_wants_file_in_a_language_with_fewer_points_takes_the_most_from_a_feed() {
    let h = Harness::new(ORIGINAL_AND_HUNGARIAN);
    let start = now();
    h.engine.follow(start).await;
    let title_id = h.done_film("Arrow.Lake.2019.2160p.WEB-DL.HUN-GROUP").await;
    assert!(h.wants_better(&title_id).await);

    h.backlog_search_a_day(start).await;
    assert_eq!(h.indexer.searches(), 0, "no backlog search for a done Want");

    let dub = "Arrow.Lake.2019.2160p.BluRay.HUN-OTHER";
    h.feed(start + DAY, vec![release(dub)]).await;
    assert!(h.taken().is_empty(), "the same language");

    let original = "Arrow.Lake.2019.2160p.WEB-DL-GROUP";
    h.feed(start + DAY + HOUR, vec![release(original)]).await;
    assert_eq!(h.taken(), [original]);
}

/// The default `[original]` searches nothing for a language: an original file at the top Level
/// is good enough, and so is one in a language off the list.
#[tokio::test(start_paused = true)]
async fn by_default_a_file_at_the_top_level_wants_nothing_better() {
    for held in [
        "Copper.Street.S01E01.2160p.WEB-DL-GROUP",
        "Copper.Street.S01E01.2160p.WEB-DL.FRENCH-GROUP",
    ] {
        let h = Harness::new(&[Language::Original.into()]);
        let start = now();
        h.engine.follow(start).await;
        let title_id = h.open_show(held).await;
        assert!(!h.wants_better(&title_id).await, "{held}");
        h.backlog_search_a_day(start).await;
        assert_eq!(h.indexer.searches(), 0, "{held}");
    }
}

/// The show in the language a metadata source names by `code`.
async fn show_in(h: &Harness, code: &str) {
    let facts = TitleFacts {
        original_language: bowerbird_core::Language::two_letter(code).map(str::to_owned),
        ..TitleFacts::default()
    };
    h.world
        .matched_show_with("Copper Street", 2019, "two", &[(1, 1)], Some(120), facts)
        .await;
}

/// #1661: a Release naming the show's own language is the original, from either source's code.
#[tokio::test(start_paused = true)]
async fn a_show_takes_a_release_naming_its_own_language() {
    for (code, word) in [
        ("mal", "Malayalam"),
        ("vie", "VIETNAMESE"),
        ("nno", "NORWEGIAN"),
    ] {
        let h = Harness::new(&[Language::Original.into()]);
        let start = now();
        h.engine.follow(start).await;
        show_in(&h, code).await;
        let name = format!("Copper.Street.S01E01.2160p.WEB-DL.{word}-GROUP");
        h.feed(start, vec![release(&name)]).await;
        assert_eq!(h.taken(), [name], "{code}");
    }
}

/// Its own language is not every language: a Hindi dub of a Malayalam show is refused.
#[tokio::test(start_paused = true)]
async fn a_show_refuses_a_dub_into_another_language() {
    let h = Harness::new(&[Language::Original.into()]);
    let start = now();
    h.engine.follow(start).await;
    show_in(&h, "mal").await;
    h.feed(
        start,
        vec![release("Copper.Street.S01E01.2160p.WEB-DL.Hindi-GROUP")],
    )
    .await;
    assert_eq!(h.taken(), Vec::<String>::new());
}

/// #1662: an episode's own title is not its audio. `The.French.Lesson` is the original.
#[tokio::test(start_paused = true)]
async fn an_episode_title_naming_a_language_is_not_a_dub() {
    let h = Harness::new(&[Language::Original.into()]);
    let start = now();
    h.engine.follow(start).await;
    h.world
        .matched_show("Copper Street", 2019, "two", &[(1, 1)], Some(120))
        .await;
    let name = "Copper.Street.S01E01.The.French.Lesson.2160p.WEB-DL-GROUP";
    h.feed(start, vec![release(name)]).await;
    assert_eq!(h.taken(), [name]);
}

/// #1662: a held file is read the same way. With French at fewer points, an original episode
/// whose title names French wants nothing better.
#[tokio::test(start_paused = true)]
async fn a_held_episode_whose_title_names_a_language_is_good_enough() {
    let h = Harness::new(&[
        LanguagePoints::new(Language::Original, 100),
        LanguagePoints::new(Language::French, 50),
    ]);
    let start = now();
    h.engine.follow(start).await;
    let title_id = h
        .open_show("Copper.Street.S01E01.The.French.Lesson.2160p.WEB-DL-GROUP")
        .await;
    assert!(!h.wants_better(&title_id).await);
    h.backlog_search_a_day(start).await;
    assert_eq!(h.indexer.searches(), 0);
}

/// #1663: a language beside a subtitle word names subtitles, not the audio. `KOR` alone is
/// the Korean film's own language. `Subbed` is left out: it means hardcoded subtitles, which
/// their own Rule refuses.
#[tokio::test(start_paused = true)]
async fn subtitles_are_not_audio() {
    let mut refused = Vec::new();
    for name in [
        "Arrow.Lake.2019.2160p.WEB-DL-GROUP",
        "Arrow.Lake.2019.2160p.WEB-DL.KOR-GROUP",
        "Arrow.Lake.2019.2160p.WEB-DL.ENG.SUB-GROUP",
        "Arrow.Lake.2019.2160p.WEB-DL.English.Subs-GROUP",
        "Arrow.Lake.2019.2160p.WEB-DL.SPA.SUBTITLES-GROUP",
    ] {
        let h = Harness::new(&[Language::Original.into()]);
        let start = now();
        h.engine.follow(start).await;
        let (want, _) = h
            .world
            .matched_film("Arrow Lake", 2019, "two", PartState::Missing, Some(120))
            .await;
        let id = want.title.id.clone();
        h.world
            .store
            .call(move |c| tag::set(c, &id, &Tag::new("korean").unwrap(), TagOrigin::Added))
            .await
            .unwrap();
        h.feed(start, vec![release(name)]).await;
        if h.taken().is_empty() {
            refused.push(name);
        }
    }
    assert!(refused.is_empty(), "refused: {refused:?}");
}
