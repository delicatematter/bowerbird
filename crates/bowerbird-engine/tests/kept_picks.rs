//! Keep this (`file.keep`, BEHAVIORS.md 8.48) is the person's pick of a file (4.9): no Release
//! replaces it until they ask for the best again. Real scans, headers and Placer on a temp folder.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]
#![allow(
    clippy::disallowed_methods,
    reason = "tests lay out their own library and download files"
)]

use crate::common;

use std::ops::Deref;
use std::sync::Arc;

use bowerbird_core::PartState;
use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::TitleId;
use bowerbird_core::plugin::{ClientDownloadId, DownloadFigures, DownloadFile, DownloadState};
use bowerbird_engine::MustFinish;
use bowerbird_library::placer::FilePlacer;
use bowerbird_titles::want;
use common::{DAY, GB, Rig, World, levels, now, release_gb};
use serde_json::{Value, json};

/// A 45-minute Matroska file, its picture `width` by `height`.
fn mkv(width: u16, height: u16) -> Vec<u8> {
    let mut bytes = include_bytes!("fixtures/recorded/sample-1m00s-1280x720.mkv").to_vec();
    for (id, value) in [([0xb0, 0x82], width), ([0xba, 0x82], height)] {
        let at = bytes.windows(2).position(|w| w == id).unwrap() + 2;
        bytes[at..at + 2].copy_from_slice(&value.to_be_bytes());
    }
    // Duration (0x4489, a 4-byte float) in milliseconds.
    let at = bytes.windows(3).position(|w| w == [0x44, 0x89, 0x84]);
    let at = at.unwrap() + 3;
    bytes[at..at + 4].copy_from_slice(&(45.0 * 60_000.0_f32).to_be_bytes());
    bytes
}

/// A film or an episode with a 720p and a 1080p file, under a Profile whose first Level is 2160p.
struct Twice {
    rig: Rig,
    tracker: Arc<FakeFeed>,
    title_id: TitleId,
    low: &'static str,
    high: &'static str,
}

impl Deref for Twice {
    type Target = Rig;

    fn deref(&self) -> &Rig {
        &self.rig
    }
}

impl Twice {
    /// A film, or `episodes` of a season, the first with both files and the others with a 720p one.
    async fn new(episodes: &[u32]) -> Self {
        let tracker = FakeFeed::new(true);
        let profiles = json!({ "uhd": levels(&["2160p", "1080p", "720p"]) });
        let rig = Rig::with(World::new(), profiles, |plugins| {
            plugins.trackers = common::trackers(vec![("tracker", tracker.clone())]);
            plugins.container_reader = Arc::new(bowerbird_media_reader::HeaderReader);
            plugins.placer = Arc::new(FilePlacer);
            plugins.hit_and_run_threshold = Arc::new(|_| {
                Some(MustFinish {
                    at: "10%".parse().unwrap(),
                    tracker: "Tracker One".to_owned(),
                })
            });
        });
        let (title_id, low, high) = if episodes.is_empty() {
            let film = rig.matched_film("Arrow Lake", 2019, "uhd", PartState::Missing, Some(45));
            (
                film.await.0.title.id,
                "Arrow Lake (2019)/Arrow Lake (2019) - 720p.mkv",
                "Arrow Lake (2019)/Arrow Lake (2019) - 1080p.mkv",
            )
        } else {
            let listed: Vec<(u32, u32)> = episodes.iter().map(|number| (1, *number)).collect();
            let show = rig.matched_show("Marrow", 2019, "uhd", &listed, Some(45));
            (
                show.await.title.id,
                "Marrow (2019)/Season 01/Marrow - S01E01 - 720p.mkv",
                "Marrow (2019)/Season 01/Marrow - S01E01 - 1080p.mkv",
            )
        };
        let this = Self {
            rig,
            tracker,
            title_id,
            low,
            high,
        };
        this.write(high, mkv(1920, 1080));
        for number in episodes.iter().skip(1) {
            let other = low.replace("E01", &format!("E{number:02}"));
            this.write(&other, mkv(1280, 720));
        }
        this.scan().await;
        this.write(low, mkv(1280, 720));
        this.scan().await;
        this
    }

    fn write(&self, relative: &str, video: Vec<u8>) {
        let path = self.path("films").join(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, video).unwrap();
    }

    async fn scan(&self) {
        self.engine.scan_library().await.unwrap().unwrap();
    }

    /// Keep this on `kept`, planned or done: its one answer.
    async fn keep(&self, kept: &str, plan: bool) -> Value {
        let at = |path: &str| json!({ "media_path_id": "films", "path": path });
        let dropped = if kept == self.low {
            self.high
        } else {
            self.low
        };
        let change = json!({
            "kind": "file.keep",
            "keep": at(kept),
            "drop": [at(dropped)],
            "deletes_files": true,
        });
        let input = json!({ "changes": [change], "plan": plan });
        let answer = self.call("task_add", input).await;
        if !plan {
            self.engine.run_tasks().await;
        }
        answer["items"][0].clone()
    }

    async fn title(&self) -> Value {
        let input = json!({ "title_id": self.title_id, "held_or_wanted": true });
        self.call("title_read", input).await
    }

    /// Each held file's path, and whether its Want looks for a better one.
    async fn held(&self) -> Vec<(String, bool)> {
        let got = self.title().await;
        (got["media_files"].as_array().unwrap().iter())
            .map(|file| {
                let path = file["path"].as_str().unwrap().to_owned();
                (path, file["wants_better"].as_bool().unwrap())
            })
            .collect()
    }

    /// `name` comes from the Feed and is downloading, 4 of its 8 GB down.
    async fn feed(&self, name: &str) {
        self.tracker.publish([release_gb(name, 8)]);
        self.engine.follow(now()).await;
        self.tick().await;
        assert_eq!(self.taken(), [name], "downloading");
        let figures = DownloadFigures {
            bytes: Some(8 * GB),
            total_bytes: Some(8 * GB),
            bytes_done: Some(4 * GB),
            ..DownloadFigures::default()
        };
        (self.client).set_status(&first(), DownloadState::Downloading, 0.5, figures);
        self.tick().await;
    }
}

fn first() -> ClientDownloadId {
    ClientDownloadId::new("fake-1")
}

/// Either file kept, of a film and of an episode: a feed brings back the 1080p release given up
/// and a still better one, and neither is taken until a search by hand.
#[tokio::test(start_paused = true)]
async fn a_kept_file_stays_until_the_person_searches() {
    for (episodes, name) in [(&[][..], "Arrow.Lake.2019"), (&[1][..], "Marrow.S01E01")] {
        for keeps_low in [true, false] {
            let twice = Twice::new(episodes).await;
            let kept = if keeps_low { twice.low } else { twice.high };
            let case = format!("{name}, kept {kept}");
            let before = [(twice.high.to_owned(), true)];
            assert_eq!(twice.held().await, before, "{case}: before");

            let answer = twice.keep(kept, false).await;
            assert_eq!(answer["refused"], Value::Null, "{case}");
            twice.scan().await;
            let as_kept = [(kept.to_owned(), false)];
            assert_eq!(twice.held().await, as_kept, "{case}: kept");

            let given_up = release_gb(&format!("{name}.1080p.WEB-DL-GROUP"), 4);
            let better = release_gb(&format!("{name}.2160p.WEB-DL-GROUP"), 8);
            twice.tracker.find(vec![given_up.clone(), better.clone()]);
            twice.tracker.publish([given_up, better.clone()]);
            let start = now();
            for at in (0..DAY).step_by(common::LOOK) {
                twice.run(start + at).await;
            }
            assert_eq!(twice.taken(), Vec::<String>::new(), "{case}: a feed");
            assert_eq!(twice.held().await, as_kept, "{case}: a day later");

            let input = json!({ "title_id": twice.title_id });
            twice.call("title_search", input).await;
            twice.run(start + DAY).await;
            assert_eq!(twice.taken(), [better.name], "{case}: a search by hand");
        }
    }
}

/// A download that would replace the kept file ends, Bowerbird's choice and a pick alike. The
/// plan says what stopping it costs.
#[tokio::test(start_paused = true)]
async fn keeping_a_file_ends_the_download_that_would_replace_it() {
    const BETTER: &str = "Arrow.Lake.2019.2160p.WEB-DL-GROUP";
    for picked in [false, true] {
        let twice = Twice::new(&[]).await;
        twice.feed(BETTER).await;
        (twice.store)
            .call(move |c| {
                let sql = "UPDATE job SET body = json_patch(body, ?1)";
                c.execute(sql, [json!({ "picked": picked }).to_string()])?;
                Ok(())
            })
            .await
            .unwrap();
        let plan = twice.keep(twice.low, true).await;
        let line = json!(["Counts as a Hit&Run on Tracker One"]);
        assert_eq!(plan["hit_and_run"], line, "picked: {picked}");
        assert_eq!(plan["stops_download"], true, "picked: {picked}");
        twice.tick().await;
        assert_eq!(twice.client.removed(), [], "a plan stops nothing");

        twice.keep(twice.low, false).await;
        twice.tick().await;
        assert_eq!(twice.client.removed(), [first()], "picked: {picked}");
        let jobs = twice.call("job_list", json!({ "state": "running" })).await;
        assert_eq!(jobs["items"], json!([]), "picked: {picked}");
        let kept = [(twice.low.to_owned(), false)];
        assert_eq!(twice.held().await, kept, "picked: {picked}");
    }
}

/// A season pack lets go of the kept episode alone and goes on for the other.
#[tokio::test(start_paused = true)]
async fn a_pack_goes_on_without_the_episode_whose_file_is_kept() {
    const PACK: &str = "Marrow.S01.2160p.WEB-DL-GROUP";
    let twice = Twice::new(&[1, 2]).await;
    twice.feed(PACK).await;
    let plan = twice.keep(twice.low, true).await;
    assert_eq!(plan["hit_and_run"], Value::Null, "the pack is not stopped");
    assert_eq!(
        plan["stops_download"],
        Value::Null,
        "the pack is not stopped"
    );
    twice.keep(twice.low, false).await;
    twice.tick().await;
    assert_eq!(twice.client.removed(), []);

    let videos = [1, 2].map(|number| {
        let name = format!("Marrow.S01E0{number}.2160p.WEB-DL-GROUP.mkv");
        let path = twice.path("downloads").join(PACK).join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, mkv(3840, 2160)).unwrap();
        DownloadFile {
            path,
            bytes: 4 * GB,
        }
    });
    twice.client.complete(&first(), videos.to_vec());
    twice.tick().await;
    let held = twice.held().await;
    assert_eq!(held.len(), 2, "{held:?}");
    assert_eq!(held[0], (twice.low.to_owned(), false), "{held:?}");
    assert!(held[1].0.contains("2160p"), "replaced: {held:?}");
}

/// Nothing stops a download on its way into the library (5.15), so Keep this waits for it.
#[tokio::test(start_paused = true)]
async fn no_file_is_kept_while_another_moves_in_for_it() {
    let twice = Twice::new(&[]).await;
    twice.feed("Arrow.Lake.2019.2160p.WEB-DL-GROUP").await;
    (twice.store)
        .call(|c| {
            let sql = "UPDATE job SET body = json_set(body, '$.stage', 'process')";
            assert_eq!(c.execute(sql, [])?, 1, "one job");
            Ok(())
        })
        .await
        .unwrap();
    let answer = twice.keep(twice.low, false).await;
    assert_eq!(answer["refused"], want::MOVING);
    assert!(twice.path("films").join(twice.high).exists());
}
