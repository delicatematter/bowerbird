//! A store an older build wrote holds reason and decided-by words this build no
//! longer produces. They read as retired words, and new decisions write beside them.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

use crate::common;

use bowerbird_core::PartState;
use bowerbird_core::fake::FakeFeed;
use bowerbird_wants::want;
use common::{GB, Rig, World, levels, release_gb};
use serde_json::{Value, json};

/// Salt Meridian's Job in the kept-state fixture, whose steps 3f9ee31e wrote with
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
        // The start drops these.
        .filter(|line| !line.starts_with("INSERT INTO automation "))
        .filter(|line| !line.starts_with("INSERT INTO tag_rule_set "))
        .filter(|line| !line.starts_with("INSERT INTO metrics_token "))
        .filter(|line| !line.starts_with("INSERT INTO lets_encrypt_failure "))
        .collect();
    let inserts = inserts.join("\n");
    world
        .store
        .call(move |c| Ok(c.execute_batch(&inserts)?))
        .await
        .unwrap();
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
/// still read beside it. One step that cannot be read leaves the Job's other steps served.
#[tokio::test]
async fn a_new_decision_is_written_and_read_on_a_store_with_retired_words() {
    let offered = release_gb("Glass.Orchard.2019.2160p.WEB-DL-GRP", 20);
    let profiles = json!({ "hd": levels(&["2160p", "1080p"]) });
    let rig = Rig::new(profiles, &FakeFeed::finding(vec![offered]));
    kept_rows(&rig).await;
    let (want, part_id) = rig
        .matched_film("Glass Orchard", 2019, "hd", PartState::Missing, Some(120))
        .await;
    rig.store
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
    let jobs = rig.engine.search_title(want.title.id.clone()).await;
    let jobs = jobs.unwrap();
    rig.engine.tick_at(common::now()).await.unwrap();

    let new = rig.call("job_get", json!({"job_id": jobs[0].id})).await;
    assert_eq!(reasons(&new["steps"]), ["level_up"], "{new:#}");
    assert_eq!(decided_by(&new["steps"]), ["only"], "{new:#}");

    let job = json!({"job_id": RETIRED_WORDS_JOB});
    let old = rig.call("job_get", job.clone()).await;
    assert_eq!(
        reasons(&old["steps"]),
        ["hdr_loss", "hdr_gain", "nearer_target", "not_nearer_target"],
        "{old:#}"
    );
    assert_eq!(decided_by(&old["steps"]), ["level", "distance"], "{old:#}");
    let title_id = &old["job"]["title_id"];
    let listed = rig.call("job_list", json!({"title_id": title_id})).await;
    assert_eq!(listed["items"][0]["id"], RETIRED_WORDS_JOB, "{listed:#}");

    (rig.store)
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
    let old = rig.call("job_get", job).await;
    let steps = &old["steps"];
    assert_eq!(steps.as_array().unwrap().len(), 11, "unreadable: {old:#}");
    assert_eq!(decided_by(steps), ["level"], "unreadable: {old:#}");
    rig.call("job_list", json!({"title_id": title_id})).await;
}
