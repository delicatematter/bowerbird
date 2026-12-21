//! BEHAVIORS.md 7.2: a failed upgrade never costs the file already held, whatever fails (#993).
//! A film and a show episode each hold a 720p file; an upgrade to 1080p fails five ways,
//! with the real Placer, Verify and unpacker on a temp folder.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]
#![allow(
    clippy::disallowed_methods,
    reason = "tests set up and remove their own files"
)]

mod common;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::{IndexerId, JobId, PartId, ProfileId, TitleId};
use bowerbird_core::plugin::{
    ClientDownloadId, DestinationPath, DownloadFile, DownloadState, IndexerProtocol, Placed,
    PlacementMethod, Placer, Retire, SourcePath, StorageProbe,
};
use bowerbird_core::want::{FileNumbering, PartNumber};
use bowerbird_core::{ExternalIds, Kind, OperationError, PartState, Release, Scope};
use bowerbird_engine::{
    DownloadSettings, Engine, EngineSettings, Indexers, Job, JobState, Plugins, StepResult,
};
use bowerbird_files::placer::{FilePlacer, PlacementError};
use bowerbird_library::OwnFolders;
use bowerbird_settings::Live;
use bowerbird_wants::WantSettings;
use bowerbird_wants::want::{self, NewWant};
use common::{World, read, release_from};
use futures::future::BoxFuture;

const OLD: &[u8] = b"the 720p copy, on disk before the upgrade";
const SAMPLE: &[u8] = include_bytes!("fixtures/recorded/sample-1m00s-1280x720.mkv");
const FILM: &[u8] = include_bytes!("fixtures/ffmpeg/film-1h52m-1920x800.avi");
/// A setting's shortest Span.
const STALL_LIMIT: std::time::Duration = std::time::Duration::from_secs(1);

#[derive(Debug, Clone, Copy)]
enum Failure {
    /// The Download is a sample.
    Verify,
    /// Its archive is not one.
    Processor,
    /// The client says downloading and nothing comes.
    Stall,
    /// The disk fills while the new file is written.
    Full,
    /// The Media path turns read-only after the probe found it writable.
    ReadOnly,
}

const FAILURES: [Failure; 5] = [
    Failure::Verify,
    Failure::Processor,
    Failure::Stall,
    Failure::Full,
    Failure::ReadOnly,
];

#[derive(Debug, Clone, Copy)]
enum Holder {
    Film,
    Episode,
}

impl Holder {
    /// The release name before its quality.
    fn name(self) -> &'static str {
        match self {
            Holder::Film => "Dune.2021",
            Holder::Episode => "Severance.S01E01",
        }
    }

    /// The held file, under the Media path.
    fn old_path(self) -> &'static str {
        match self {
            Holder::Film => "Dune (2021)/Dune (2021) [WEBDL-720p].mkv",
            Holder::Episode => {
                "Severance (2022)/Season 01/Severance (2022) - S01E01 [WEBDL-720p].mkv"
            }
        }
    }
}

/// The real Placer, except that placing into the Media path meets the error a full disk or
/// a read-only mount gives it. A folder's mode would not do: CI runs as root, which writes
/// through any mode. It fails before writing anything, so it does not try the real
/// Placer's cleanup after a write fails partway.
struct Failing {
    failure: Failure,
    media: PathBuf,
}

impl Placer for Failing {
    fn place(
        &self,
        source: SourcePath,
        destination: DestinationPath,
        job: &JobId,
        methods: &[PlacementMethod],
        retire: Option<Retire>,
    ) -> BoxFuture<'_, Result<Placed, OperationError>> {
        let met = match self.failure {
            Failure::Full => std::io::ErrorKind::StorageFull,
            Failure::ReadOnly => std::io::ErrorKind::ReadOnlyFilesystem,
            _ => return FilePlacer.place(source, destination, job, methods, retire),
        };
        if !destination.as_path().starts_with(&self.media) {
            return FilePlacer.place(source, destination, job, methods, retire);
        }
        let error = PlacementError::Method {
            method: PlacementMethod::Copy,
            source: met.into(),
        };
        Box::pin(std::future::ready(Err(error.into())))
    }

    fn probe(&self, dir: PathBuf) -> BoxFuture<'_, Result<StorageProbe, OperationError>> {
        FilePlacer.probe(dir)
    }
}

struct Lib {
    world: World,
    engine: Engine,
    title: TitleId,
    part: PartId,
    holder: Holder,
}

impl std::ops::Deref for Lib {
    type Target = World;

    fn deref(&self) -> &World {
        &self.world
    }
}

/// `holder`'s Part `available` with a 720p file in Media path `media`, under a Profile that
/// wants 1080p; two 1080p Releases found for it.
async fn lib(holder: Holder, failure: Failure) -> Lib {
    let mut world = World::with_media_paths(|dir| vec![("media", dir.join("media"))]);
    let own_folders =
        OwnFolders::state(world.dir.path()).with("engine.workspace_dir", world.path("workspaces"));
    world.library_config = world.library_config.clone().with_own_folders(own_folders);
    // More seeders: `GROUP` is taken first.
    let found = vec![
        Release {
            seeders: Some(9),
            ..release_from("fake", &format!("{}.1080p.WEB-DL-GROUP", holder.name()))
        },
        release_from("fake", &format!("{}.1080p.WEB-DL-OTHER", holder.name())),
    ];
    let indexers: Arc<Indexers> = Arc::new(move || {
        let indexer: Arc<dyn IndexerProtocol> = FakeFeed::finding(found.clone());
        BTreeMap::from([(IndexerId::new("fake"), indexer)])
    });
    let plugins = Plugins {
        indexers,
        profiles: common::profiles(serde_json::json!({"up": {
            "levels": [{ "resolution": "1080p" }, { "resolution": "720p" }],
            "choose_after": "0s",
        }})),
        processor: Some(Arc::new(bowerbird_files::process::Unpack)),
        container_reader: Arc::new(bowerbird_files::process::HeaderReader),
        placer: Arc::new(Failing {
            failure,
            media: world.path("media"),
        }),
        ..world.plugins()
    };
    let settings = EngineSettings {
        take_files_it_cannot_check: false,
        ..world.settings()
    };
    // The stall check reads the real clock, so the stall case waits out a short limit.
    let downloads = DownloadSettings {
        replace_not_started_after: "1s".parse().unwrap(),
        ..DownloadSettings::default()
    };
    let engine = Engine::new(
        Live::fixed(settings),
        Live::fixed(Default::default()),
        Live::fixed(downloads),
        Live::fixed(WantSettings::default()),
        Live::fixed(world.indexer_settings.clone()),
        world.store.clone(),
        world.bus.clone(),
        plugins,
        world.library_config.clone(),
        Default::default(),
        bowerbird_core::Mode::Active,
    );
    let (title, part) = match holder {
        Holder::Film => {
            let (want, part) = world
                .matched_film("Dune", 2021, "up", PartState::Available, None)
                .await;
            (want.title.id, part)
        }
        Holder::Episode => episode(&world).await,
    };
    let (row_part, path) = (part.clone(), holder.old_path());
    world
        .store
        .call(move |c| {
            common::hold(
                c,
                &row_part,
                "media",
                path,
                OLD.len() as u64,
                r#"{"source":"web_dl","resolution":"720p","modifier":null}"#,
            )
        })
        .await
        .unwrap();
    let old = world.path("media").join(holder.old_path());
    std::fs::create_dir_all(old.parent().unwrap()).unwrap();
    std::fs::write(&old, OLD).unwrap();
    Lib {
        world,
        engine,
        title,
        part,
        holder,
    }
}

/// Severance S01E01, aired, matched, `available`.
async fn episode(world: &World) -> (TitleId, PartId) {
    let bus = world.bus.clone();
    world
        .store
        .call(move |c| {
            let new = NewWant {
                kind: Kind::Show,
                name: "Severance".into(),
                year: Some(2022),
                ids: ExternalIds {
                    tvdb_id: Some(371_980),
                    ..ExternalIds::default()
                },
                scope: Scope::default(),
                profile_id: ProfileId::new("up"),
            };
            let want = want::add(c, &bus, new, "local")?;
            c.execute(
                "UPDATE want SET body = json_set(body, '$.matched_at', '2026-12-11T00:00:00Z')
                 WHERE id = ?1",
                [&want.id],
            )?;
            let numbering = FileNumbering::Numbered(PartNumber {
                season: 1,
                number: 1,
            });
            let part = want::show_part(c, &want.title.id, &numbering)?;
            want::set_part_state(c, &part, PartState::Available)?;
            c.execute(
                "UPDATE part SET body = json_set(body, '$.release_dates.air', '2022-02-18')
                 WHERE id = ?1",
                [&part],
            )?;
            Ok((want.title.id, part))
        })
        .await
        .unwrap()
}

impl Lib {
    fn old(&self) -> PathBuf {
        self.path("media").join(self.holder.old_path())
    }

    /// `relative` under `downloads/`, written.
    fn download(&self, relative: &str, bytes: &[u8]) -> DownloadFile {
        let path = self.path("downloads").join(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, bytes).unwrap();
        DownloadFile {
            path,
            bytes: bytes.len() as u64,
        }
    }

    /// Searches the Title for its upgrade and fails the first Download as `failure` says:
    /// the Job and its steps after.
    async fn fail(&self, failure: Failure) -> (Job, Vec<StepResult>) {
        let mut jobs = self.engine.search_title(self.title.clone()).await.unwrap();
        assert_eq!(jobs.len(), 1, "an upgrade starts");
        let job = jobs.remove(0);
        self.engine.tick().await.unwrap();
        let added = self.client.added();
        assert_eq!(added.len(), 1, "{added:#?}");
        assert!(added[0].name.ends_with("GROUP"), "{}", added[0].name);
        let id = ClientDownloadId::new("fake-1");
        let name = self.holder.name();
        match failure {
            Failure::Verify => {
                let sample = self.download(&format!("{name}/{name}.mkv"), SAMPLE);
                self.client.complete(&id, vec![sample]);
            }
            Failure::Processor => {
                let archive = self.download(&format!("{name}/{name}.zip"), b"not an archive");
                self.client.complete(&id, vec![archive]);
            }
            Failure::Stall => {
                self.client
                    .set_status(&id, DownloadState::Downloading, 0.0, Default::default());
                let deadline = std::time::Instant::now() + 20 * STALL_LIMIT;
                while self.client.added().len() == 1 {
                    assert!(std::time::Instant::now() < deadline, "never given up on");
                    self.engine.tick().await.unwrap();
                }
            }
            Failure::Full | Failure::ReadOnly => {
                let video = self.download(&format!("{name}/{name}.avi"), FILM);
                self.client.complete(&id, vec![video]);
            }
        }
        self.engine.tick().await.unwrap();
        self.world.job(&self.engine, &job).await
    }

    async fn state(&self) -> PartState {
        let part = self.part.clone();
        self.store
            .call(move |c| Ok(want::part(c, &part)?.state))
            .await
            .unwrap()
    }

    /// Every file under the Media path, relative to it.
    fn files(&self) -> Vec<String> {
        fn walk(root: &Path, dir: &Path, found: &mut Vec<String>) {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    walk(root, &path, found);
                } else {
                    let relative = path.strip_prefix(root).unwrap();
                    found.push(relative.to_string_lossy().into_owned());
                }
            }
        }
        let root = self.path("media");
        let mut found = Vec::new();
        walk(&root, &root, &mut found);
        found.sort();
        found
    }
}

#[tokio::test]
async fn a_failed_upgrade_keeps_the_held_file_whatever_fails() {
    for holder in [Holder::Film, Holder::Episode] {
        for failure in FAILURES {
            let case = format!("{holder:?} {failure:?}");
            let lib = lib(holder, failure).await;
            let (job, steps) = lib.fail(failure).await;
            let steps: Vec<String> = steps
                .iter()
                .map(|s| format!("{} {:?}: {}", s.step, s.outcome, s.reason))
                .collect();

            assert_eq!(read(&lib.old()), OLD, "{case}: {steps:#?}");
            assert_eq!(
                lib.live().await,
                [format!("media:{}", holder.old_path())],
                "{case}"
            );
            assert_eq!(
                lib.files(),
                [holder.old_path()],
                "{case}: left in the Media path"
            );
            assert_eq!(
                lib.state().await,
                PartState::Available,
                "{case}: {steps:#?}"
            );
            // The Release is to blame for the first three; the disk for the last two, where
            // the next Release would fail the same way.
            let (step, said) = match failure {
                Failure::Verify => ("refuse", "sample · runs"),
                Failure::Processor => ("refuse", "invalid Zip archive"),
                Failure::Stall => ("refuse", "did not start in"),
                Failure::Full => ("placer", "no storage space"),
                Failure::ReadOnly => ("placer", "read-only filesystem"),
            };
            assert!(
                steps
                    .iter()
                    .any(|s| s.starts_with(&format!("{step} Failed: ")) && s.contains(said)),
                "{case}: {steps:#?}"
            );

            lib.engine.tick().await.unwrap();
            let taken: Vec<String> = lib.client.added().into_iter().map(|r| r.name).collect();
            let mut expected = vec![format!("{}.1080p.WEB-DL-GROUP", holder.name())];
            match failure {
                // Not the refused Release again: the next.
                Failure::Verify | Failure::Processor | Failure::Stall => {
                    expected.push(format!("{}.1080p.WEB-DL-OTHER", holder.name()));
                }
                Failure::Full | Failure::ReadOnly => {
                    assert_eq!(job.state, JobState::Failed, "{case}: {steps:#?}");
                    // #1016: the file matched; only the Placer failed.
                    assert!(
                        !steps.iter().any(|s| s.starts_with("matcher Failed")),
                        "{case}: {steps:#?}"
                    );
                }
            }
            assert_eq!(taken, expected, "{case}: {steps:#?}");
            // The next Release, still downloading, has not touched the held file either.
            assert_eq!(read(&lib.old()), OLD, "{case}");
        }
    }
}
