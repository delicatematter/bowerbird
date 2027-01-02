//! Every place that chooses asks the one deciding function: a search, a Feed, the pick list,
//! `release_explain`, and a held file as its record is read. The rules of choice themselves
//! are tested on that function, in `src/decide/choice.rs`.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

use crate::common;

use std::sync::Arc;

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::{MediaPathId, PartId, TitleId};
use bowerbird_core::{
    Kind, Language, LanguagePoints, LibraryPath, PartState, Release, Tag, TagOrigin, TitleFlag,
    date,
};
use bowerbird_engine::EngineSettings;
use bowerbird_library::media_file::{self, NewMediaFile};
use bowerbird_titles::{tag, want};
use common::{GB, Rig, World, now};
use serde_json::{Value, json};

const HOUR: i64 = 3600;
const DAY: i64 = 24 * HOUR;

/// `name` of `bytes`, published now.
fn offer(name: &str, bytes: u64) -> Release {
    Release {
        bytes: Some(bytes),
        seeders: Some(50),
        published_at: Some(date::timestamp(now())),
        ..common::release_from("tracker", name)
    }
}

/// One matched Title of one Part, out and missing, and its Tracker.
struct Wanted {
    rig: Rig,
    tracker: Arc<FakeFeed>,
    title_id: TitleId,
    part_id: PartId,
}

impl std::ops::Deref for Wanted {
    type Target = Rig;

    fn deref(&self) -> &Rig {
        &self.rig
    }
}

impl Wanted {
    async fn film(
        (name, year, minutes): (&str, u16, u32),
        levels: Value,
        languages: &[LanguagePoints],
    ) -> Self {
        let tracker = FakeFeed::new(true);
        let world = World::new();
        let settings = EngineSettings {
            languages: languages.to_vec(),
            ..world.settings()
        };
        let profiles = json!({ "p": { "levels": levels } });
        let rig = Rig::with_settings(world, settings, profiles, |plugins| {
            plugins.indexers = common::indexers(vec![("tracker", tracker.clone())]);
        });
        let (want, part_id) = rig
            .matched_film(name, year, "p", PartState::Missing, Some(minutes))
            .await;
        let (title_id, id) = (want.title.id.clone(), part_id.clone());
        rig.store
            .call(move |c| {
                tag::set(
                    c,
                    &title_id,
                    &Tag::new("english").unwrap(),
                    TagOrigin::Added,
                )?;
                c.execute(
                    "UPDATE part SET body = json_set(body, '$.release_dates.digital', '2010-06-29')
                     WHERE id = ?1",
                    [&id],
                )?;
                Ok(())
            })
            .await
            .unwrap();
        Self {
            rig,
            tracker,
            title_id: want.title.id,
            part_id,
        }
    }

    /// A file placed from `grabbed`, or with `None` adopted under the name `file`; the Want
    /// done.
    async fn hold(&self, file: &str, grabbed: Option<&Release>, bytes: u64) {
        let path = format!("Glass Orchard (2019)/{file}");
        let on_disk = self.path("films").join(&path);
        std::fs::create_dir_all(on_disk.parent().unwrap()).unwrap();
        std::fs::write(&on_disk, b"").unwrap();
        let named = grabbed.cloned().unwrap_or_else(|| offer(file, bytes));
        let (part_id, placed) = (self.part_id.clone(), grabbed.is_some());
        let title_id = self.title_id.clone();
        self.store
            .call(move |c| {
                want::set_part_state(c, &part_id, PartState::Available)?;
                let parser = bowerbird_profiles::parser::for_kind(Kind::Film);
                let file = NewMediaFile {
                    quality: parser.parse_release(&named).quality,
                    ..NewMediaFile::new(
                        part_id,
                        MediaPathId::new("films"),
                        LibraryPath::new(&path),
                        bytes,
                    )
                };
                if placed {
                    media_file::record_placed(c, &file, &named)?;
                } else {
                    media_file::record(c, &file)?;
                }
                want::fulfill(c, &title_id)?;
                Ok(())
            })
            .await
            .unwrap();
    }

    /// `offered` appears in the Feed at `at`; every Release taken so far.
    async fn feed(&self, at: i64, offered: Vec<Release>) -> Vec<String> {
        self.tracker.publish(offered);
        self.engine.follow(at).await;
        self.engine.tick_at(at).await.unwrap();
        self.engine.tick_at(at).await.unwrap();
        self.taken()
    }

    /// One search: its Job's steps.
    async fn search(&self) -> Vec<Value> {
        let jobs = self
            .engine
            .search_title(self.title_id.clone())
            .await
            .unwrap();
        self.engine.tick_at(now()).await.unwrap();
        let output = self.job_output(&self.engine, &jobs[0]).await;
        output["steps"].as_array().unwrap().clone()
    }

    async fn listed(&self) -> Vec<Value> {
        let input = json!({ "title_id": self.title_id });
        let list = self.call("title_list_releases", input).await;
        list["releases"].as_array().unwrap().clone()
    }

    /// `release_explain` on the Title, best first.
    async fn explained(&self, releases: &[Release]) -> Vec<Value> {
        let releases: Vec<Value> = (releases.iter())
            .map(|r| json!({ "name": r.name, "bytes": r.bytes }))
            .collect();
        let input = json!({ "profile_id": "p", "title_id": self.title_id, "releases": releases });
        let explained = self.call("release_explain", input).await;
        explained["releases"].as_array().unwrap().clone()
    }

    /// `title_read`'s `wants_better` of the one file.
    async fn wants_better(&self) -> bool {
        let got = self
            .call("title_read", json!({ "title_id": self.title_id }))
            .await;
        got["media_files"][0]["wants_better"] == true
    }
}

const UPSCALED: &str =
    "Hot Tub Time Machine 2010 EXTENDED 2160p UPSCALED BluRay DV HDR10 x265 DTS-HD MA 5 1-RANSOM";
const HD: &str = "Hot.Tub.Time.Machine.2010.UNRATED.1080p.BluRay.x264-GRP";
const UHD: &str = "Hot.Tub.Time.Machine.2010.2160p.WEB-DL.DDP5.1.H.265-GRP";

async fn hot_tub() -> Wanted {
    let levels = json!([
        { "resolution": "2160p", "min": "4GB/h", "max": "45GB/h", "target": "10GB/h",
          "prefer_hdr": true },
        { "resolution": "1080p", "min": "1GB/h", "max": "10GB/h", "target": "3GB/h" },
    ]);
    let original = [Language::Original.into()];
    Wanted::film(("Hot Tub Time Machine", 2010, 100), levels, &original).await
}

/// The best row of the pick list, the first of `release_explain` with the scores compared,
/// and the Release a search takes are one Release.
#[tokio::test]
async fn hot_tub_time_machine_takes_the_4k_that_is_not_upscaled_over_the_upscaled_one() {
    let film = hot_tub().await;
    let found = [
        offer(UPSCALED, 33_943_573_028),
        offer(HD, 13_500_000_000),
        offer(UHD, 7_000_000_000),
    ];
    film.tracker.find(found.to_vec());

    let listed = film.listed().await;
    let best: Vec<&Value> = (listed.iter())
        .filter(|row| row["best"] == true)
        .map(|row| &row["name"])
        .collect();
    assert_eq!(best, [UHD], "the pick list");

    let first = &film.explained(&found).await[0];
    assert_eq!(first["name"], UHD, "release_explain");
    let why = first["why"].as_str().unwrap();
    assert!(why.ends_with(", score 5133 over 5054"), "{why}");

    let steps = film.search().await;
    let chosen = (steps.iter())
        .find(|step| step["detail"]["name"] == "chosen")
        .unwrap();
    assert_eq!(chosen["detail"]["decided_by"], "score");
    assert_eq!(film.taken(), [UHD], "the search");
}

/// One comparison with the held file in the Job's step, the pick list and
/// `release_explain`, and the Release side shows the mark.
#[tokio::test]
async fn an_upscaled_release_on_target_betters_a_held_4k_file_far_off_target() {
    let film = hot_tub().await;
    let upscaled = offer(UPSCALED, 17 * GB);
    film.tracker.find(vec![upscaled.clone()]);
    film.hold("Glass.mkv", Some(&offer(UHD, 7 * GB)), 7 * GB)
        .await;

    let listed = film.listed().await[0]["compared"][0].clone();
    let explained = film.explained(&[upscaled]).await[0]["upgrade"].clone();
    let steps = film.search().await;
    let judged = (steps.iter())
        .find(|step| step["detail"]["name"] == "judged")
        .unwrap();
    for (reader, compared) in [
        ("the job's step", &judged["detail"]["compared"][0]),
        ("the pick list", &listed),
        ("release_explain", &explained),
    ] {
        assert_eq!(compared["reason"], "score_up", "{reader}: {compared:#}");
        assert_eq!(compared["better"], true, "{reader}: {compared:#}");
        assert_eq!(compared["decided"], "score", "{reader}: {compared:#}");
        let marks = (
            &compared["held"]["upscaled"],
            &compared["release"]["upscaled"],
        );
        assert_eq!(
            marks,
            (&Value::Null, &json!(true)),
            "{reader}: {compared:#}"
        );
    }
    assert_eq!(film.taken(), [UPSCALED]);
}

#[tokio::test]
async fn a_feed_ranks_a_capture_as_a_search_does() {
    let capture = "Glass.Orchard.2019.1080p.HDTV.x264-A";
    let web = "Glass.Orchard.2019.1080p.WEB-DL.x264-B";
    let levels = json!([{ "resolution": "1080p", "min": "1GB/h", "max": "10GB/h",
                          "target": "5GB/h" }]);
    let original = [Language::Original.into()];
    let film = Wanted::film(("Glass Orchard", 2019, 120), levels, &original).await;
    let start = now();
    film.engine.follow(start).await;
    let offered = vec![offer(capture, 10 * GB), offer(web, 16 * GB)];
    assert_eq!(film.feed(start + 60, offered).await, [capture]);
}

const PLAIN: &str = "Glass.Orchard.2019.1080p.WEB-DL-GRP";
const HUN: &str = "Glass.Orchard.2019.1080p.WEB-DL.HUN-GRP";
const OTHER_HUN: &str = "Glass.Orchard.2019.1080p.BluRay.HUN-OTHER";

/// Glass Orchard where the original has more points than Hungarian, at one Level of any size.
async fn two_languages() -> Wanted {
    let listed = [
        LanguagePoints::new(Language::Original, 2000),
        LanguagePoints::new(Language::Hungarian, 100),
    ];
    let levels = json!([{ "resolution": "1080p" }]);
    let film = Wanted::film(("Glass Orchard", 2019, 120), levels, &listed).await;
    film.engine.follow(now()).await;
    film
}

/// A held file's language is its Release's, by name or by its Tracker's Category, and
/// an adopted file's is its own name's: the original replaces each Hungarian one. An original
/// one stays.
#[tokio::test(start_paused = true)]
async fn a_held_files_language_is_read_from_its_release_or_its_own_name() {
    let dub = offer(HUN, 6 * GB);
    let by_category = Release {
        category_language: Some(Language::Hungarian),
        ..offer("Glass.Orchard.2019.1080p.WEB-DL-DUB", 6 * GB)
    };
    let original = offer("Glass.Orchard.2019.1080p.WEB-DL-OLD", 6 * GB);
    let bare = "Glass Orchard (2019).mkv";
    for (file, grabbed, replaced) in [
        (bare, Some(&dub), true),
        (bare, Some(&by_category), true),
        ("Glass.Orchard.2019.1080p.WEB-DL.HUN-OLD.mkv", None, true),
        (bare, Some(&original), false),
    ] {
        let film = two_languages().await;
        film.hold(file, grabbed, 6 * GB).await;
        let taken = film.feed(now(), vec![offer(PLAIN, 7 * GB)]).await;
        let expected: &[&str] = if replaced { &[PLAIN] } else { &[] };
        assert_eq!(taken, expected, "{file} from {grabbed:?}");
    }
}

/// How a Release reaches a held file.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Arrives {
    Feed,
    Search,
    SearchAgain,
    Unlocked,
}

/// BEHAVIORS.md 3.3: a file that wants nothing better is replaced by a Release that scores the
/// threshold more, however it arrives, and never by one that scores less or while Locked. A new
/// Profile and a queued `title.search` are in `choosing.rs`.
#[tokio::test(start_paused = true)]
async fn the_points_decide_a_replacement_however_the_release_arrives() {
    use Arrives::*;
    let (dub, original) = (offer(HUN, 6 * GB), offer(PLAIN, 6 * GB));
    let better = offer(PLAIN, 7 * GB);
    for way in [Feed, Search, SearchAgain, Unlocked] {
        for (case, held, locked, taken) in [
            ("scores more", &dub, false, true),
            ("scores no more", &original, false, false),
            ("Locked", &dub, true, false),
        ] {
            if way == Unlocked && locked {
                continue;
            }
            let film = two_languages().await;
            film.hold("Glass Orchard (2019).mkv", Some(held), 6 * GB)
                .await;
            let lock = |on: bool| json!({ "title_id": film.title_id, "locked": on });
            if locked || way == Unlocked {
                film.call("title_update", lock(true)).await;
            }
            assert!(!film.wants_better().await, "{way:?}, {case}");
            film.tracker.find(vec![better.clone()]);
            match way {
                Feed => drop(film.feed(now(), vec![better.clone()]).await),
                Search => drop(film.engine.search_title(film.title_id.clone()).await),
                SearchAgain => {
                    let (title_id, part_id) = (film.title_id.clone(), film.part_id.clone());
                    let flag = TitleFlag::SearchAgain;
                    (film.store)
                        .call(move |c| want::set_flag(c, &title_id, flag, &[part_id]))
                        .await
                        .unwrap();
                    film.search_again().await;
                }
                Unlocked => drop(film.call("title_update", lock(false)).await),
            }
            film.engine.tick_at(now()).await.unwrap();
            let expected: &[&str] = if taken { &[PLAIN] } else { &[] };
            assert_eq!(film.taken(), expected, "{way:?}, {case}");
        }
    }
}

/// BEHAVIORS.md 2.9: a done film in a language with fewer points wants nothing better and is
/// never searched for it. A Feed's Release in the same language is left; the original is
/// taken. Locked, it is kept.
#[tokio::test(start_paused = true)]
async fn a_done_wants_file_in_a_language_with_fewer_points_takes_the_most_from_a_feed() {
    for locked in [false, true] {
        let film = two_languages().await;
        film.hold(
            "Glass Orchard (2019).mkv",
            Some(&offer(HUN, 6 * GB)),
            6 * GB,
        )
        .await;
        if locked {
            let input = json!({ "title_id": film.title_id, "locked": true });
            film.call("title_update", input).await;
        }
        assert!(!film.wants_better().await, "locked {locked}");

        let start = now();
        for at in (0..DAY).step_by(common::LOOK) {
            film.pace(start + at).await;
        }
        assert_eq!(film.tracker.searches(), 0, "a done want is not searched");

        let same = film.feed(start + DAY, vec![offer(OTHER_HUN, 7 * GB)]).await;
        assert!(same.is_empty(), "the same language: {same:?}");
        let later = start + DAY + HOUR;
        let taken = film.feed(later, vec![offer(PLAIN, 7 * GB)]).await;
        let expected: &[&str] = if locked { &[] } else { &[PLAIN] };
        assert_eq!(taken, expected, "locked {locked}");
    }
}

/// An open Want's episode at the top Level wants nothing better in any language, listed or
/// not, nor when its title names one, and is never searched for (2.9). The original
/// from a Feed replaces one in another language.
#[tokio::test(start_paused = true)]
async fn an_open_wants_file_in_a_language_with_fewer_points_takes_the_most_from_a_feed() {
    let original = LanguagePoints::new(Language::Original, 200);
    let hungarian = LanguagePoints::new(Language::Hungarian, 100);
    let french = LanguagePoints::new(Language::French, 50);
    let found = "Copper.Street.S01E01.2160p.WEB-DL-GROUP";
    for (languages, held, replaced) in [
        (vec![original, hungarian], "2160p.WEB-DL.HUN", true),
        (vec![original], "2160p.WEB-DL", false),
        (vec![original], "2160p.WEB-DL.FRENCH", true),
        (
            vec![original, french],
            "The.French.Lesson.2160p.WEB-DL",
            false,
        ),
    ] {
        let tracker = FakeFeed::new(true);
        let world = World::new();
        let settings = EngineSettings {
            languages,
            ..world.settings()
        };
        let profiles = json!({ "p": common::levels(&["2160p"]) });
        let rig = Rig::with_settings(world, settings, profiles, |plugins| {
            plugins.indexers = common::indexers(vec![("tracker", tracker.clone())]);
        });
        let start = now();
        rig.engine.follow(start).await;
        let want = rig
            .matched_show("Copper Street", 2019, "p", &[(1, 1)], Some(120))
            .await;
        let title_id = want.title.id.clone();
        let path = "Copper Street (2019)/Season 01/Copper Street - S01E01.mkv";
        let on_disk = rig.path("films").join(path);
        std::fs::create_dir_all(on_disk.parent().unwrap()).unwrap();
        std::fs::write(&on_disk, b"").unwrap();
        let release_name = format!("Copper.Street.S01E01.{held}-GROUP");
        let id = title_id.clone();
        rig.store
            .call(move |c| {
                let part = want::parts(c, &id)?.remove(0).id;
                want::set_part_state(c, &part, PartState::Available)?;
                let quality = r#"{"source":"web_dl","resolution":"2160p","three_d":false,"interlaced":false}"#;
                let file = common::hold(c, &part, "films", path, 20 * GB, quality)?;
                c.execute(
                    "UPDATE media_file SET body = json_set(body, '$.release_name', ?2)
                     WHERE id = ?1",
                    (&file, &release_name),
                )?;
                Ok(())
            })
            .await
            .unwrap();
        let input = json!({ "title_id": title_id, "seasons": [1] });
        let got = rig.call("title_read", input).await;
        assert_eq!(got["media_files"][0]["wants_better"], false, "{held}");

        for at in (0..DAY).step_by(common::LOOK) {
            rig.pace(start + at).await;
        }
        assert_eq!(tracker.searches(), 0, "{held}: a language starts no search");

        tracker.publish(vec![Release {
            bytes: Some(21 * GB),
            ..common::release_from("tracker", found)
        }]);
        for at in [DAY, DAY + HOUR, DAY + 2 * HOUR] {
            rig.run(start + at).await;
        }
        let expected: &[&str] = if replaced { &[found] } else { &[] };
        assert_eq!(rig.taken(), expected, "{held}");
        assert_eq!(tracker.searches(), 0, "{held}");
    }
}
