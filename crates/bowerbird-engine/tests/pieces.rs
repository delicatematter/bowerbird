//! A film in numbered pieces (BEHAVIORS.md 5.17, 8.9), from a chosen Release to placed
//! files, with the real Unpack, HeaderReader and Placer on a temp folder.
#![allow(clippy::unwrap_used, reason = "test helpers")]
#![allow(clippy::disallowed_methods, reason = "tests set up their own files")]

use crate::common;

use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::{JobId, PartId, WantId};
use bowerbird_core::plugin::{
    ClientDownloadId, DestinationPath, DownloadFile, Placed, PlacementMethod, Placer, Retire,
    SourcePath, StorageProbe,
};
use bowerbird_core::{OperationError, PartState, WantState};
use bowerbird_engine::{JobState, StepResult};
use bowerbird_files::placer::{FilePlacer, PlacementError};
use bowerbird_wants::want;
use common::{Rig, World, levels, release_from};
use futures::future::BoxFuture;
use serde_json::json;

const FILM: &[u8] = include_bytes!("fixtures/ffmpeg/film-1h52m-1920x800.avi");
const SAMPLE: &[u8] = include_bytes!("fixtures/recorded/sample-1m04s-576x432.avi");

const NAME: &str = "Dust.Sea.2021.1080p.BluRay.x264-GRAINS";
const HELD: &str = "Dust Sea (2021)/Dust Sea (2021) [WEBDL-720p].avi";
const WHOLE: &str = "Dust Sea (2021)/Dust Sea (2021) [Bluray-1080p].avi";
const CD1: &str = "Dust Sea (2021)/Dust Sea (2021) [Bluray-1080p] - cd1.avi";
const CD2: &str = "Dust Sea (2021)/Dust Sea (2021) [Bluray-1080p] - cd2.avi";

struct Hunt {
    rig: Rig,
    /// The one Release the Tracker finds, and its Download's folder.
    release: &'static str,
}

impl Deref for Hunt {
    type Target = Rig;

    fn deref(&self) -> &Rig {
        &self.rig
    }
}

fn hunt() -> Hunt {
    hunt_for(NAME)
}

fn hunt_for(release: &'static str) -> Hunt {
    hunt_placing(release, |_| Arc::new(FilePlacer))
}

fn hunt_placing(release: &'static str, placer: impl FnOnce(&World) -> Arc<dyn Placer>) -> Hunt {
    let mut world = World::with_media_paths(|dir| vec![("media", dir.join("media"))]);
    world.storage.allow_unchecked_files = false;
    let placer = placer(&world);
    let profile = json!({ "hd": levels(&["1080p", "720p"]) });
    let rig = Rig::with(world, profile, |plugins| {
        let found = FakeFeed::finding(vec![release_from("fake", release)]);
        plugins.indexers = common::indexers(vec![("fake", found)]);
        plugins.processor = Some(Arc::new(bowerbird_files::process::Unpack));
        plugins.container_reader = Arc::new(bowerbird_files::process::HeaderReader);
        plugins.placer = placer;
    });
    Hunt { rig, release }
}

impl Hunt {
    fn files(&self) -> Vec<String> {
        fn walk(root: &Path, dir: &Path, found: &mut Vec<String>) {
            let Ok(entries) = std::fs::read_dir(dir) else {
                return;
            };
            for entry in entries {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    walk(root, &path, found);
                } else {
                    found.push(
                        path.strip_prefix(root)
                            .unwrap()
                            .to_string_lossy()
                            .into_owned(),
                    );
                }
            }
        }
        let root = self.path("media");
        let mut found = Vec::new();
        walk(&root, &root, &mut found);
        found.sort();
        found
    }

    /// The 112-minute film, held or not.
    async fn film(&self, state: PartState) -> PartId {
        let film = self.matched_film("Dust Sea", 2021, "hd", state, Some(112));
        film.await.1
    }

    /// The wanted Release's Download finished with `files` (relative to its folder): the Job's
    /// state and steps after Place.
    async fn complete(&self, files: &[(&str, Vec<u8>)]) -> (JobState, Vec<String>) {
        let id = self.want_id().await;
        let jobs = self.engine.search(id).await.unwrap();
        self.engine.tick().await.unwrap();
        let files = files
            .iter()
            .map(|(relative, bytes)| {
                let path = self.path("downloads").join(self.release).join(relative);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(&path, bytes).unwrap();
                DownloadFile {
                    path,
                    bytes: bytes.len() as u64,
                }
            })
            .collect();
        self.client
            .complete(&ClientDownloadId::new("fake-1"), files);
        self.engine.tick().await.unwrap();
        let (job, steps) = self.rig.job(&self.engine, &jobs[0]).await;
        (job.state, said(&steps))
    }

    /// Placing files still recorded.
    async fn placing(&self) -> i64 {
        self.count("SELECT count(*) FROM placing").await
    }

    async fn want_id(&self) -> WantId {
        self.store
            .call(|c| Ok(c.query_row("SELECT id FROM want", [], |row| row.get(0))?))
            .await
            .unwrap()
    }

    async fn want_state(&self) -> WantState {
        let id = self.want_id().await;
        self.store
            .call(move |c| Ok(want::get(c, &id)?.state))
            .await
            .unwrap()
    }

    /// Live media files: path and piece.
    async fn live_pieces(&self) -> Vec<(String, Option<u32>)> {
        self.store
            .call(|c| {
                let mut statement = c.prepare(
                    "SELECT path, json_extract(body, '$.piece') FROM media_file
                     WHERE json_extract(body, '$.replaced_by') IS NULL
                         AND json_extract(body, '$.gone_at') IS NULL
                     ORDER BY 1",
                )?;
                let rows = statement.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
                Ok(rows.collect::<Result<Vec<_>, _>>()?)
            })
            .await
            .unwrap()
    }
}

fn said(steps: &[StepResult]) -> Vec<String> {
    steps
        .iter()
        .map(|s| format!("{} {:?}: {}", s.step, s.outcome, s.reason))
        .collect()
}

/// `FILM` (1h52m) cut to `minutes` by its frame counts, padded by `pad` bytes so two
/// pieces differ in size.
fn avi_running(minutes: u32, pad: usize) -> Vec<u8> {
    let mut avi = FILM.to_vec();
    let find = |avi: &[u8], tag: &[u8]| avi.windows(4).position(|w| w == tag);
    let scale = |avi: &mut Vec<u8>, at: usize| {
        let old = u32::from_le_bytes(avi[at..at + 4].try_into().unwrap());
        let new = (u64::from(old) * u64::from(minutes) / 112) as u32;
        avi[at..at + 4].copy_from_slice(&new.to_le_bytes());
    };
    let avih = find(&avi, b"avih").unwrap() + 8;
    scale(&mut avi, avih + 16);
    let strh = find(&avi, b"strh").unwrap() + 8;
    scale(&mut avi, strh + 32);
    if let Some(dmlh) = find(&avi, b"dmlh") {
        scale(&mut avi, dmlh + 8);
    }
    avi.extend(std::iter::repeat_n(0, pad));
    avi
}

/// CD1 and CD2, live as pieces 1 and 2.
fn both_live() -> [(String, Option<u32>); 2] {
    [(CD1.to_owned(), Some(1)), (CD2.to_owned(), Some(2))]
}

/// CD1 of 58 minutes and CD2 of 54, by name.
fn two_discs() -> Vec<(&'static str, Vec<u8>)> {
    vec![
        ("grains-dustsea-cd1.avi", avi_running(58, 100)),
        ("grains-dustsea-cd2.avi", avi_running(54, 0)),
    ]
}

/// #1462, #1492: numbered by name, or by folder alone. CD1 runs 58 of the film's 112 minutes,
/// over half, and was placed as the film. A sample beside them is left out.
#[tokio::test]
async fn a_film_on_two_discs_is_placed_as_both_pieces() {
    for (cd1, cd2, sample, named) in [
        (
            "CD1/grains-dustsea-cd1.avi",
            "CD2/grains-dustsea-cd2.avi",
            None,
            "grains-dustsea-cd1.avi + grains-dustsea-cd2.avi",
        ),
        (
            "CD1/grains-dustsea.avi",
            "CD2/grains-dustsea.avi",
            None,
            "CD1/grains-dustsea.avi + CD2/grains-dustsea.avi",
        ),
        (
            "grains-dustsea-cd1.avi",
            "grains-dustsea-cd2.avi",
            Some("Sample/grains-dustsea-sample.avi"),
            "grains-dustsea-cd1.avi + grains-dustsea-cd2.avi",
        ),
    ] {
        let h = hunt();
        h.film(PartState::Missing).await;
        let mut files = vec![(cd1, avi_running(58, 100)), (cd2, avi_running(54, 0))];
        files.extend(sample.map(|sample| (sample, SAMPLE.to_vec())));
        let (state, steps) = h.complete(&files).await;
        assert_eq!(h.files(), [CD1, CD2], "{cd1}: placed: {steps:#?}");
        assert_eq!(state, JobState::Succeeded, "{cd1}: placed: {steps:#?}");
        let want = h.want_state().await;
        assert_eq!(want, WantState::Available, "{cd1}: placed");
        let verified = format!("verify Ok: {named}: 1 hr 52 mins, 1920x800");
        assert!(steps.contains(&verified), "{cd1}: placed: {steps:#?}");
        assert_eq!(h.live_pieces().await, both_live(), "{cd1}: placed");
        // A scan reads them back as the one film they were placed as.
        let scanned = h.engine.scan_library().await.unwrap().unwrap();
        let media = scanned.media_paths.values().next().unwrap();
        assert_eq!(
            (media.refused.as_ref(), media.unmatched, media.known),
            (None, 0, 1),
            "{cd1}: scanned"
        );
        assert_eq!(h.live_pieces().await, both_live(), "{cd1}: scanned");
    }
}

/// #1676: a film whose title carries `Part 2`, on two discs: both pieces are placed.
#[tokio::test]
async fn a_part_2_film_on_two_discs_is_placed_as_both_pieces() {
    let h = hunt_for("Dust.Sea.Part.2.2021.1080p.BluRay.x264-GRAINS");
    h.matched_film("Dust Sea Part 2", 2021, "hd", PartState::Missing, Some(112))
        .await;
    let (state, steps) = h
        .complete(&[
            ("Dust.Sea.Part.2.2021.cd1.avi", avi_running(58, 100)),
            ("Dust.Sea.Part.2.2021.cd2.avi", avi_running(54, 0)),
        ])
        .await;
    assert_eq!(state, JobState::Succeeded, "{steps:#?}");
    assert_eq!(h.files().len(), 2, "{steps:#?}");
}

#[tokio::test]
async fn a_whole_film_alone_or_beside_another_video_is_placed_alone() {
    for (film, pad, other) in [
        // The same file name in folders without a number: the film and a copy, not pieces.
        (
            "Main/grains-dustsea.avi",
            100,
            Some(("Extras/grains-dustsea.avi", 54)),
        ),
        (
            "grains-dustsea.avi",
            0,
            Some(("grains-dustsea.making.of.avi", 58)),
        ),
        // A two-disc edition, its bonus on Disc 2: the film runs its full length.
        (
            "Disc 1/grains-dustsea.avi",
            100,
            Some(("Disc 2/grains-dustsea-bonus.avi", 20)),
        ),
        // `Part 1` alone is as often a whole film of a two-film story.
        ("grains-dustsea-part1.avi", 0, None),
    ] {
        let h = hunt();
        h.film(PartState::Missing).await;
        let mut files = vec![(film, avi_running(112, pad))];
        files.extend(other.map(|(name, runs)| (name, avi_running(runs, 0))));
        let (state, steps) = h.complete(&files).await;
        assert_eq!(state, JobState::Succeeded, "{film}: {steps:#?}");
        assert_eq!(h.files(), [WHOLE], "{film}: {steps:#?}");
    }
}

/// Videos that are not certainly the one whole film place nothing.
#[tokio::test]
async fn numbered_videos_not_certainly_the_whole_film_are_refused() {
    const NOT_ONE: &str = "numbered pieces, not certainly one film";
    const ONE_DISC: &str = "one disc, not the whole film";
    // The film's listed minutes; each video and its minutes; the refusing step and its reason.
    type Case = (
        Option<u32>,
        &'static [(&'static str, u32)],
        Option<(&'static str, &'static str)>,
    );
    let cases: [Case; 8] = [
        // #1676's neighbor: numbered both by disc and by part, so either could be the piece mark.
        (
            Some(112),
            &[
                ("Dust.Sea.2021.pt1.cd1.avi", 40),
                ("Dust.Sea.2021.pt1.cd2.avi", 36),
                ("Dust.Sea.2021.pt2.cd1.avi", 36),
            ],
            None,
        ),
        // Two feature-length videos numbered by folder are two films, not one cut in two.
        (
            Some(112),
            &[
                ("Disc 1/grains-dustsea.avi", 112),
                ("Disc 2/grains-dustsea.avi", 100),
            ],
            Some(("verify", NOT_ONE)),
        ),
        // `part` pieces may be two films of one story (8.9).
        (
            Some(112),
            &[
                ("grains-dustsea-part1.avi", 58),
                ("grains-dustsea-part2.avi", 54),
            ],
            Some(("verify", NOT_ONE)),
        ),
        // Each piece is over the sample floor, but not half the film together.
        (
            Some(112),
            &[
                ("grains-dustsea-cd1.avi", 30),
                ("grains-dustsea-cd2.avi", 20),
            ],
            Some(("verify", "runs 50 mins, under half the film's 1 hr 52 mins")),
        ),
        // #1540, #1677: cd1 alone runs over half, and was placed as the film. The disc's number
        // may be in its folder only. A disc of an uneven two runs 80, under three quarters.
        (
            Some(112),
            &[("grains-dustsea-cd1.avi", 58)],
            Some(("matcher", ONE_DISC)),
        ),
        (
            Some(112),
            &[("CD2/grains-dustsea.avi", 58)],
            Some(("matcher", ONE_DISC)),
        ),
        (
            Some(112),
            &[("Disc 1/grains-dustsea.avi", 80)],
            Some(("matcher", ONE_DISC)),
        ),
        // #1677: with no listed running time, a full-length disc cannot show it is the film.
        (
            None,
            &[("Disc 1/grains-dustsea.avi", 112)],
            Some(("matcher", ONE_DISC)),
        ),
    ];
    for (listed, videos, refused) in cases {
        let h = hunt();
        h.matched_film("Dust Sea", 2021, "hd", PartState::Missing, listed)
            .await;
        // Padded apart, so no two are one file.
        let files: Vec<_> = (videos.iter().rev().enumerate())
            .map(|(n, (name, runs))| (*name, avi_running(*runs, n * 50)))
            .rev()
            .collect();
        let (state, steps) = h.complete(&files).await;
        let case = format!("{videos:?}: {steps:#?}");
        assert!(h.files().is_empty(), "{case}");
        assert_eq!(state, JobState::Failed, "{case}");
        assert_ne!(h.want_state().await, WantState::Available, "{case}");
        let Some((step, reason)) = refused else {
            continue;
        };
        let names: Vec<&str> = videos.iter().map(|(name, _)| *name).collect();
        let (step, said) = (
            format!("{step} Rejected: "),
            format!("{}: {reason}", names.join(" + ")),
        );
        assert!(
            (steps.iter()).any(|s| s.starts_with(&step) && s.ends_with(&said)),
            "{case}"
        );
    }
}

impl Hunt {
    /// `bytes` held at `path` as the film's 720p file.
    async fn holds(&self, part: &PartId, path: &'static str, bytes: Vec<u8>) {
        let held = self.path("media").join(path);
        std::fs::create_dir_all(held.parent().unwrap()).unwrap();
        let size = bytes.len() as u64;
        std::fs::write(&held, bytes).unwrap();
        let part = part.clone();
        self.store
            .call(move |c| {
                let quality = r#"{"source":"web_dl","resolution":"720p","modifier":null}"#;
                let id = common::hold(c, &part, "media", path, size, quality)?;
                let mut pieces = [(1, CD1), (2, CD2)].into_iter();
                if let Some((number, _)) = pieces.find(|(_, cd)| *cd == path) {
                    c.execute(
                        "UPDATE media_file SET body = json_set(body, '$.piece', ?1) WHERE id = ?2",
                        (number, &id),
                    )?;
                }
                Ok(())
            })
            .await
            .unwrap();
    }
}

/// The new pieces retire the held file and never each other. With a person's file at cd2's
/// name, which the Guard keeps, cd1 alone is not recorded: half a film would retire the whole
/// one.
#[tokio::test]
async fn an_upgrade_in_pieces_replaces_the_held_file_only_with_both() {
    for blocked in [false, true] {
        let case = format!("cd2 blocked: {blocked}");
        let h = hunt();
        let part = h.film(PartState::Available).await;
        h.holds(&part, HELD, avi_running(112, 0)).await;
        if blocked {
            std::fs::write(h.path("media").join(CD2), b"a person's file").unwrap();
        }
        let (state, steps) = h.complete(&two_discs()).await;
        if !blocked {
            assert_eq!(state, JobState::Succeeded, "{case}: {steps:#?}");
            assert_eq!(h.files(), [CD1, CD2], "{case}: {steps:#?}");
            assert_eq!(h.live_pieces().await, both_live(), "{case}");
            continue;
        }
        assert_ne!(state, JobState::Succeeded, "{case}: {steps:#?}");
        let said = format!("placer Failed: {CD1}: placed without its other pieces, not recorded");
        assert!(steps.contains(&said), "{case}: {steps:#?}");
        let live = h.live_pieces().await;
        assert_eq!(live, [(HELD.to_owned(), None)], "{case}: {steps:#?}");
        assert!(
            h.path("media").join(HELD).exists(),
            "{case}: the film stays"
        );
        assert_eq!(h.want_state().await, WantState::Available, "{case}");
    }
}

const OLD_PIECE: &[u8] = b"an old piece, placed under the name the new one takes";
const STRANGER: &[u8] = b"a person's file, saved over cd2 a moment ago";

/// What [`Upsetting`] does when it places cd2.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Upset {
    Nothing,
    /// Fails, as a full disk does.
    Fails,
    /// A person saves another file over the old cd2 first, as an editor does.
    Swapped,
}

/// The real Placer, upset at cd2.
struct Upsetting {
    old_cd2: PathBuf,
    upset: Upset,
}

impl Placer for Upsetting {
    fn place(
        &self,
        source: SourcePath,
        destination: DestinationPath,
        job: &JobId,
        methods: &[PlacementMethod],
        retire: Option<Retire>,
    ) -> BoxFuture<'_, Result<Placed, OperationError>> {
        // File name only: the temp folder can hold the marker too (#1940).
        let name = destination.as_path().file_name().unwrap_or_default();
        if name.to_string_lossy().contains("cd2") {
            match self.upset {
                Upset::Nothing => {}
                Upset::Fails => {
                    let error = PlacementError::Method {
                        method: PlacementMethod::Copy,
                        source: std::io::ErrorKind::StorageFull.into(),
                    };
                    return Box::pin(std::future::ready(Err(error.into())));
                }
                Upset::Swapped => {
                    let saving = self.old_cd2.with_extension("saving");
                    std::fs::write(&saving, STRANGER).unwrap();
                    std::fs::rename(&saving, &self.old_cd2).unwrap();
                }
            }
        }
        FilePlacer.place(source, destination, job, methods, retire)
    }

    fn probe(&self, dir: PathBuf) -> BoxFuture<'_, Result<StorageProbe, OperationError>> {
        FilePlacer.probe(dir)
    }
}

/// The file at `path`: its text, or a video's size.
fn content(h: &Hunt, path: &str) -> String {
    let bytes = std::fs::read(h.path("media").join(path)).unwrap();
    match String::from_utf8(bytes) {
        Ok(text) => text,
        Err(video) => format!("a video of {} bytes", video.as_bytes().len()),
    }
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8(bytes.to_vec()).unwrap()
}

/// The film is held as CD1 and CD2, the names its upgrade's pieces take. Each old piece is
/// replaced by a rename, with nothing left beside them, or none is: cd2 fails to place
/// (#1675), or a person saved another file over it after the Guard checked it, which is kept.
#[tokio::test]
async fn an_upgrade_in_pieces_under_the_same_names_replaces_both_or_neither() {
    let video = |minutes, pad| format!("a video of {} bytes", avi_running(minutes, pad).len());
    for (upset, cd1, cd2) in [
        (Upset::Nothing, video(58, 100), video(54, 0)),
        (Upset::Fails, text(OLD_PIECE), text(OLD_PIECE)),
        (Upset::Swapped, text(OLD_PIECE), text(STRANGER)),
    ] {
        let h = hunt_placing(NAME, |world| {
            Arc::new(Upsetting {
                old_cd2: world.path("media").join(CD2),
                upset,
            })
        });
        let part = h.film(PartState::Available).await;
        h.holds(&part, CD1, OLD_PIECE.to_vec()).await;
        h.holds(&part, CD2, OLD_PIECE.to_vec()).await;
        let (state, steps) = h.complete(&two_discs()).await;
        let case = format!("{upset:?}: {steps:#?}");
        let placed = state == JobState::Succeeded;
        assert_eq!(placed, upset == Upset::Nothing, "{case}");
        assert_eq!(h.files(), [CD1, CD2], "{case}");
        assert_eq!(content(&h, CD1), cd1, "{case}");
        assert_eq!(content(&h, CD2), cd2, "{case}");
        if upset == Upset::Swapped {
            let guarded = steps.iter().any(|s| s.starts_with("guard Failed: "));
            assert!(guarded, "{case}");
        } else {
            assert_eq!(h.live_pieces().await, both_live(), "{case}");
        }
        assert_eq!(h.placing().await, 0, "{case}");
    }
}

const EPISODE: &str = "Quiet.Hollow.S01E01.1080p.BluRay.x264-GRAINS";
const PACK: &str = "Quiet.Hollow.S01.1080p.BluRay.x264-GRAINS";

impl Hunt {
    /// A Want for the show's 50-minute episodes of season 1, `numbers`, none held; its
    /// Download finished with `videos`, each a file and its minutes.
    async fn complete_show(
        &self,
        numbers: &[u32],
        videos: &[(&str, u32)],
    ) -> (JobState, Vec<String>) {
        let episodes: Vec<_> = numbers.iter().map(|number| (1, *number)).collect();
        self.matched_show("Quiet Hollow", 2021, "hd", &episodes, Some(50))
            .await;
        // Padded apart, so no two are one file.
        let files: Vec<_> = (videos.iter().enumerate())
            .map(|(n, (name, runs))| (*name, avi_running(*runs, n * 100)))
            .collect();
        self.complete(&files).await
    }
}

/// #1493: part1 runs 30 of the episode's 50 minutes, over half, and was placed as the
/// episode. The Library never joins an episode's pieces. In a pack, one episode in pieces
/// refuses the whole of it. #1540: one disc of an episode is no episode either.
#[tokio::test]
async fn an_episode_in_pieces_or_on_one_disc_of_several_is_refused() {
    for (release, numbers, videos, of, pieces, reason) in [
        (
            EPISODE,
            &[1][..],
            &[
                ("Quiet.Hollow.S01E01.part1.avi", 30),
                ("Quiet.Hollow.S01E01.part2.avi", 20),
            ][..],
            "",
            &[
                "/Quiet.Hollow.S01E01.part1.avi + ",
                "/Quiet.Hollow.S01E01.part2.avi",
            ][..],
            "an episode in numbered pieces",
        ),
        (
            PACK,
            &[1, 2],
            &[
                ("Quiet.Hollow.S01E01.avi", 50),
                ("Quiet.Hollow.S01E02.cd1.avi", 30),
                ("Quiet.Hollow.S01E02.cd2.avi", 20),
            ],
            "S01E02: ",
            &[
                "/Quiet.Hollow.S01E02.cd1.avi + ",
                "/Quiet.Hollow.S01E02.cd2.avi",
            ],
            "an episode in numbered pieces",
        ),
        (
            EPISODE,
            &[1],
            &[("Quiet.Hollow.S01E01.cd1.avi", 30)],
            "",
            &["/Quiet.Hollow.S01E01.cd1.avi"],
            "one disc, not the whole episode",
        ),
    ] {
        let h = hunt_for(release);
        let (state, steps) = h.complete_show(numbers, videos).await;
        assert!(h.files().is_empty(), "{videos:?}: {steps:#?}");
        assert_ne!(state, JobState::Succeeded, "{videos:?}");
        let (start, end) = (format!("matcher Rejected: {of}"), format!(": {reason}"));
        assert!(
            steps.iter().any(|s| s.starts_with(&start)
                && pieces.iter().all(|piece| s.contains(piece))
                && s.ends_with(&end)),
            "{videos:?}: {steps:#?}"
        );
    }
}

/// A story told over two episodes may name them `Part 1` and `Part 2`, a box set's discs hold
/// whole episodes, and a cd1 that runs the episode's length is it (#1677).
#[tokio::test]
async fn whole_episodes_with_a_part_or_a_disc_in_their_name_are_placed() {
    for (release, numbers, videos) in [
        (
            PACK,
            &[1, 2][..],
            &[
                ("Quiet.Hollow.S01E01.The.Flood.Part.1.avi", 50),
                ("Quiet.Hollow.S01E02.The.Flood.Part.2.avi", 50),
            ][..],
        ),
        (
            PACK,
            &[1, 2],
            &[
                ("Disc 1/Quiet.Hollow.S01E01.avi", 50),
                ("Disc 1/Quiet.Hollow.S01E02.avi", 50),
            ],
        ),
        (EPISODE, &[1], &[("Quiet.Hollow.S01E01.cd1.avi", 50)]),
    ] {
        let h = hunt_for(release);
        let (state, steps) = h.complete_show(numbers, videos).await;
        assert_eq!(state, JobState::Succeeded, "{videos:?}: {steps:#?}");
        assert_eq!(h.files().len(), videos.len(), "{videos:?}: {steps:#?}");
    }
}
