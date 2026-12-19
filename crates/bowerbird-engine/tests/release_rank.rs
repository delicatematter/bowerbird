//! #2658: `release_rank` ranks a Title's last stored search with Decide's own code, under
//! numbers and Profiles tried, and asks no Tracker. What it ranks under a tried number is what
//! it ranks once that number is saved.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

mod common;

use std::collections::BTreeMap;
use std::sync::Arc;

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::{IndexerId, ProfileId, ReleaseId, TitleId, UserId};
use bowerbird_core::{CallContext, Caller, PartState, Profile, Release, Tag, TagOrigin};
use bowerbird_engine::{Engine, Plugins, min_increase_of, points_of};
use bowerbird_rules::Profiles;
use bowerbird_wants::tag;
use common::{Saving, World, now};
use serde_json::{Value, json};
use tokio::sync::watch;

const GB: u64 = 1_000_000_000;

/// 5 GB/h over two hours, on target: 1000 for the target, less 300 as a capture.
const CAPTURE: &str = "Glass.Orchard.2019.1080p.HDTV.x264-A";
/// 8 GB/h: 400 for the target.
const WEB: &str = "Glass.Orchard.2019.1080p.WEB-DL.x264-B";

fn hd(target: &str) -> Value {
    json!({ "levels": [{ "resolution": "1080p", "min": "1GB/h", "max": "10GB/h",
                         "target": target }],
            "choose_after": "0s" })
}

fn saved(profile: Value) -> Arc<BTreeMap<ProfileId, Profile>> {
    Arc::new(serde_json::from_value(json!({ "hd": profile })).unwrap())
}

fn offer(name: &str, gb: u64) -> Release {
    let indexer_id = IndexerId::new("t");
    Release {
        id: ReleaseId::of(&indexer_id, name),
        indexer_id,
        bytes: Some(gb * GB),
        seeders: Some(50),
        published_at: Some(bowerbird_core::date::timestamp(now())),
        ..common::release_from("t", name)
    }
}

struct Harness {
    world: World,
    tracker: Arc<FakeFeed>,
    engine: Engine,
    saving: Saving,
    profiles: Profiles,
    save_profiles: watch::Sender<Arc<BTreeMap<ProfileId, Profile>>>,
}

impl Harness {
    fn new() -> Self {
        let world = World::new();
        let tracker = Arc::new(FakeFeed::default());
        tracker.find(vec![offer(CAPTURE, 10), offer(WEB, 16)]);
        let (save_profiles, config) = watch::channel(saved(hd("5GB/h")));
        let mut kept = None;
        let (engine, saving) = world.saving_engine_with(|settings| {
            let profiles = Profiles::new(config)
                .with_points(points_of(settings.clone()))
                .with_min_increase(min_increase_of(settings.clone()));
            kept = Some(profiles.clone());
            Plugins {
                indexers: common::indexers(vec![("t", Arc::clone(&tracker) as _)]),
                profiles,
                ..world.plugins()
            }
        });
        Self {
            profiles: kept.unwrap(),
            world,
            tracker,
            engine,
            saving,
            save_profiles,
        }
    }

    /// The English film Glass Orchard, two hours, missing and out.
    async fn film(&self) -> TitleId {
        let (want, part_id) = self
            .world
            .matched_film("Glass Orchard", 2019, "hd", PartState::Missing, Some(120))
            .await;
        let id = want.title.id.clone();
        self.world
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
        want.title.id
    }

    async fn search(&self, title_id: &TitleId) {
        self.engine.search_title(title_id.clone()).await.unwrap();
        self.engine.tick_at(now()).await.unwrap();
    }

    async fn rank(&self, input: Value) -> Value {
        let registry = self.world.registry_with(&self.profiles, &self.engine);
        let context = CallContext {
            caller: Caller::User(UserId::generate()),
        };
        (registry.call(context, "release_rank", input).await)
            .unwrap_or_else(|error| panic!("release_rank: {}", error.message))
    }
}

/// The order, the one taken, and each score, as a page shows them.
fn ranked(answer: &Value) -> Vec<(String, bool, Value)> {
    (answer["releases"].as_array().unwrap().iter())
        .map(|row| {
            let name = row["name"].as_str().unwrap().to_owned();
            (name, row["best"] == true, row["score"]["total"].clone())
        })
        .collect()
}

/// Mutation: the tried points ignored: the tried ranking keeps the capture first.
#[tokio::test]
async fn a_tried_number_ranks_as_it_does_once_saved() {
    let h = Harness::new();
    let title_id = h.film().await;
    h.search(&title_id).await;
    let searches = h.tracker.searches();

    let now = h.rank(json!({ "title_id": title_id })).await;
    assert_eq!(
        ranked(&now),
        [
            (CAPTURE.to_owned(), true, json!(700)),
            (WEB.to_owned(), false, json!(400))
        ]
    );
    assert_eq!(now["saved_best"], CAPTURE);

    let points = json!({ "recorded_from_tv": -800 });
    let tried = h
        .rank(json!({ "title_id": title_id, "engine": { "points": points } }))
        .await;
    assert_eq!(
        ranked(&tried),
        [
            (WEB.to_owned(), true, json!(400)),
            (CAPTURE.to_owned(), false, json!(200))
        ]
    );
    assert_eq!(tried["saved_best"], CAPTURE, "nothing is written");

    h.saving.save("engine.points", points);
    let saved = h.rank(json!({ "title_id": title_id })).await;
    assert_eq!(ranked(&saved), ranked(&tried));
    assert_eq!(saved["saved_best"], WEB);
    assert_eq!(h.tracker.searches(), searches, "no Tracker is asked");
}

/// Mutation: the tried Profile ignored: the tried ranking keeps the capture first.
#[tokio::test]
async fn a_tried_profile_ranks_as_it_does_once_saved() {
    let h = Harness::new();
    let title_id = h.film().await;
    h.search(&title_id).await;

    let tried = h
        .rank(json!({ "title_id": title_id, "profiles": { "hd": hd("8GB/h") } }))
        .await;
    assert_eq!(ranked(&tried)[0], (WEB.to_owned(), true, json!(1000)));
    assert_eq!(tried["saved_best"], CAPTURE);

    h.save_profiles.send(saved(hd("8GB/h"))).unwrap();
    let saved = h.rank(json!({ "title_id": title_id })).await;
    assert_eq!(ranked(&saved), ranked(&tried));
    assert_eq!(saved["saved_best"], WEB);
}

#[tokio::test]
async fn a_title_never_searched_ranks_nothing_and_asks_no_tracker() {
    let h = Harness::new();
    let title_id = h.film().await;
    let answer = h.rank(json!({ "title_id": title_id })).await;
    assert_eq!(answer["searched_at"], Value::Null);
    assert_eq!(answer["releases"], json!([]));
    assert_eq!(h.tracker.searches(), 0);
}

/// Each row's name, whether it is the one taken, and why it is ruled out.
fn verdicts(answer: &Value) -> Vec<(String, bool, Value)> {
    (answer["releases"].as_array().unwrap().iter())
        .map(|row| {
            let name = row["name"].as_str().unwrap().to_owned();
            (name, row["best"] == true, row["ruled_out"].clone())
        })
        .collect()
}

/// #2756: with a web file held at 3.4 GB/h, 600, the capture, 700, replaces it under a
/// tried minimum increase of 100 for films and not under 101, whatever the shows' number,
/// before anything is saved. Saved, the number ranks as tried.
///
/// Mutation: `tried` dropping `with_min_increase`: the tried 101 still takes the capture.
/// `Offered::kind` read as a show: the 101-for-films row takes it.
#[tokio::test]
async fn a_tried_minimum_increase_decides_which_rows_replace_the_held_file() {
    let h = Harness::new();
    let title_id = h.film().await;
    h.search(&title_id).await;
    let id = title_id.clone();
    h.world
        .store
        .call(move |c| {
            let part_id = bowerbird_wants::want::parts(c, &id)?.remove(0).id;
            bowerbird_wants::want::set_part_state(c, &part_id, PartState::Available)?;
            let quality = json!({"source": "web_dl", "resolution": "1080p"}).to_string();
            let path = "Glass Orchard (2019)/Glass Orchard (2019).mkv";
            common::hold(c, &part_id, "films", path, 6_800_000_000, &quality)?;
            Ok(())
        })
        .await
        .unwrap();
    let not_better = json!("Not better");
    let tried = |film: u32, show: u32| json!({ "title_id": title_id, "engine": { "min_increase": { "film": film, "show": show } } });
    assert_eq!(
        verdicts(&h.rank(tried(100, 500)).await),
        [
            (CAPTURE.to_owned(), true, Value::Null),
            (WEB.to_owned(), false, not_better.clone())
        ]
    );
    let kept = [
        (CAPTURE.to_owned(), false, not_better.clone()),
        (WEB.to_owned(), false, not_better),
    ];
    let answer = h.rank(tried(101, 100)).await;
    assert_eq!(verdicts(&answer), kept);
    assert_eq!(answer["saved_best"], CAPTURE, "nothing is written");

    h.saving
        .save("engine.min_increase", json!({ "film": 101, "show": 100 }));
    let saved = h.rank(json!({ "title_id": title_id })).await;
    assert_eq!(verdicts(&saved), kept);
    assert_eq!(saved["saved_best"], Value::Null);
}
