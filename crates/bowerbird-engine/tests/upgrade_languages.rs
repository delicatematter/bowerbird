//! BEHAVIORS.md 2.3 (#1565): an upgrade ranks a Release above the held file as the
//! ranking does, Level and language by their points. A Feed brings each Release to an open Want
//! whose one episode is held off its target.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

use crate::common;

use std::sync::Arc;

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::PartId;
use bowerbird_core::{Language, LanguagePoints, PartState, Release};
use bowerbird_engine::{Engine, EngineSettings, Plugins};
use bowerbird_wants::want;
use common::{World, now};
use serde_json::json;

const GB: u64 = 1_000_000_000;

/// 2160p, then 1080p with a target: a two-hour 1080p file of 6 GB is off it, 8 GB on it.
fn plugins(world: &World, indexer: &Arc<FakeFeed>) -> Plugins {
    Plugins {
        indexers: common::indexers(vec![("tracker", indexer.clone())]),
        profiles: common::profiles(json!({"two": {
            "levels": [
                { "resolution": "2160p" },
                { "resolution": "1080p", "target": "4GB/h" },
            ],
        }})),
        ..world.plugins()
    }
}

fn release(name: &str, gb: u64) -> Release {
    Release {
        bytes: Some(gb * GB),
        ..common::release_from("tracker", name)
    }
}

const ORIGINAL_AND_HUNGARIAN: &[LanguagePoints] = &[
    LanguagePoints::new(Language::Original, 2000),
    LanguagePoints::new(Language::Hungarian, 100),
];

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
        let engine = world.engine(settings, plugins(&world, &indexer));
        Self {
            world,
            indexer,
            engine,
        }
    }

    /// An open Want for one two-hour episode, held at 1080p, 6 GB, off target: in a file
    /// named `file`, placed from the Release `release_name` when one is given.
    async fn hold(&self, file: &str, release_name: Option<&str>) {
        self.hold_from(file, release_name, None).await;
    }

    /// [`Self::hold`], placed from a Release whose Category states `category_language`.
    async fn hold_from(
        &self,
        file: &str,
        release_name: Option<&str>,
        category_language: Option<Language>,
    ) {
        let want = self
            .world
            .matched_show("Copper Street", 2019, "two", &[(1, 1)], Some(120))
            .await;
        let title_id = want.title.id.clone();
        let parts = self.world.store.call(move |c| want::parts(c, &title_id));
        let part: PartId = parts.await.unwrap().remove(0).id;
        let path = format!("Copper Street (2019)/Season 01/{file}");
        let on_disk = self.world.path("films").join(&path);
        std::fs::create_dir_all(on_disk.parent().unwrap()).unwrap();
        std::fs::write(&on_disk, b"").unwrap();
        let release_name = release_name.map(str::to_owned);
        let category_language = category_language.map(|language| language.as_str());
        self.world
            .store
            .call(move |c| {
                want::set_part_state(c, &part, PartState::Available)?;
                let quality = r#"{"source":"web_dl","resolution":"1080p","modifier":null}"#;
                let id = common::hold(c, &part, "films", &path, 6 * GB, quality)?;
                c.execute(
                    "UPDATE media_file SET body = json_set(body, '$.release_name', ?2,
                         '$.category_language', ?3)
                     WHERE id = ?1",
                    (&id, release_name, category_language),
                )?;
                Ok(())
            })
            .await
            .unwrap();
        self.engine.follow(now()).await;
    }

    /// `offered` appears in the Feed; what the worker took.
    async fn feed(&self, offered: Release) -> Vec<String> {
        self.indexer.publish(vec![offered]);
        self.engine.follow(now()).await;
        self.engine.tick_at(now()).await.unwrap();
        self.engine.tick_at(now()).await.unwrap();
        let added = self.world.client.added().into_iter();
        added.map(|release| release.name).collect()
    }
}

/// `original` at 2000 points and `hungarian` at 100: inside the Level, the original replaces a Hungarian file even
/// off target, and a Hungarian copy on target never replaces an original file.
#[tokio::test(start_paused = true)]
async fn inside_a_level_the_original_replaces_a_dub_and_a_dub_never_the_original() {
    let original = "Copper.Street.S01E01.1080p.WEB-DL-GROUP";
    let dub = "Copper.Street.S01E01.1080p.WEB-DL.HUN-GROUP";

    let h = Harness::new(ORIGINAL_AND_HUNGARIAN);
    h.hold("Copper Street - S01E01.mkv", Some(dub)).await;
    assert_eq!(h.feed(release(original, 6)).await, [original]);

    let h = Harness::new(ORIGINAL_AND_HUNGARIAN);
    h.hold("Copper Street - S01E01.mkv", Some(original)).await;
    assert!(h.feed(release(dub, 8)).await.is_empty(), "on target, a dub");
}

/// BEHAVIORS.md 4.50 (#1781): a file placed from a bare-named Release in a Hungarian
/// Category stays Hungarian, so the original replaces it inside the Level.
#[tokio::test(start_paused = true)]
async fn a_placed_files_category_language_stays_with_it() {
    let original = "Copper.Street.S01E01.1080p.WEB-DL-GROUP";
    let dub = "Copper.Street.S01E01.1080p.WEB-DL-DUB";
    let h = Harness::new(ORIGINAL_AND_HUNGARIAN);
    h.hold_from(
        "Copper Street - S01E01.mkv",
        Some(dub),
        Some(Language::Hungarian),
    )
    .await;
    assert_eq!(h.feed(release(original, 6)).await, [original]);
}

/// A file adopted from disk has no Release: its own name says its language.
#[tokio::test(start_paused = true)]
async fn an_adopted_files_own_name_gives_its_language() {
    let original = "Copper.Street.S01E01.1080p.WEB-DL-GROUP";
    let h = Harness::new(ORIGINAL_AND_HUNGARIAN);
    h.hold("Copper.Street.S01E01.1080p.WEB-DL.HUN-OLD.mkv", None)
        .await;
    assert_eq!(h.feed(release(original, 6)).await, [original]);
}

/// A Level outweighs the language here: a Hungarian 2160p replaces an original 1080p file.
#[tokio::test(start_paused = true)]
async fn a_higher_level_in_a_language_with_fewer_points_still_replaces() {
    let original = "Copper.Street.S01E01.1080p.WEB-DL-GROUP";
    let dub = "Copper.Street.S01E01.2160p.WEB-DL.HUN-GROUP";
    let h = Harness::new(ORIGINAL_AND_HUNGARIAN);
    h.hold("Copper Street - S01E01.mkv", Some(original)).await;
    assert_eq!(h.feed(release(dub, 20)).await, [dub]);
}

/// The default `[original]`: a file in a language off the list gets no points,
/// so the original replaces a French file inside its Level.
#[tokio::test(start_paused = true)]
async fn by_default_the_original_replaces_a_file_in_another_language() {
    let original = "Copper.Street.S01E01.1080p.WEB-DL-GROUP";
    let h = Harness::new(&[Language::Original.into()]);
    h.hold(
        "Copper Street - S01E01.mkv",
        Some("Copper.Street.S01E01.FRENCH.1080p.WEB-DL-OLD"),
    )
    .await;
    assert_eq!(h.feed(release(original, 6)).await, [original]);

    let h = Harness::new(&[Language::Original.into()]);
    h.hold("Copper Street - S01E01.mkv", Some(original)).await;
    let same = "Copper.Street.S01E01.1080p.WEB-DL-OTHER";
    assert!(h.feed(release(same, 6)).await.is_empty(), "no better");
}
