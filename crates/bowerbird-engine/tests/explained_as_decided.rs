//! `release_explain` given a Title serves what Decide makes of a Release, as the Job's
//! step and the pick list do: Decide's refusals on top of the comparison, the Title's stored
//! running time and the held file's Tracker.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

use crate::common;

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::{MediaPathId, TitleId};
use bowerbird_core::{LibraryPath, PartState, Release};
use bowerbird_library::media_file::{self, NewMediaFile};
use bowerbird_titles::want;
use common::{GB, Rig, release_gb};
use serde_json::{Value, json};

const HD: &str = r#"{"source":"web_dl","resolution":"1080p","three_d":false,"interlaced":false}"#;

/// A Tracker that finds `offered`, under a Profile of 2160p over 1080p.
fn finding(offered: &Release) -> Rig {
    let profiles = json!({ "hd": common::levels(&["2160p", "1080p"]) });
    Rig::new(profiles, &FakeFeed::finding(vec![offered.clone()]))
}

/// Once the search already asked for decides, every reader serves `reason` and one comparison:
/// the Job's judged step, the pick list (of season 1 for a show) and `release_explain` given
/// the Title, which names no Tracker for the Release. The pick list leaves Lock out. The last
/// is returned.
async fn agree(
    rig: &Rig,
    case: &str,
    (title_id, season): (&TitleId, Option<u32>),
    offered: &Release,
    reason: &str,
) -> Value {
    let mut list = json!({ "title_id": title_id });
    if let Some(season) = season {
        list["season"] = json!(season);
    }
    let list = rig.call("title_list_releases", list).await;
    rig.engine.tick_at(common::now()).await.unwrap();
    let jobs = rig.call("job_list", json!({})).await;
    let name = offered.name.as_str();
    let mut step = None;
    for job in jobs["items"].as_array().unwrap() {
        let got = rig.call("job_get", json!({ "job_id": job["id"] })).await;
        step = step.or_else(|| {
            (got["steps"].as_array().unwrap().iter())
                .find(|step| step["release_name"] == name && step["detail"]["name"] == "judged")
                .cloned()
        });
    }
    let step = step.unwrap_or_else(|| panic!("{case}: not judged: {jobs:#}"));
    let listed = (list["releases"].as_array().unwrap().iter())
        .find(|row| row["name"] == name)
        .unwrap_or_else(|| panic!("{case}: not listed: {list:#}"));
    let input = json!({
        "profile_id": "hd", "title_id": title_id,
        "releases": [{ "name": name, "bytes": offered.bytes }],
    });
    let explained = rig.call("release_explain", input).await;
    let unlisted = |compared: &Value| {
        let mut compared = compared.clone();
        compared["release"]["tracker"] = Value::Null;
        compared
    };
    let step = unlisted(&step["detail"]["compared"][0]);
    let explained = unlisted(&explained["releases"][0]["upgrade"]);
    assert_eq!(step["reason"], reason, "{case}: {step:#}");
    let listed = unlisted(&listed["compared"][0]);
    if reason == "locked" {
        // Lock stops only Bowerbird's own upgrades: a person reads the list.
        assert_eq!(listed["reason"], "level_up", "{case}: the pick list");
    } else {
        assert_eq!(listed, step, "{case}: the pick list");
    }
    assert_eq!(explained, step, "{case}: release_explain");
    explained
}

/// A 1080p film of 8 GB, held as an adopted file or as one placed from a Tracker's Release.
#[tokio::test]
async fn a_held_films_facts_read_the_same_in_every_reader() {
    for (case, minutes, gb, placed, picked, reason) in [
        // Nothing betters a Release a person picked.
        ("picked", 120, 20, false, true, "picked"),
        // Not over an assumed 2 hours.
        ("90 minutes long", 90, 18, false, false, "level_up"),
        ("placed", 120, 20, true, false, "level_up"),
    ] {
        let offered = release_gb("Glass.Orchard.2019.2160p.WEB-DL-GRP", gb);
        let rig = finding(&offered);
        let (want, part_id) = rig
            .matched_film(
                "Glass Orchard",
                2019,
                "hd",
                PartState::Missing,
                Some(minutes),
            )
            .await;
        let title_id = want.title.id;
        let id = part_id.clone();
        rig.store
            .call(move |c| {
                want::set_part_state(c, &id, PartState::Available)?;
                let file = NewMediaFile {
                    quality: serde_json::from_str(HD)?,
                    ..NewMediaFile::new(
                        id,
                        MediaPathId::new("films"),
                        LibraryPath::new("Glass Orchard (2019)/Glass Orchard (2019).mkv"),
                        8 * GB,
                    )
                };
                common::on_disk(c, "films", file.path.as_str(), file.bytes);
                if placed {
                    let release =
                        common::release_from("tracker", "Glass.Orchard.2019.1080p.WEB-DL-OLD");
                    media_file::record_placed(c, &file, &release)?;
                } else {
                    media_file::record(c, &file)?;
                }
                Ok(())
            })
            .await
            .unwrap();
        rig.engine.search_title(title_id.clone()).await.unwrap();
        if picked {
            // After the ask, which forgets picks.
            (rig.store
                .call(move |c| want::set_picked(c, &[part_id], true)))
            .await
            .unwrap();
        }
        let served = agree(&rig, case, (&title_id, None), &offered, reason).await;
        match case {
            "90 minutes long" => {
                assert_eq!(served["release"]["bytes_per_hour"], 12 * GB, "{case}");
            }
            "placed" => {
                let held = &served["held"];
                assert_eq!(held["tracker"], "tracker", "{case}");
                let preferred = &held["preferred"];
                assert_eq!(preferred, &Value::Null, "no reader writes it");
            }
            _ => {}
        }
    }
}

/// A double episode of E01, missing, and E02, held, which it may not replace: the Title is
/// Locked, or E02's file also holds E03 and would leave it without one.
#[tokio::test]
async fn a_held_episode_a_double_may_not_replace_reads_why_in_every_reader() {
    for (reason, count, file) in [("locked", 2, "S01E02"), ("file_shared", 3, "S01E02-E03")] {
        let offered = release_gb("Copper.Kettle.S01E01E02.2160p.WEB-DL-GRP", 20);
        let rig = finding(&offered);
        let episodes: Vec<(u32, u32)> = (1..=count).map(|number| (1, number)).collect();
        let want = rig
            .matched_show("Copper Kettle", 2024, "hd", &episodes, Some(60))
            .await;
        let title_id = want.title.id;
        let id = title_id.clone();
        rig.store
            .call(move |c| {
                let parts = want::parts(c, &id)?;
                let path = format!("Copper Kettle/Season 01/Copper Kettle - {file}.mkv");
                let bytes = 3 * GB * (parts.len() as u64 - 1);
                for part in &parts[1..] {
                    want::set_part_state(c, &part.id, PartState::Available)?;
                    common::hold(c, &part.id, "shows", &path, bytes, HD)?;
                }
                if reason == "locked" {
                    want::set_locked_in(c, &id, true)?;
                }
                Ok(())
            })
            .await
            .unwrap();
        // Locked, E02's file wants nothing better: E01 alone is searched.
        rig.engine.search_title(title_id.clone()).await.unwrap();
        agree(&rig, reason, (&title_id, Some(1)), &offered, reason).await;
    }
}
