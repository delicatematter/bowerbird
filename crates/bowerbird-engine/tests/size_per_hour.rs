//! A Release's size per hour is over the episodes it holds, never over the Job's.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]
#![allow(
    clippy::disallowed_methods,
    reason = "tests lay out their own library files"
)]

use crate::common;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use bowerbird_core::PartState;
use bowerbird_core::fake::FakeFeed;
use bowerbird_core::plugin::{
    ClientDownloadId, Container, ContainerReader, DownloadFile, Picture, ReadFailure,
};
use bowerbird_titles::want;
use common::{GB, Rig, World, levels, now, release_gb};
use futures::FutureExt as _;
use futures::future::BoxFuture;
use serde_json::{Value, json};

const MB: u64 = 1_000_000;

/// A search for episodes 1 to 3. The Title also has episode 5, skipped, so outside the Job.
/// Every episode runs 25 minutes.
#[tokio::test(start_paused = true)]
async fn a_release_for_other_episodes_reads_its_own_size_per_hour() {
    let fifth = "Copper.Street.S01E05.720p.WEB-DL-GROUP";
    let sixth = "Copper.Street.S01E06.720p.WEB-DL-GROUP";
    let found = [fifth, sixth].map(|name| bowerbird_core::Release {
        bytes: Some(740 * MB),
        ..common::release_from("tracker", name)
    });
    let profiles = json!({ "hd": levels(&["720p"]) });
    let rig = Rig::new(profiles, &FakeFeed::finding(found.to_vec()));
    let episodes = [(1, 1), (1, 2), (1, 3), (1, 5)];
    let want = rig
        .matched_show("Copper Street", 2019, "hd", &episodes, Some(25))
        .await;
    let title_id = want.title.id.clone();
    rig.store
        .call(move |c| {
            let fifth = (want::parts(c, &title_id)?.into_iter())
                .find(|part| part.number == Some(5))
                .unwrap();
            want::set_part_state(c, &fifth.id, PartState::Skipped)
        })
        .await
        .unwrap();
    let jobs = rig.engine.search_title(want.title.id).await.unwrap();
    assert_eq!(jobs.len(), 1, "one job for episodes 1 to 3");
    rig.engine.tick_at(now()).await.unwrap();
    let output = rig.job_output(&rig.engine, &jobs[0]).await;
    let of = |name: &str| {
        let detail = (output["steps"].as_array().unwrap().iter())
            .find(|step| step["detail"]["name"] == "judged" && step["release_name"] == name)
            .map(|step| &step["detail"])
            .unwrap();
        let field = |key: &str| detail[key].clone();
        (field("ruled_out"), field("per_hour"), field("size"))
    };

    // Over episode 5's 25 minutes, not the Job's 75.
    assert_eq!(
        of(fifth),
        (json!("parts"), json!("1.78GB/h"), json!(740 * MB))
    );
    // Episode 6 is no Part of the Title: its running time is unknown.
    assert_eq!(of(sixth), (json!("parts"), Value::Null, json!(740 * MB)));
}

/// Every video runs an hour at 1080p.
struct Hour;

impl ContainerReader for Hour {
    fn read<'a>(&'a self, _: &'a Path) -> BoxFuture<'a, Result<Option<Container>, ReadFailure>> {
        let container = Container {
            duration: Some(Duration::from_secs(3600)),
            picture: Some(Picture {
                width: 1920,
                height: 1080,
            }),
            ..Container::default()
        };
        futures::future::ready(Ok(Some(container))).boxed()
    }
}

/// Ten hour-long episodes, the first eight held at 4 GB. A 40 GB pack, 4 GB an hour, is
/// taken for episodes 9 and 10. Each placed file's share is a tenth, as Decide measured it, so
/// it is on target and a later 4 GB single is no better. Over the Job's two it would be 20 GB
/// an hour, past the Level.
#[tokio::test(start_paused = true)]
async fn a_pack_taken_for_two_of_ten_episodes_gives_each_file_a_tenth() {
    let pack = "Copper.Street.S01.1080p.WEB-DL-GROUP";
    let tracker = FakeFeed::finding(vec![release_gb(pack, 40)]);
    let profiles = json!({ "hd": { "levels": [
        { "resolution": "1080p", "min": "1GB/h", "max": "10GB/h", "target": "4GB/h" },
    ] } });
    let rig = Rig::with(World::new(), profiles, |plugins| {
        plugins.indexers = common::indexers(vec![("tracker", tracker.clone())]);
        plugins.container_reader = Arc::new(Hour);
    });
    let episodes: Vec<(u32, u32)> = (1..=10).map(|number| (1, number)).collect();
    let want = rig
        .matched_show("Copper Street", 2019, "hd", &episodes, Some(60))
        .await;
    let title_id = want.title.id;
    let (id, films) = (title_id.clone(), rig.path("films"));
    rig.store
        .call(move |c| {
            for part in &want::parts(c, &id)?[..8] {
                want::set_part_state(c, &part.id, PartState::Available)?;
                let number = part.number.unwrap();
                let path = format!("Copper Street/Season 01/S01E{number:02}.mkv");
                let on_disk = films.join(&path);
                std::fs::create_dir_all(on_disk.parent().unwrap()).unwrap();
                std::fs::write(on_disk, b"video").unwrap();
                let quality = r#"{"source":"web_dl","resolution":"1080p","modifier":null,"three_d":false,"interlaced":false}"#;
                common::hold(c, &part.id, "films", &path, 4 * GB, quality)?;
            }
            Ok(())
        })
        .await
        .unwrap();
    let jobs = rig.engine.search_title(title_id.clone()).await.unwrap();
    assert_eq!(
        jobs.len(),
        2,
        "one job for episodes 9 and 10, one for the rest"
    );
    rig.engine.tick_at(now()).await.unwrap();
    assert_eq!(rig.taken(), [pack], "the pack is grabbed");
    let files = (1..=10)
        .map(|number| DownloadFile {
            path: PathBuf::from(format!(
                "/downloads/{pack}/Copper.Street.S01E{number:02}.1080p.WEB-DL-GROUP.mkv"
            )),
            bytes: 4 * GB,
        })
        .collect();
    (rig.client).complete(&ClientDownloadId::new("fake-1"), files);
    rig.engine.tick_at(now()).await.unwrap();

    let input = json!({ "title_id": title_id, "held_or_wanted": true });
    let got = rig.call("title_read", input).await;
    for number in [9, 10] {
        let episode = format!("S01E{number:02}");
        let file = (got["media_files"].as_array().unwrap().iter())
            .find(|file| file["path"].as_str().unwrap().contains(&episode))
            .unwrap_or_else(|| panic!("placed: no {episode}: {got:#}"));
        assert_eq!(file["judged_bytes"], 4 * GB, "placed: {episode}");
        assert_eq!(file["level"], 1, "placed: {episode}");
        assert_eq!(file["wants_better"], false, "placed: {episode}");
    }

    let single = "Copper.Street.S01E09.1080p.WEB-DL-OTHER";
    tracker.find(vec![release_gb(single, 4)]);
    rig.engine.search_title(title_id).await.unwrap();
    rig.engine.tick_at(now()).await.unwrap();
    assert_eq!(rig.taken(), [pack], "a single of the same size is left");
}
