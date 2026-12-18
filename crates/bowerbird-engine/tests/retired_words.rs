//! #2682: a store an older build wrote holds reason and decided-by words this build no
//! longer produces. They read as retired words, and new decisions write beside them.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

mod common;

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::{CallContext, Caller, PartState, Release, id::UserId};
use bowerbird_engine::Plugins;
use bowerbird_wants::want;
use common::World;
use serde_json::{Value, json};

const GB: u64 = 1_000_000_000;

/// Salt Meridian's Job in the kept-state fixture, whose steps f35596956 wrote with
/// `hdr_loss`, `hdr_gain`, `nearer_target`, `not_nearer_target` and `distance`.
const RETIRED_WORDS_JOB: &str = "job_0VdiYHxQU2XywSZjz";

/// The kept-state fixture's rows, in this World's store.
async fn kept_rows(world: &World) {
    let dump = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../bowerbird/tests/fixtures/kept_state/store.sql"),
    )
    .unwrap();
    let inserts: Vec<&str> = (dump.lines())
        .filter(|line| line.starts_with("INSERT INTO "))
        .collect();
    let inserts = inserts.join("\n");
    world
        .store
        .call(move |c| Ok(c.execute_batch(&inserts)?))
        .await
        .unwrap();
}

async fn call(registry: &bowerbird_core::Registry, operation: &str, input: Value) -> Value {
    let context = CallContext {
        caller: Caller::User(UserId::generate()),
    };
    (registry.call(context, operation, input).await)
        .unwrap_or_else(|error| panic!("{operation}: {}", error.message))
}

/// Each comparison's `reason` across `steps`.
fn reasons(steps: &Value) -> Vec<&Value> {
    (steps.as_array().unwrap().iter())
        .filter_map(|step| step["detail"]["compared"].as_array())
        .flatten()
        .map(|comparison| &comparison["reason"])
        .collect()
}

/// Each chosen step's `decided_by` across `steps`.
fn decided_by(steps: &Value) -> Vec<&Value> {
    (steps.as_array().unwrap().iter())
        .filter_map(|step| step["detail"].get("decided_by"))
        .collect()
}

/// A new decision on the fixture's store is written and read, and the old Job's retired words
/// still read beside it.
///
/// Mutation: `Word`'s Deserialize refusing a word `T` does not know: the old Job's steps with
/// one are left out.
#[tokio::test]
async fn a_new_decision_is_written_and_read_on_a_store_with_retired_words() {
    let world = World::new();
    kept_rows(&world).await;
    let offered = Release {
        bytes: Some(20 * GB),
        ..common::release_from("fake", "Glass.Orchard.2019.2160p.WEB-DL-GRP")
    };
    let profiles = common::profiles(json!({"hd": {
        "levels": [{ "resolution": "2160p" }, { "resolution": "1080p" }],
        "choose_after": "0s",
    }}));
    let plugins = Plugins {
        indexers: common::indexers(vec![("fake", FakeFeed::finding(vec![offered.clone()]))]),
        profiles: profiles.clone(),
        ..world.plugins()
    };
    let engine = world.engine(world.settings(), plugins);
    let (want, part_id) = world
        .matched_film("Glass Orchard", 2019, "hd", PartState::Missing, Some(120))
        .await;
    world
        .store
        .call(move |c| {
            c.execute(
                "UPDATE part SET body = json_set(body, '$.release_dates.digital', '2019-06-01')
                 WHERE id = ?1",
                [&part_id],
            )?;
            want::set_part_state(c, &part_id, PartState::Available)?;
            let quality = r#"{"source": "web_dl", "resolution": "1080p"}"#;
            let path = "Glass Orchard (2019)/Glass Orchard (2019).mkv";
            common::hold(c, &part_id, "films", path, 8 * GB, quality)?;
            Ok(())
        })
        .await
        .unwrap();
    let jobs = engine.search_title(want.title.id.clone()).await.unwrap();
    engine.tick_at(common::now()).await.unwrap();

    let registry = world.registry_with(&profiles, &engine);
    let new = call(&registry, "job_get", json!({"job_id": jobs[0].id})).await;
    assert_eq!(reasons(&new["steps"]), ["level_up"], "{new:#}");
    assert_eq!(decided_by(&new["steps"]), ["only"], "{new:#}");

    let old = call(&registry, "job_get", json!({"job_id": RETIRED_WORDS_JOB})).await;
    assert_eq!(
        reasons(&old["steps"]),
        ["hdr_loss", "hdr_gain", "nearer_target", "not_nearer_target"],
        "{old:#}"
    );
    assert_eq!(decided_by(&old["steps"]), ["level", "distance"], "{old:#}");
    let title_id = &old["job"]["title_id"];
    let listed = call(&registry, "job_list", json!({"title_id": title_id})).await;
    assert_eq!(listed["items"][0]["id"], RETIRED_WORDS_JOB, "{listed:#}");
}

/// One step that cannot be read leaves the Job's other steps served.
///
/// Mutation: `decode_step` decoding with `record::decode` and `?`: `job_get` fails.
#[tokio::test]
async fn one_unreadable_step_leaves_the_others_served() {
    let world = World::new();
    kept_rows(&world).await;
    world
        .store
        .call(|c| {
            c.execute(
                "UPDATE step_result SET body = json_set(body, '$.detail.name', 'unheard_of')
                 WHERE id = 'step_result_0VdiYHxRNZ87wngKO'",
                [],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    let engine = world.engine(world.settings(), world.plugins());
    let registry = world.registry_with(&common::profiles(json!({})), &engine);
    let old = call(&registry, "job_get", json!({"job_id": RETIRED_WORDS_JOB})).await;
    let steps = &old["steps"];
    assert_eq!(steps.as_array().unwrap().len(), 11, "{old:#}");
    assert_eq!(decided_by(steps), ["level"], "{old:#}");
    let title_id = &old["job"]["title_id"];
    call(&registry, "job_list", json!({"title_id": title_id})).await;
}
