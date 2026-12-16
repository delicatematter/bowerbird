//! BEHAVIORS.md 4.12 (#2049): a Release whose name states two audio languages holds both, so
//! one holding the film's own is taken under the default `engine.languages`. Ranking by
//! a language held alone is #2103.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

mod common;

use std::sync::Arc;

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::TitleId;
use bowerbird_core::{PartState, Release, Tag, TagOrigin};
use bowerbird_engine::{Engine, Plugins};
use bowerbird_wants::tag;
use common::World;
use serde_json::{Value, json};

/// Both tracks named, the other language first.
const DUAL: &str = "Glass.Orchard.2019.1080p.WEB-DL.ITA.ENG-GRP";
/// The other language alone.
const DUB: &str = "Glass.Orchard.2019.1080p.WEB-DL.ITA-GRP";

const BYTES: u64 = 4_000_000_000;

fn listed(name: &str, seeders: u32) -> Release {
    Release {
        bytes: Some(BYTES),
        seeders: Some(seeders),
        ..common::release_from("fake", name)
    }
}

fn profiles() -> bowerbird_rules::Profiles {
    common::profiles(json!({"hd": {
        "levels": [{ "resolution": "1080p" }],
        "choose_after": "0s",
    }}))
}

struct Film {
    world: World,
    engine: Engine,
    tracker: Arc<FakeFeed>,
    title_id: TitleId,
}

/// An English film, out, wanted under the default `engine.languages`, whose Tracker lists
/// `releases`.
async fn english_film(releases: Vec<Release>) -> Film {
    let world = World::new();
    let tracker = FakeFeed::finding(releases);
    let plugins = Plugins {
        indexers: common::indexers(vec![("fake", tracker.clone())]),
        profiles: profiles(),
        ..world.plugins()
    };
    let engine = world.engine(world.settings(), plugins);
    let (want, part_id) = world
        .matched_film("Glass Orchard", 2019, "hd", PartState::Missing, Some(120))
        .await;
    let title_id = want.title.id.clone();
    let id = title_id.clone();
    world
        .store
        .call(move |c| {
            tag::set(c, &id, &Tag::new("english").unwrap(), TagOrigin::Added)?;
            c.execute(
                "UPDATE part SET body = json_set(body, '$.release_dates.digital', '2019-06-01')
                 WHERE id = ?1",
                [&part_id],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    Film {
        world,
        engine,
        tracker,
        title_id,
    }
}

impl Film {
    /// What one search takes, and its Job's steps.
    async fn search(&self) -> (Vec<String>, Vec<Value>) {
        let jobs = self
            .engine
            .search_title(self.title_id.clone())
            .await
            .unwrap();
        self.engine.tick_at(common::now()).await.unwrap();
        let output = self.world.job_output(&self.engine, &jobs[0]).await;
        let taken = (self.world.client.added().into_iter())
            .map(|r| r.name)
            .collect();
        (taken, output["steps"].as_array().unwrap().clone())
    }
}

/// The `languages` Rule's verdict and reason on `name`.
fn languages_rule(steps: &[Value], name: &str) -> (String, String) {
    let judged = (steps.iter())
        .find(|step| step["release_name"] == name && step["detail"]["name"] == "judged")
        .unwrap_or_else(|| panic!("{name} not judged: {steps:#?}"));
    let rule = (judged["detail"]["rules"].as_array().unwrap().iter())
        .find(|rule| rule["rule"] == "languages")
        .unwrap();
    let text = |key: &str| rule[key].as_str().unwrap().to_owned();
    (text("verdict"), text("reason"))
}

/// Done when: under the default `[original]`, `ITA.ENG` for an English film is taken, and
/// `ITA` alone is still refused.
///
/// Mutation: `Languages::of` taking the first language held fails on `DUAL`.
#[tokio::test]
async fn a_release_holding_the_original_beside_another_language_is_taken() {
    let film = english_film(vec![listed(DUAL, 5)]).await;
    let (taken, steps) = film.search().await;
    assert_eq!(taken, [DUAL]);
    assert_eq!(
        languages_rule(&steps, DUAL),
        ("accept".into(), "Original audio".into())
    );
    assert_eq!(film.tracker.searches(), 1, "no Tracker call added");

    let film = english_film(vec![listed(DUB, 5)]).await;
    let (taken, steps) = film.search().await;
    assert!(taken.is_empty(), "{taken:?}");
    assert_eq!(
        languages_rule(&steps, DUB),
        ("reject".into(), "Italian audio, not in languages".into())
    );
}
