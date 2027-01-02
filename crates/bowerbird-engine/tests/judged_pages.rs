//! `job_get` pages the Releases a search judged, and says of each only what it failed.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

use crate::common;

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::{PartState, Release};
use common::{Rig, hd, release_gb};
use serde_json::{Value, json};

const FOUND: usize = 45;

/// Every third has no seeder, and every other one is in Italian.
fn found() -> Vec<Release> {
    (0..FOUND)
        .map(|n| {
            let language = if n % 2 == 0 { ".ITA" } else { "" };
            let name = format!("Glass.Orchard.2019.1080p.WEB-DL{language}-GRP{n}");
            Release {
                seeders: Some(if n % 3 == 0 { 0 } else { 40 }),
                ..release_gb(&name, 4)
            }
        })
        .collect()
}

fn is_judged(step: &Value) -> bool {
    step["detail"]["name"] == "judged"
}

#[tokio::test]
async fn a_job_pages_its_judged_releases_and_each_says_only_what_it_failed() {
    let rig = Rig::new(hd(), &FakeFeed::finding(found()));
    let (want, _) = rig
        .matched_film("Glass Orchard", 2019, "hd", PartState::Missing, Some(120))
        .await;
    let jobs = rig.engine.search_title(want.title.id).await.unwrap();
    rig.engine.tick_at(common::now()).await.unwrap();

    let (mut offset, mut names, mut sizes) = (json!(0), Vec::new(), Vec::new());
    let mut others: Option<Vec<Value>> = None;
    while !offset.is_null() {
        let input = json!({"job_id": jobs[0].id, "offset": offset});
        let got = rig.call("job_get", input).await;
        assert_eq!(got["total"], FOUND);
        let steps = got["steps"].as_array().unwrap();
        let (judged, rest): (Vec<Value>, _) = steps.iter().cloned().partition(is_judged);
        assert!(rest.iter().any(|step| step["detail"]["name"] == "chosen"));
        assert_eq!(*others.get_or_insert(rest.clone()), rest, "on each page");
        for step in &judged {
            let name = step["release_name"].as_str().unwrap();
            let n: usize = name.rsplit_once("GRP").unwrap().1.parse().unwrap();
            let failed: Vec<&str> = (step["detail"]["rules"].as_array().unwrap().iter())
                .map(|rule| rule["rule"].as_str().unwrap())
                .collect();
            let expected = [(n % 3 == 0, "min_seeders"), (n % 2 == 0, "languages")]
                .into_iter()
                .filter_map(|(fails, rule)| fails.then_some(rule));
            assert_eq!(failed, expected.collect::<Vec<_>>(), "{step:#}");
            names.push(n);
        }
        sizes.push(judged.len());
        offset = got["next_offset"].clone();
    }
    assert_eq!(sizes, [20, 20, 5]);
    names.sort_unstable();
    assert_eq!(names, (0..FOUND).collect::<Vec<_>>());
}
