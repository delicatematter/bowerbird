//! Every reader compares a Release against the held file as Decide does: its stored
//! quality, its headers' HDR reading, its size per hour and its languages, never its name
//! alone.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

use crate::common;

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::MediaPathId;
use bowerbird_core::plugin::{Parser as _, Unchecked};
use bowerbird_core::{LibraryPath, PartState, Release};
use bowerbird_library::media_file::{self, NewMediaFile};
use bowerbird_profiles::parser::FilmParser;
use bowerbird_titles::want;
use common::{GB, Rig, release_gb};
use serde_json::{Value, json};

/// The Title's one file.
struct Held {
    path: &'static str,
    held_as: HeldAs,
}

enum HeldAs {
    /// Found by a scan and its headers read: its stored quality, its size in GB, and its audio
    /// tracks' language when they state one.
    Adopted(Value, u64, Option<&'static str>),
    /// Placed by a Job from this Release: the Release's quality as the parser reads it,
    /// `Unchecked` when Verify could not read its headers.
    Placed(Box<Release>, Option<Unchecked>),
}

/// The comparison each reader serves: the Job's judged step, the pick list and
/// `release_explain`.
struct Served {
    step: Value,
    listed: Value,
    explained: Value,
}

impl Served {
    fn each(&self) -> [(&'static str, &Value); 3] {
        [
            ("the job's step", &self.step),
            ("the pick list", &self.listed),
            ("release_explain", &self.explained),
        ]
    }
}

/// `offered` against `held` under one Profile of `levels`, and whether a search takes it. The
/// Title runs two hours: a film, or with `episode` a show's one episode.
async fn compared(
    case: &str,
    levels: Value,
    episode: bool,
    held: Held,
    offered: &Release,
) -> (Served, bool) {
    let tracker = FakeFeed::finding(vec![offered.clone()]);
    let rig = Rig::new(json!({ "p": { "levels": levels } }), &tracker);
    let want = if episode {
        rig.matched_show("Copper Kettle", 2024, "p", &[(1, 1)], Some(120))
            .await
    } else {
        rig.matched_film("Glass Orchard", 2019, "p", PartState::Missing, Some(120))
            .await
            .0
    };
    let title_id = want.title.id;
    let id = title_id.clone();
    rig.store
        .call(move |c| {
            let part_id = want::parts(c, &id)?.remove(0).id;
            want::set_part_state(c, &part_id, PartState::Available)?;
            match held.held_as {
                HeldAs::Adopted(quality, gb, language) => {
                    let quality = quality.to_string();
                    let file = common::hold(c, &part_id, "films", held.path, gb * GB, &quality)?;
                    c.execute(
                        "UPDATE media_file SET body = json_set(body, '$.headers_read',
                             json_object('version', '0.1.0', 'color_stated', json('true')))
                         WHERE id = ?1",
                        [&file],
                    )?;
                    if let Some(language) = language {
                        let audio = json!({ "audio": [{ "codec": "ac3", "language": language }] });
                        c.execute(
                            "UPDATE media_file SET body = json_set(body, '$.tracks', json(?2))
                             WHERE id = ?1",
                            (&file, audio.to_string()),
                        )?;
                    }
                }
                HeldAs::Placed(release, unchecked) => {
                    let file = NewMediaFile {
                        quality: FilmParser.parse_release(&release).quality,
                        unchecked,
                        ..NewMediaFile::new(
                            part_id,
                            MediaPathId::new("films"),
                            LibraryPath::new(held.path),
                            release.bytes.unwrap(),
                        )
                    };
                    common::on_disk(c, "films", held.path, file.bytes);
                    media_file::record_placed(c, &file, &*release)?;
                }
            }
            Ok(())
        })
        .await
        .unwrap();

    let mut list = json!({ "title_id": title_id });
    if episode {
        list["season"] = json!(1);
    }
    let list = rig.call("title_list_releases", list).await;
    let jobs = rig.engine.search_title(title_id.clone()).await.unwrap();
    rig.engine.tick_at(common::now()).await.unwrap();
    let steps = rig.job_output(&rig.engine, &jobs[0]).await["steps"].clone();
    let name = offered.name.as_str();
    let step = (steps.as_array().unwrap().iter())
        .find(|step| step["release_name"] == name && step["detail"]["name"] == "judged")
        .unwrap_or_else(|| panic!("{case}: not judged: {steps:#}"));
    let listed = (list["releases"].as_array().unwrap().iter())
        .find(|row| row["name"] == name)
        .unwrap_or_else(|| panic!("{case}: not listed: {list:#}"));
    let input = json!({
        "profile_id": "p", "title_id": title_id,
        "releases": [{ "name": name, "bytes": offered.bytes }],
    });
    let explained = rig.call("release_explain", input).await;
    let served = Served {
        step: step["detail"]["compared"][0].clone(),
        listed: listed["compared"][0].clone(),
        explained: explained["releases"][0]["upgrade"].clone(),
    };
    let taken = rig.taken();
    assert!(taken.iter().all(|taken| taken == name), "{case}: {taken:?}");
    (served, !taken.is_empty())
}

/// 2160p, then 1080p, in any size.
fn two_levels() -> Value {
    json!([{ "resolution": "2160p" }, { "resolution": "1080p" }])
}

/// One 2160p Level that prefers HDR, on target at 18 GB over two hours.
fn uhd() -> Value {
    json!([{ "resolution": "2160p", "min": "4GB/h", "max": "45GB/h", "target": "9GB/h",
             "prefer_hdr": true }])
}

const FILM: &str = "Glass Orchard (2019)/Glass Orchard (2019).mkv";
const EPISODE: &str = "Copper Kettle/Season 01/Copper Kettle S01E01 WEBDL-2160p.mkv";
const REMUX: &str = "Glass.Orchard.2019.2160p.UHD.BluRay.REMUX.HDR.HEVC.TrueHD.7.1-GRP";

/// What each reader serves: the reason, facts of either side, and whether the Release is taken.
#[tokio::test]
async fn every_reader_compares_with_the_held_file_as_it_is_stored() {
    let adopted = |path, quality, gb| Held {
        path,
        held_as: HeldAs::Adopted(quality, gb, None),
    };
    let disc = |path, name, gb| Held {
        path,
        held_as: HeldAs::Placed(Box::new(release_gb(name, gb)), Some(Unchecked::Disc)),
    };
    for (case, levels, held, offered, reason, facts, taken) in [
        (
            "a name stating no quality, stored as 1080p: not `held_no_level`",
            two_levels(),
            adopted(
                FILM,
                json!({"source": "web_dl", "resolution": "1080p", "three_d": false, "interlaced": false}),
                8,
            ),
            release_gb("Glass.Orchard.2019.2160p.WEB-DL-GRP", 20),
            "level_up",
            vec![],
            true,
        ),
        (
            // 1200 over 500.
            "an episode off target its headers proved SDR",
            uhd(),
            adopted(
                EPISODE,
                json!({"source": "web_dl", "resolution": "2160p", "three_d": false, "interlaced": false}),
                13,
            ),
            release_gb("Copper.Kettle.S01E01.2160p.WEB-DL.HDR10.x265-GRP", 18),
            "score_up",
            vec![("held", "hdr", json!("sdr"))],
            true,
        ),
        (
            // Two HDR copies, 1200 on target over 1083 at 15 GB/h.
            "a disc silent on HDR is HDR10 by its source, so no `hdr_loss` to Dolby Vision",
            uhd(),
            adopted(
                EPISODE,
                json!({"source": "web_dl", "resolution": "2160p", "three_d": false, "interlaced": false, "hdr": "dolby_vision_hdr10"}),
                30,
            ),
            release_gb("Copper.Kettle.S01E01.2160p.BluRay.x265-GRP", 18),
            "score_up",
            vec![
                ("release", "hdr", json!("hdr10")),
                ("release", "hdr_from", json!("source")),
            ],
            true,
        ),
        (
            // BEHAVIORS.md 2.1: the remux, 478, is short of the disc, 617.
            "a UHD disc image, its headers never read, is HDR10 by its source",
            uhd(),
            disc(
                "Glass Orchard (2019)/Glass Orchard (2019) [Bluray-2160p].iso",
                "Glass.Orchard.2019.COMPLETE.UHD.BLURAY-GRP",
                60,
            ),
            release_gb(REMUX, 70),
            "score_short",
            vec![
                ("held", "hdr", json!("hdr10")),
                ("held", "hdr_from", json!("source")),
            ],
            false,
        ),
        (
            "a 1080p disc image's HDR is not known",
            json!([{ "resolution": "2160p", "prefer_hdr": true },
                   { "resolution": "1080p", "prefer_hdr": true }]),
            disc(
                "Glass Orchard (2019)/Glass Orchard (2019) [Bluray-1080p].iso",
                "Glass.Orchard.2019.1080p.COMPLETE.BLURAY-GRP",
                40,
            ),
            release_gb(REMUX, 50),
            "level_up",
            vec![("held", "hdr", json!("unread"))],
            true,
        ),
        (
            "a placed file Verify read, its name silent on HDR, is SDR",
            uhd(),
            Held {
                path: "Glass Orchard (2019)/Glass Orchard (2019) [WEBDL-2160p].mkv",
                held_as: HeldAs::Placed(
                    Box::new(release_gb("Glass.Orchard.2019.2160p.WEB-DL.x265-GRP", 13)),
                    None,
                ),
            },
            release_gb("Glass.Orchard.2019.2160p.WEB-DL.HDR10.x265-GRP", 18),
            "score_up",
            vec![("held", "hdr", json!("sdr"))],
            true,
        ),
    ] {
        let episode = held.path == EPISODE;
        let (served, took) = compared(case, levels, episode, held, &offered).await;
        for (reader, compared) in served.each() {
            let at = format!("{case}: {reader}: {compared:#}");
            assert_eq!(compared["reason"], reason, "{at}");
            assert_eq!(compared["held"], served.step["held"], "{at}");
            for (side, fact, value) in &facts {
                assert_eq!(&compared[side][fact], value, "{side}'s {fact}: {at}");
            }
        }
        assert_eq!(took, taken, "{case}: taken");
    }
}

/// A film held under a name that states no language, whose audio tracks state
/// Hungarian: every reader holds it as Hungarian, and the original betters it.
#[tokio::test]
async fn a_held_film_whose_audio_tracks_state_a_dub_is_judged_by_them_in_every_reader() {
    let quality =
        json!({"source": "web_dl", "resolution": "1080p", "three_d": false, "interlaced": false});
    let held = Held {
        path: "Glass Orchard (2019)/Glass Orchard (2019) WEBDL-1080p.mkv",
        held_as: HeldAs::Adopted(quality, 8, Some("hu")),
    };
    let offered = release_gb("Glass.Orchard.2019.1080p.WEB-DL-GRP", 8);
    let (served, _) = compared("a dub", two_levels(), false, held, &offered).await;
    for (reader, compared) in served.each() {
        let held = &compared["held"];
        assert_eq!(held["language"], "hungarian", "{reader}: {compared:#}");
        // release_explain judges this Want as done, so by Level alone.
        if reader != "release_explain" {
            assert_eq!(compared["reason"], "score_up", "{reader}: {compared:#}");
        }
    }
}

/// Under `uhd-web`'s 1080p Level `on_target` falls from 1000 at 3 GB/h to 0 at
/// 1 below and at 10 above. The points of a size are `bowerbird-profiles`' tests; here every
/// reader weighs both sides by them, and the Release is taken exactly when it is better.
#[tokio::test]
async fn on_either_side_of_the_target_the_score_decides_an_upgrade() {
    // Hundredths of a GB/h: over two hours each is 20 MB.
    let sized = |name: &str, hundredths: u64| Release {
        bytes: Some(hundredths * 20_000_000),
        ..common::release_from("tracker", name)
    };
    for (held, offered, reason) in [
        // Just over the min against near the target: 100 against 786.
        (120, 450, "score_up"),
        // Each 1 GB/h from the target, but the Level's max is farther than its min: 500
        // against 857.
        (200, 400, "score_up"),
        // The file above, the Release below: 286 against 600, then 714 against 200.
        (800, 220, "score_up"),
        (500, 140, "score_short"),
    ] {
        let case = format!("{held} -> {offered}");
        let levels = json!([
            { "resolution": "2160p", "min": "4GB/h", "max": "45GB/h", "target": "10GB/h",
              "prefer_hdr": true },
            { "resolution": "1080p", "min": "1GB/h", "max": "10GB/h", "target": "3GB/h" },
        ]);
        let file = Held {
            path: "Glass Orchard (2019)/Glass Orchard (2019) [WEBDL-1080p].mkv",
            held_as: HeldAs::Placed(
                Box::new(sized("Glass.Orchard.2019.1080p.WEB-DL-GRP", held)),
                None,
            ),
        };
        let name = "Glass.Orchard.2019.1080p.AMZN.WEB-DL.DDP5.1.H.264-KyoGo";
        let (served, taken) = compared(&case, levels, false, file, &sized(name, offered)).await;
        for (reader, compared) in served.each() {
            let at = format!("{case}: {reader}: {compared:#}");
            assert_eq!(compared["reason"], reason, "{at}");
            assert_eq!(compared["held"], served.step["held"], "{at}");
            for side in ["held", "release"] {
                assert_eq!(compared[side]["target"]["rate"], "3GB/h", "{at}");
            }
        }
        assert_eq!(served.step["better"], taken, "{case}");
    }
}
