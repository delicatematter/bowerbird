//! A film in numbered pieces (BEHAVIORS.md 5.17, 8.9), from a chosen Release to placed
//! files, with the real Unpack, HeaderReader and Placer on a temp folder.
#![allow(clippy::unwrap_used, reason = "test helpers")]
#![allow(clippy::disallowed_methods, reason = "tests set up their own files")]

mod common;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::{IndexerId, JobId, WantId};
use bowerbird_core::plugin::{
    ClientDownloadId, DestinationPath, DownloadFile, IndexerProtocol, Placed, PlacementMethod,
    Placer, Retire, SourcePath, StorageProbe,
};
use bowerbird_core::{OperationError, PartState, WantState};
use bowerbird_engine::{Engine, EngineSettings, Indexers, JobState, Plugins, StepResult};
use bowerbird_files::placer::{FilePlacer, PlacementError};
use bowerbird_wants::want;
use common::{World, release_from};
use futures::future::BoxFuture;

const FILM: &[u8] = include_bytes!("fixtures/ffmpeg/film-1h52m-1920x800.avi");
const SAMPLE: &[u8] = include_bytes!("fixtures/recorded/sample-1m04s-576x432.avi");

const NAME: &str = "Dust.Sea.2021.1080p.BluRay.x264-GRAINS";
const HELD: &str = "Dust Sea (2021)/Dust Sea (2021) [WEBDL-720p].avi";
const CD1: &str = "Dust Sea (2021)/Dust Sea (2021) [Bluray-1080p] - cd1.avi";
const CD2: &str = "Dust Sea (2021)/Dust Sea (2021) [Bluray-1080p] - cd2.avi";

struct Hunt {
    world: World,
    engine: Engine,
    /// The one Release the Tracker finds, and its Download's folder.
    release: &'static str,
}

fn hunt() -> Hunt {
    hunt_for(NAME)
}

fn hunt_for(release: &'static str) -> Hunt {
    hunt_placing(release, |_| Arc::new(FilePlacer))
}

fn hunt_placing(release: &'static str, placer: impl FnOnce(&World) -> Arc<dyn Placer>) -> Hunt {
    let world = World::with_media_paths(|dir| vec![("media", dir.join("media"))]);
    let indexers: Arc<Indexers> = Arc::new(move || {
        let indexer: Arc<dyn IndexerProtocol> =
            FakeFeed::finding(vec![release_from("fake", release)]);
        BTreeMap::from([(IndexerId::new("fake"), indexer)])
    });
    let plugins = Plugins {
        indexers,
        profiles: common::profiles(serde_json::json!({"hd": {
            "levels": [{ "resolution": "1080p" }, { "resolution": "720p" }],
            "choose_after": "0s",
        }})),
        processor: Some(Arc::new(bowerbird_files::process::Unpack)),
        container_reader: Arc::new(bowerbird_files::process::HeaderReader),
        placer: placer(&world),
        ..world.plugins()
    };
    let settings = EngineSettings {
        take_files_it_cannot_check: false,
        ..world.settings()
    };
    let engine = world.engine(settings, plugins);
    Hunt {
        world,
        engine,
        release,
    }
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
        let root = self.world.path("media");
        let mut found = Vec::new();
        walk(&root, &root, &mut found);
        found.sort();
        found
    }

    /// A Want for the 112-minute film with no file, its Download finished with `files`
    /// (relative to the Download's folder): the Job's state and steps after Place.
    async fn deliver(&self, files: &[(&str, Vec<u8>)]) -> (JobState, Vec<String>) {
        self.world
            .matched_film("Dust Sea", 2021, "hd", PartState::Missing, Some(112))
            .await;
        self.complete(files).await
    }

    async fn complete(&self, files: &[(&str, Vec<u8>)]) -> (JobState, Vec<String>) {
        let id = self.want_id().await;
        let jobs = self.engine.search(id).await.unwrap();
        self.engine.tick().await.unwrap();
        let files = files
            .iter()
            .map(|(relative, bytes)| {
                let path = self
                    .world
                    .path("downloads")
                    .join(self.release)
                    .join(relative);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(&path, bytes).unwrap();
                DownloadFile {
                    path,
                    bytes: bytes.len() as u64,
                }
            })
            .collect();
        self.world
            .client
            .complete(&ClientDownloadId::new("fake-1"), files);
        self.engine.tick().await.unwrap();
        let (job, steps) = self.world.job(&self.engine, &jobs[0]).await;
        (job.state, said(&steps))
    }

    /// Placing files still recorded.
    async fn placing(&self) -> i64 {
        self.world
            .store
            .call(|c| Ok(c.query_row("SELECT count(*) FROM placing", [], |row| row.get(0))?))
            .await
            .unwrap()
    }

    async fn want_id(&self) -> WantId {
        self.world
            .store
            .call(|c| Ok(c.query_row("SELECT id FROM want", [], |row| row.get(0))?))
            .await
            .unwrap()
    }

    async fn want_state(&self) -> WantState {
        let id = self.want_id().await;
        self.world
            .store
            .call(move |c| Ok(want::get(c, &id)?.state))
            .await
            .unwrap()
    }

    /// Live media files: path and piece.
    async fn live(&self) -> Vec<(String, Option<u32>)> {
        self.world
            .store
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

/// #1462: CD1 runs 58 of the film's 112 minutes, over half, and was placed as the film.
#[tokio::test]
async fn a_film_on_two_discs_is_placed_as_both_pieces() {
    let h = hunt();
    let (state, steps) = h
        .deliver(&[
            ("CD1/grains-dustsea-cd1.avi", avi_running(58, 100)),
            ("CD2/grains-dustsea-cd2.avi", avi_running(54, 0)),
        ])
        .await;
    assert_eq!(h.files(), [CD1, CD2], "{steps:#?}");
    assert_eq!(state, JobState::Succeeded, "{steps:#?}");
    assert_eq!(h.want_state().await, WantState::Available);
    assert!(
        steps.contains(
            &"verify Ok: grains-dustsea-cd1.avi + grains-dustsea-cd2.avi: 1h 52m, 1920x800"
                .to_owned()
        ),
        "{steps:#?}"
    );
    let pieces = vec![(CD1.to_owned(), Some(1)), (CD2.to_owned(), Some(2))];
    assert_eq!(h.live().await, pieces);

    // A scan reads them back as the one film they were placed as.
    let scanned = h.engine.scan_library().await.unwrap().unwrap();
    let media = scanned.media_paths.values().next().unwrap();
    assert_eq!(
        (media.refused.as_ref(), media.unmatched, media.known),
        (None, 0, 1)
    );
    assert_eq!(h.live().await, pieces);
}

/// #1676: a film whose title carries `Part 2`, on two discs: both pieces are placed.
#[tokio::test]
async fn a_part_2_film_on_two_discs_is_placed_as_both_pieces() {
    let h = hunt_for("Dust.Sea.Part.2.2021.1080p.BluRay.x264-GRAINS");
    h.world
        .matched_film("Dust Sea Part 2", 2021, "hd", PartState::Missing, Some(112))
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

/// #1676's neighbor: the files are numbered both by disc and by part, so either could be
/// the piece mark, and Place refuses.
#[tokio::test]
async fn files_numbered_two_ways_are_refused() {
    let h = hunt_for("Dust.Sea.2021.1080p.BluRay.x264-GRAINS");
    h.world
        .matched_film("Dust Sea", 2021, "hd", PartState::Missing, Some(112))
        .await;
    let (state, steps) = h
        .complete(&[
            ("Dust.Sea.2021.pt1.cd1.avi", avi_running(40, 100)),
            ("Dust.Sea.2021.pt1.cd2.avi", avi_running(36, 50)),
            ("Dust.Sea.2021.pt2.cd1.avi", avi_running(36, 0)),
        ])
        .await;
    assert_eq!(state, JobState::Failed, "{steps:#?}");
    assert!(h.files().is_empty(), "{steps:#?}");
}

/// #1492: the pieces share one file name, numbered only by their folders. CD1 runs over
/// half the film and was placed as the film.
#[tokio::test]
async fn pieces_numbered_by_their_folders_are_placed_as_both() {
    let h = hunt();
    let (state, steps) = h
        .deliver(&[
            ("CD1/grains-dustsea.avi", avi_running(58, 100)),
            ("CD2/grains-dustsea.avi", avi_running(54, 0)),
        ])
        .await;
    assert_eq!(h.files(), [CD1, CD2], "{steps:#?}");
    assert_eq!(state, JobState::Succeeded, "{steps:#?}");
    assert_eq!(h.want_state().await, WantState::Available);
    assert!(
        steps.contains(
            &"verify Ok: CD1/grains-dustsea.avi + CD2/grains-dustsea.avi: 1h 52m, 1920x800"
                .to_owned()
        ),
        "{steps:#?}"
    );
    let pieces = vec![(CD1.to_owned(), Some(1)), (CD2.to_owned(), Some(2))];
    assert_eq!(h.live().await, pieces);
    let scanned = h.engine.scan_library().await.unwrap().unwrap();
    let media = scanned.media_paths.values().next().unwrap();
    assert_eq!(
        (media.refused.as_ref(), media.unmatched, media.known),
        (None, 0, 1)
    );
    assert_eq!(h.live().await, pieces);
}

/// Two feature-length videos numbered by folder are two films, not one cut in two.
#[tokio::test]
async fn two_films_numbered_by_their_folders_are_refused() {
    let h = hunt();
    let (state, steps) = h
        .deliver(&[
            ("Disc 1/grains-dustsea.avi", avi_running(112, 100)),
            ("Disc 2/grains-dustsea.avi", avi_running(100, 0)),
        ])
        .await;
    assert!(h.files().is_empty(), "{steps:#?}");
    assert_ne!(state, JobState::Succeeded);
    assert!(
        steps.contains(
            &"verify Rejected: Disc 1/grains-dustsea.avi + Disc 2/grains-dustsea.avi: \
              numbered pieces, not certainly one film"
                .to_owned()
        ),
        "{steps:#?}"
    );
}

/// The same file name in folders without a number is the film and a copy, not pieces.
#[tokio::test]
async fn alike_names_in_unnumbered_folders_place_the_largest() {
    let h = hunt();
    let (state, steps) = h
        .deliver(&[
            ("Main/grains-dustsea.avi", avi_running(112, 100)),
            ("Extras/grains-dustsea.avi", avi_running(54, 0)),
        ])
        .await;
    assert_eq!(state, JobState::Succeeded, "{steps:#?}");
    assert_eq!(
        h.files(),
        ["Dust Sea (2021)/Dust Sea (2021) [Bluray-1080p].avi"]
    );
}

/// Each piece is over the sample floor, but together they run 50 of 112 minutes.
#[tokio::test]
async fn pieces_under_half_the_film_together_are_refused() {
    let h = hunt();
    let (state, steps) = h
        .deliver(&[
            ("grains-dustsea-cd1.avi", avi_running(30, 100)),
            ("grains-dustsea-cd2.avi", avi_running(20, 0)),
        ])
        .await;
    assert!(h.files().is_empty(), "{steps:#?}");
    assert_ne!(state, JobState::Succeeded);
    let refused = steps.iter().find(|s| s.starts_with("verify Rejected"));
    assert_eq!(
        refused.map(String::as_str),
        Some(
            "verify Rejected: grains-dustsea-cd1.avi + grains-dustsea-cd2.avi: runs 50m 0s, \
             under half the film's 1 h 52 min"
        ),
        "{steps:#?}"
    );
}

/// `part` pieces of 58 and 54 minutes may be two films of one story (8.9).
#[tokio::test]
async fn long_parts_are_refused_as_not_certainly_one_film() {
    let h = hunt();
    let (state, steps) = h
        .deliver(&[
            ("grains-dustsea-part1.avi", avi_running(58, 100)),
            ("grains-dustsea-part2.avi", avi_running(54, 0)),
        ])
        .await;
    assert!(h.files().is_empty(), "{steps:#?}");
    assert_ne!(state, JobState::Succeeded);
    assert!(
        steps.contains(
            &"verify Rejected: grains-dustsea-part1.avi + grains-dustsea-part2.avi: \
              numbered pieces, not certainly one film"
                .to_owned()
        ),
        "{steps:#?}"
    );
}

/// An hour-long extra beside the film is not a piece of it.
#[tokio::test]
async fn a_long_extra_beside_the_film_is_left_out() {
    let h = hunt();
    let (state, steps) = h
        .deliver(&[
            ("grains-dustsea.avi", avi_running(112, 0)),
            ("grains-dustsea.making.of.avi", avi_running(58, 0)),
        ])
        .await;
    assert_eq!(state, JobState::Succeeded, "{steps:#?}");
    assert_eq!(
        h.files(),
        ["Dust Sea (2021)/Dust Sea (2021) [Bluray-1080p].avi"]
    );
}

#[tokio::test]
async fn a_sample_beside_the_pieces_is_left_out() {
    let h = hunt();
    let (state, steps) = h
        .deliver(&[
            ("grains-dustsea-cd1.avi", avi_running(58, 100)),
            ("grains-dustsea-cd2.avi", avi_running(54, 0)),
            ("Sample/grains-dustsea-sample.avi", SAMPLE.to_vec()),
        ])
        .await;
    assert_eq!(state, JobState::Succeeded, "{steps:#?}");
    assert_eq!(h.files(), [CD1, CD2]);
}

/// The new pieces retire the held file and never each other.
#[tokio::test]
async fn an_upgrade_in_pieces_replaces_the_held_file_with_both() {
    let h = hunt();
    let (_, part) = h
        .world
        .matched_film("Dust Sea", 2021, "hd", PartState::Available, Some(112))
        .await;
    let held = h.world.path("media").join(HELD);
    std::fs::create_dir_all(held.parent().unwrap()).unwrap();
    std::fs::write(&held, avi_running(112, 0)).unwrap();
    h.world
        .store
        .call(move |c| {
            common::hold(
                c,
                &part,
                "media",
                HELD,
                4,
                r#"{"source":"web_dl","resolution":"720p","modifier":null}"#,
            )
        })
        .await
        .unwrap();
    let (state, steps) = h
        .complete(&[
            ("grains-dustsea-cd1.avi", avi_running(58, 100)),
            ("grains-dustsea-cd2.avi", avi_running(54, 0)),
        ])
        .await;
    assert_eq!(state, JobState::Succeeded, "{steps:#?}");
    assert_eq!(h.files(), [CD1, CD2], "{steps:#?}");
    assert_eq!(
        h.live().await,
        [(CD1.to_owned(), Some(1)), (CD2.to_owned(), Some(2))]
    );
}

/// cd1 placed and cd2 not: recorded, half a film would retire the whole one.
#[tokio::test]
async fn a_film_placed_without_a_piece_is_not_recorded_and_keeps_the_held_file() {
    let h = hunt();
    let (_, part) = h
        .world
        .matched_film("Dust Sea", 2021, "hd", PartState::Available, Some(112))
        .await;
    let held = h.world.path("media").join(HELD);
    std::fs::create_dir_all(held.parent().unwrap()).unwrap();
    std::fs::write(&held, avi_running(112, 0)).unwrap();
    // Not Bowerbird's: the Guard keeps it, so cd2 is not placed.
    std::fs::write(h.world.path("media").join(CD2), b"a person's file").unwrap();
    h.world
        .store
        .call(move |c| {
            common::hold(
                c,
                &part,
                "media",
                HELD,
                4,
                r#"{"source":"web_dl","resolution":"720p","modifier":null}"#,
            )
        })
        .await
        .unwrap();
    let (state, steps) = h
        .complete(&[
            ("grains-dustsea-cd1.avi", avi_running(58, 100)),
            ("grains-dustsea-cd2.avi", avi_running(54, 0)),
        ])
        .await;
    assert_ne!(state, JobState::Succeeded, "{steps:#?}");
    assert!(
        steps.contains(&format!(
            "placer Failed: {CD1}: placed without its other pieces, not recorded"
        )),
        "{steps:#?}"
    );
    assert_eq!(h.live().await, [(HELD.to_owned(), None)], "{steps:#?}");
    assert!(held.exists(), "the held film stays");
    assert_ne!(h.want_state().await, WantState::Available);
}

const OLD_PIECE: &[u8] = b"an old piece, placed under the name the new one takes";
const STRANGER: &[u8] = b"a person's file, saved over cd2 a moment ago";

/// What [`Upsetting`] does when it places cd2.
#[derive(Clone, Copy)]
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

/// The film held as CD1 and CD2, the names its upgrade's pieces take; then that upgrade,
/// its Placer upset by `upset`.
async fn upgrade_under_the_same_names(upset: Upset) -> (Hunt, JobState, Vec<String>) {
    let h = hunt_placing(NAME, |world| {
        Arc::new(Upsetting {
            old_cd2: world.path("media").join(CD2),
            upset,
        })
    });
    let (_, part) = h
        .world
        .matched_film("Dust Sea", 2021, "hd", PartState::Available, Some(112))
        .await;
    for (number, path) in [(1, CD1), (2, CD2)] {
        let held = h.world.path("media").join(path);
        std::fs::create_dir_all(held.parent().unwrap()).unwrap();
        std::fs::write(&held, OLD_PIECE).unwrap();
        let part = part.clone();
        h.world
            .store
            .call(move |c| {
                let id = common::hold(
                    c,
                    &part,
                    "media",
                    path,
                    OLD_PIECE.len() as u64,
                    r#"{"source":"web_dl","resolution":"720p","modifier":null}"#,
                )?;
                c.execute(
                    "UPDATE media_file SET body = json_set(body, '$.piece', ?1) WHERE id = ?2",
                    (number, &id),
                )?;
                Ok(())
            })
            .await
            .unwrap();
    }
    let (state, steps) = h
        .complete(&[
            ("grains-dustsea-cd1.avi", avi_running(58, 100)),
            ("grains-dustsea-cd2.avi", avi_running(54, 0)),
        ])
        .await;
    (h, state, steps)
}

/// The file at `path`: its text, or a video's size.
fn holds(h: &Hunt, path: &str) -> String {
    let bytes = std::fs::read(h.world.path("media").join(path)).unwrap();
    match String::from_utf8(bytes) {
        Ok(text) => text,
        Err(video) => format!("a video of {} bytes", video.as_bytes().len()),
    }
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8(bytes.to_vec()).unwrap()
}

/// The pieces take the old pieces' names: each old piece is replaced by a rename, and
/// nothing is left beside them.
#[tokio::test]
async fn an_upgrade_in_pieces_under_the_same_names_replaces_both() {
    let (h, state, steps) = upgrade_under_the_same_names(Upset::Nothing).await;
    assert_eq!(state, JobState::Succeeded, "{steps:#?}");
    assert_eq!(h.files(), [CD1, CD2], "{steps:#?}");
    for (path, video) in [(CD1, avi_running(58, 100)), (CD2, avi_running(54, 0))] {
        assert_eq!(holds(&h, path), format!("a video of {} bytes", video.len()));
    }
    assert_eq!(
        h.live().await,
        [(CD1.to_owned(), Some(1)), (CD2.to_owned(), Some(2))]
    );
    assert_eq!(h.placing().await, 0);
}

/// #1675: cd2 fails to place. cd1 has not replaced the old cd1: all pieces are placed, or
/// none replaces anything.
#[tokio::test]
async fn a_piece_that_fails_to_place_leaves_every_old_piece() {
    let (h, state, steps) = upgrade_under_the_same_names(Upset::Fails).await;
    assert_ne!(state, JobState::Succeeded, "{steps:#?}");
    assert_eq!(h.files(), [CD1, CD2], "{steps:#?}");
    assert_eq!(holds(&h, CD1), text(OLD_PIECE), "{steps:#?}");
    assert_eq!(holds(&h, CD2), text(OLD_PIECE));
    assert_eq!(
        h.live().await,
        [(CD1.to_owned(), Some(1)), (CD2.to_owned(), Some(2))]
    );
    assert_eq!(h.placing().await, 0);
}

/// A person saved another file over cd2 after the Guard checked it: that file is kept, and
/// cd1 is not replaced either.
#[tokio::test]
async fn a_piece_changed_since_the_check_leaves_every_old_piece() {
    let (h, state, steps) = upgrade_under_the_same_names(Upset::Swapped).await;
    assert_ne!(state, JobState::Succeeded, "{steps:#?}");
    assert_eq!(h.files(), [CD1, CD2], "{steps:#?}");
    assert_eq!(holds(&h, CD1), text(OLD_PIECE), "{steps:#?}");
    assert_eq!(holds(&h, CD2), text(STRANGER));
    assert!(
        steps.iter().any(|s| s.starts_with("guard Failed: ")),
        "{steps:#?}"
    );
    assert_eq!(h.placing().await, 0);
}

const EPISODE: &str = "Quiet.Hollow.S01E01.1080p.BluRay.x264-GRAINS";
const PACK: &str = "Quiet.Hollow.S01.1080p.BluRay.x264-GRAINS";

impl Hunt {
    /// A Want for the show's 50-minute `episodes`, none held, its Download finished with
    /// `files`.
    async fn deliver_show(
        &self,
        episodes: &[(u32, u32)],
        files: &[(&str, Vec<u8>)],
    ) -> (JobState, Vec<String>) {
        self.world
            .matched_show("Quiet Hollow", 2021, "hd", episodes, Some(50))
            .await;
        self.complete(files).await
    }
}

/// #1493: part1 runs 30 of the episode's 50 minutes, over half, and was placed as the
/// episode. The Library never joins an episode's pieces.
#[tokio::test]
async fn an_episode_in_numbered_pieces_is_refused() {
    let h = hunt_for(EPISODE);
    let (state, steps) = h
        .deliver_show(
            &[(1, 1)],
            &[
                ("Quiet.Hollow.S01E01.part1.avi", avi_running(30, 100)),
                ("Quiet.Hollow.S01E01.part2.avi", avi_running(20, 0)),
            ],
        )
        .await;
    assert!(h.files().is_empty(), "{steps:#?}");
    assert_ne!(state, JobState::Succeeded);
    assert!(
        steps.iter().any(|s| s.starts_with("matcher Rejected: ")
            && s.contains("/Quiet.Hollow.S01E01.part1.avi + ")
            && s.ends_with("/Quiet.Hollow.S01E01.part2.avi: an episode in numbered pieces")),
        "{steps:#?}"
    );
}

/// A story told over two episodes may name them `Part 1` and `Part 2`: each is whole.
#[tokio::test]
async fn two_episodes_named_part_1_and_part_2_are_both_placed() {
    let h = hunt_for(PACK);
    let (state, steps) = h
        .deliver_show(
            &[(1, 1), (1, 2)],
            &[
                (
                    "Quiet.Hollow.S01E01.The.Flood.Part.1.avi",
                    avi_running(50, 100),
                ),
                (
                    "Quiet.Hollow.S01E02.The.Flood.Part.2.avi",
                    avi_running(50, 0),
                ),
            ],
        )
        .await;
    assert_eq!(state, JobState::Succeeded, "{steps:#?}");
    assert_eq!(h.files().len(), 2, "{steps:#?}");
}

/// One episode in pieces refuses the pack: the whole episode beside it is not placed.
#[tokio::test]
async fn a_pack_with_one_episode_in_pieces_places_nothing() {
    let h = hunt_for(PACK);
    let (state, steps) = h
        .deliver_show(
            &[(1, 1), (1, 2)],
            &[
                ("Quiet.Hollow.S01E01.avi", avi_running(50, 0)),
                ("Quiet.Hollow.S01E02.cd1.avi", avi_running(30, 100)),
                ("Quiet.Hollow.S01E02.cd2.avi", avi_running(20, 0)),
            ],
        )
        .await;
    assert!(h.files().is_empty(), "{steps:#?}");
    assert_ne!(state, JobState::Succeeded);
    assert!(
        steps
            .iter()
            .any(|s| s.starts_with("matcher Rejected: S01E02: ")
                && s.contains("/Quiet.Hollow.S01E02.cd1.avi + ")
                && s.ends_with("/Quiet.Hollow.S01E02.cd2.avi: an episode in numbered pieces")),
        "{steps:#?}"
    );
}

/// #1540: cd1 alone runs 58 of 112 minutes, over half, and was placed as the film.
#[tokio::test]
async fn one_disc_of_a_film_is_refused() {
    let h = hunt();
    let (state, steps) = h
        .deliver(&[("grains-dustsea-cd1.avi", avi_running(58, 0))])
        .await;
    assert!(h.files().is_empty(), "{steps:#?}");
    assert_ne!(state, JobState::Succeeded);
    assert_ne!(h.want_state().await, WantState::Available);
    assert!(
        steps.iter().any(|s| s.starts_with("matcher Rejected: ")
            && s.ends_with("/grains-dustsea-cd1.avi: one disc, not the whole film")),
        "{steps:#?}"
    );
}

/// #1540: the disc's number is in its folder only.
#[tokio::test]
async fn one_disc_numbered_by_its_folder_is_refused() {
    let h = hunt();
    let (state, steps) = h
        .deliver(&[("CD2/grains-dustsea.avi", avi_running(58, 0))])
        .await;
    assert!(h.files().is_empty(), "{steps:#?}");
    assert_ne!(state, JobState::Succeeded);
    assert!(
        steps.iter().any(|s| s.starts_with("matcher Rejected: ")
            && s.ends_with("/CD2/grains-dustsea.avi: one disc, not the whole film")),
        "{steps:#?}"
    );
}

/// A two-disc edition: the whole film on Disc 1, a bonus on Disc 2. The film runs its full
/// length, so it is not one disc of it.
#[tokio::test]
async fn a_whole_film_in_a_disc_1_folder_is_placed() {
    let h = hunt();
    let (state, steps) = h
        .deliver(&[
            ("Disc 1/grains-dustsea.avi", avi_running(112, 100)),
            ("Disc 2/grains-dustsea-bonus.avi", avi_running(20, 0)),
        ])
        .await;
    assert_eq!(state, JobState::Succeeded, "{steps:#?}");
    assert_eq!(
        h.files(),
        ["Dust Sea (2021)/Dust Sea (2021) [Bluray-1080p].avi"]
    );
}

/// #1677: a disc of an uneven two runs 80 of 112 minutes, under three quarters.
#[tokio::test]
async fn a_long_disc_of_a_film_is_refused() {
    let h = hunt();
    let (state, steps) = h
        .deliver(&[("Disc 1/grains-dustsea.avi", avi_running(80, 0))])
        .await;
    assert!(h.files().is_empty(), "{steps:#?}");
    assert_ne!(state, JobState::Succeeded);
    assert!(
        steps.iter().any(|s| s.starts_with("matcher Rejected: ")
            && s.ends_with("/Disc 1/grains-dustsea.avi: one disc, not the whole film")),
        "{steps:#?}"
    );
}

/// #1677: with no listed running time, a full-length disc cannot show it is the whole film.
#[tokio::test]
async fn a_disc_of_a_film_with_no_running_time_is_refused() {
    let h = hunt();
    h.world
        .matched_film("Dust Sea", 2021, "hd", PartState::Missing, None)
        .await;
    let (state, steps) = h
        .complete(&[("Disc 1/grains-dustsea.avi", avi_running(112, 0))])
        .await;
    assert!(h.files().is_empty(), "{steps:#?}");
    assert_ne!(state, JobState::Succeeded);
    assert!(
        steps.iter().any(|s| s.starts_with("matcher Rejected: ")
            && s.ends_with("/Disc 1/grains-dustsea.avi: one disc, not the whole film")),
        "{steps:#?}"
    );
}

/// #1677: the rule is the same for an episode: cd1 that runs the episode's length is it.
#[tokio::test]
async fn a_whole_episode_marked_cd1_is_placed() {
    let h = hunt_for(EPISODE);
    let (state, steps) = h
        .deliver_show(
            &[(1, 1)],
            &[("Quiet.Hollow.S01E01.cd1.avi", avi_running(50, 0))],
        )
        .await;
    assert_eq!(state, JobState::Succeeded, "{steps:#?}");
    assert_eq!(h.files().len(), 1, "{steps:#?}");
}

/// `Part 1` alone is as often a whole film of a two-film story: it is placed.
#[tokio::test]
async fn a_lone_film_named_part_1_is_placed() {
    let h = hunt();
    let (state, steps) = h
        .deliver(&[("grains-dustsea-part1.avi", avi_running(112, 0))])
        .await;
    assert_eq!(state, JobState::Succeeded, "{steps:#?}");
    assert_eq!(
        h.files(),
        ["Dust Sea (2021)/Dust Sea (2021) [Bluray-1080p].avi"]
    );
}

/// #1540: one disc of an episode.
#[tokio::test]
async fn one_disc_of_an_episode_is_refused() {
    let h = hunt_for(EPISODE);
    let (state, steps) = h
        .deliver_show(
            &[(1, 1)],
            &[("Quiet.Hollow.S01E01.cd1.avi", avi_running(30, 0))],
        )
        .await;
    assert!(h.files().is_empty(), "{steps:#?}");
    assert_ne!(state, JobState::Succeeded);
    assert!(
        steps.iter().any(|s| s.starts_with("matcher Rejected: ")
            && s.ends_with("/Quiet.Hollow.S01E01.cd1.avi: one disc, not the whole episode")),
        "{steps:#?}"
    );
}

/// A box set's discs hold whole episodes: a disc folder is no piece of one.
#[tokio::test]
async fn episodes_in_a_box_sets_disc_folder_are_placed() {
    let h = hunt_for(PACK);
    let (state, steps) = h
        .deliver_show(
            &[(1, 1), (1, 2)],
            &[
                ("Disc 1/Quiet.Hollow.S01E01.avi", avi_running(50, 100)),
                ("Disc 1/Quiet.Hollow.S01E02.avi", avi_running(50, 0)),
            ],
        )
        .await;
    assert_eq!(state, JobState::Succeeded, "{steps:#?}");
    assert_eq!(h.files().len(), 2, "{steps:#?}");
}
