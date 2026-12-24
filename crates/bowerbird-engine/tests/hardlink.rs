//! Whether downloads can be hard linked: setup's check, and the one Warning a refused link
//! raises. The refusal is given: CI runs as root, which links any file.
#![allow(clippy::unwrap_used, reason = "tests")]

use crate::common;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::{JobId, LibraryId};
use bowerbird_core::plugin::{
    ClientDownloadId, DestinationPath, DownloadFile, LinkRefusal, LinkTried, Placed,
    PlacementMethod, Placer, Retire, SourcePath, StorageProbe,
};
use bowerbird_core::{Library, Mode, OperationError, PartState, WarningKind};
use bowerbird_files::placer::FilePlacer;
use bowerbird_library::LibraryConfig;
use common::{Rig, World, hd, release_from};
use futures::FutureExt as _;
use futures::future::BoxFuture;
use serde_json::json;

/// The real Placer, except that the kernel refuses every hard link while `refuses`, and one to
/// a file of the client's while `guards`.
#[derive(Default)]
struct Refusing {
    refuses: AtomicBool,
    guards: AtomicBool,
    tries: AtomicUsize,
}

impl Placer for Refusing {
    fn place(
        &self,
        source: SourcePath,
        destination: DestinationPath,
        job: &JobId,
        _: &[PlacementMethod],
        retire: Option<Retire>,
    ) -> BoxFuture<'_, Result<Placed, OperationError>> {
        let refused = self.refuses.load(Ordering::SeqCst);
        let method = match refused {
            true => PlacementMethod::Copy,
            false => PlacementMethod::Hardlink,
        };
        let job = job.clone();
        async move {
            let placed = FilePlacer.place(source, destination, &job, &[method], retire);
            Ok(Placed {
                copied_because: refused.then_some(LinkRefusal::Mount),
                ..placed.await?
            })
        }
        .boxed()
    }

    fn probe(&self, dir: PathBuf) -> BoxFuture<'_, Result<StorageProbe, OperationError>> {
        FilePlacer.probe(dir)
    }

    fn try_hardlink(
        &self,
        from: &Path,
        dir: &Path,
        methods: &[PlacementMethod],
    ) -> std::io::Result<LinkTried> {
        self.tries.fetch_add(1, Ordering::SeqCst);
        if self.refuses.load(Ordering::SeqCst) {
            return Ok(LinkTried::Refused(LinkRefusal::Mount));
        }
        if self.guards.load(Ordering::SeqCst) && from.is_file() {
            return Ok(LinkTried::Refused(LinkRefusal::Owner));
        }
        FilePlacer.try_hardlink(from, dir, methods)
    }
}

const FILMS: [(&str, u16); 6] = [
    ("Dune", 2021),
    ("Heat", 1995),
    ("Arrival", 2016),
    ("Alien", 1979),
    ("Tenet", 2020),
    ("Sicario", 2015),
];

fn file_of(name: &str, year: u16) -> String {
    format!("{name}.{year}.1080p.WEB-DL-GROUP")
}

fn rig(world: World, placer: &Arc<Refusing>) -> Rig {
    let releases = (FILMS.iter())
        .map(|(name, year)| release_from("tracker", &file_of(name, *year)))
        .collect();
    let tracker = FakeFeed::finding(releases);
    Rig::with(world, hd(), |plugins| {
        plugins.indexers = common::indexers(vec![("tracker", tracker)]);
        plugins.placer = placer.clone();
    })
}

/// Sends the film at `at` in [`FILMS`] to the client and finishes it there.
async fn downloaded(rig: &Rig, at: usize) {
    let (name, year) = FILMS[at];
    let (want, _) = rig
        .matched_film(name, year, "hd", PartState::Missing, None)
        .await;
    rig.engine.search(want.id.clone()).await.unwrap();
    rig.engine.tick().await.unwrap();
    finished(rig, at);
}

/// Finishes the client's Download of the film at `at`.
fn finished(rig: &Rig, at: usize) {
    let (name, year) = FILMS[at];
    let path = rig.path(format!("downloads/{}.mkv", file_of(name, year)));
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, b"the film").unwrap();
    let id = ClientDownloadId::new(format!("fake-{}", at + 1));
    rig.client
        .complete(&id, vec![DownloadFile { path, bytes: 8 }]);
}

#[tokio::test]
async fn the_hardlink_check_claims_only_what_it_tried() {
    let placer = Arc::new(Refusing::default());
    let rig = rig(World::new(), &placer);
    let films = rig.path("films");
    let state = async || {
        let input = json!({"path": films, "media_path_id": "films", "hardlink": true});
        rig.call("media_path_check", input).await["hardlink"]["state"].clone()
    };
    let nothing = "no folder to write in, and no finished download";
    assert_eq!(state().await, "not_checked", "{nothing}");
    let saves_in = rig.path("client");
    rig.client.set_save_path(saves_in.clone());
    assert_eq!(state().await, "not_checked", "the folder is not seen here");
    std::fs::create_dir_all(&saves_in).unwrap();
    assert_eq!(state().await, "works", "a trial file");
    for folder in [&films, &saves_in] {
        let left = std::fs::read_dir(folder).unwrap().count();
        assert_eq!(left, 0, "the trial file and its link are removed");
    }
    downloaded(&rig, 0).await;
    assert_eq!(state().await, "works", "and a finished download");
    placer.guards.store(true, Ordering::SeqCst);
    assert_eq!(state().await, "refused", "the client's file is another's");
    placer.guards.store(false, Ordering::SeqCst);
    rig.client.set_save_path(rig.path("not seen"));
    assert_eq!(state().await, "works", "a finished download alone");
    placer.refuses.store(true, Ordering::SeqCst);
    assert_eq!(state().await, "refused");
    let unasked = rig
        .call(
            "media_path_check",
            json!({"path": films, "media_path_id": "films"}),
        )
        .await;
    assert_eq!(unasked.get("hardlink"), None);
}

/// Shadow writes nothing into a Media path, except for setup's check.
#[tokio::test]
async fn in_shadow_a_hardlink_is_tried_only_during_setup() {
    let placer = Arc::new(Refusing::default());
    let mut world = World::new();
    world.mode = Mode::Shadow;
    let rig = rig(world, &placer);
    let saves_in = rig.path("downloads");
    std::fs::create_dir_all(&saves_in).unwrap();
    rig.client.set_save_path(saves_in);
    let films = rig.path("films");
    for (step, sql, state, tries) in [
        ("never in setup", "", "not_checked", 0),
        (
            "in setup",
            "INSERT INTO onboarding_begun (id) VALUES (1)",
            "works",
            1,
        ),
        (
            "setup ended",
            "INSERT INTO onboarding_skipped (id) VALUES (1)",
            "not_checked",
            1,
        ),
    ] {
        rig.store
            .call(move |c| Ok(c.execute_batch(sql)?))
            .await
            .unwrap();
        let input = json!({"path": films, "media_path_id": "films", "hardlink": true});
        let checked = rig.call("media_path_check", input).await;
        assert_eq!(checked["hardlink"]["state"], state, "{step}: {checked}");
        assert_eq!(placer.tries.load(Ordering::SeqCst), tries, "{step}");
        assert_eq!(std::fs::read_dir(&films).unwrap().count(), 0, "{step}");
    }
}

/// One Warning however many files are copied; a link that works closes it; a dismissed one never
/// comes back.
#[tokio::test]
async fn a_refused_hardlink_warns_once_and_never_again_once_dismissed() {
    let placer = Arc::new(Refusing::default());
    let rig = rig(World::new(), &placer);
    let placed = async |at: usize, refused: bool| {
        placer.refuses.store(refused, Ordering::SeqCst);
        downloaded(&rig, at).await;
        rig.engine.tick().await.unwrap();
        assert_eq!(rig.live().await.len(), at + 1, "placed");
        rig.open_warnings(WarningKind::HardlinkRefused).await
    };
    let first = placed(0, true).await;
    assert_eq!(first.len(), 1, "the first copy");
    let second = placed(1, true).await;
    assert_eq!(second.len(), 1, "the second copy");
    assert_eq!(second[0].id, first[0].id);
    assert_eq!(placed(2, false).await, [], "a link worked");

    let again = placed(3, true).await;
    let id = again[0].id.clone();
    rig.call("warning_dismiss", json!({"warning_id": id})).await;
    for (at, refused, case) in [(4, false, "a link worked"), (5, true, "copied again")] {
        let open = placed(at, refused).await;
        assert_eq!(open.len(), 1, "{case}");
        assert_eq!(open[0].id, id, "{case}");
        assert!(open[0].dismissed.is_some(), "{case}");
    }
}

/// `films`, the default, names no download folder; `kids` and `vault` have their own.
fn own_folders() -> World {
    let mut world = World::with_media_paths(|dir| {
        (["films", "kids", "vault"].into_iter())
            .map(|id| (id, dir.join(id)))
            .collect()
    });
    let library: Library = serde_json::from_value(json!({
        "media_paths": [
            {"id": "kids", "path": world.path("kids"), "download_folder": world.path("on-kids"),
             "placement": [{"kind": "film", "tags": ["kids"]}]},
            {"id": "films", "path": world.path("films"), "download_folder": "", "placement": []},
            {"id": "vault", "path": world.path("vault"), "download_folder": world.path("on-vault"),
             "placement": []},
        ],
        "default_for_films": "films",
        "default_for_shows": "films",
    }))
    .unwrap();
    let libraries = Arc::new(BTreeMap::from([(LibraryId::new(Library::ID), library)]));
    world.library_config = LibraryConfig::new(tokio::sync::watch::channel(libraries).1);
    world
}

/// The folder follows the Media path the file will be placed in, however that is chosen.
#[tokio::test]
async fn a_download_is_saved_in_the_folder_of_its_titles_media_path() {
    let rig = rig(own_folders(), &Arc::default());
    for (at, (case, set, folder)) in [
        ("the default, with none of its own", json!({}), None),
        (
            "a rule",
            json!({"tags": {"kids": "classifier"}}),
            Some("on-kids"),
        ),
        (
            "a pick",
            json!({"picked_media_path_id": "vault"}),
            Some("on-vault"),
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let (name, year) = FILMS[at];
        let (want, _) = rig
            .matched_film(name, year, "hd", PartState::Missing, None)
            .await;
        let title_id = want.title.id.clone();
        rig.store
            .call(move |c| {
                let sql = "UPDATE title SET body = json_patch(body, ?2) WHERE id = ?1";
                Ok(c.execute(sql, (&title_id, set.to_string()))?)
            })
            .await
            .unwrap();
        rig.engine.search(want.id.clone()).await.unwrap();
        rig.engine.tick().await.unwrap();
        let folder = folder.map(|folder| rig.path(folder));
        assert_eq!(rig.client.added_to().get(at), Some(&folder), "{case}");
    }
}

/// The hardlink check tries the Media path's own download folder, not the client's save path; the
/// folder check of one says whether it is seen here and what it overlaps.
#[tokio::test]
async fn a_download_folder_is_the_one_that_is_checked() {
    let rig = rig(own_folders(), &Arc::default());
    let saves_in = rig.path("client");
    std::fs::create_dir_all(&saves_in).unwrap();
    rig.client.set_save_path(saves_in);
    let own = rig.path("on-kids");
    let linked = async |id: &str| {
        let input = json!({"path": rig.path(id), "media_path_id": id, "hardlink": true});
        rig.call("media_path_check", input).await["hardlink"]["state"].clone()
    };
    let checked = async |path: &Path| {
        let checked = rig.call("media_path_check", json!({"path": path, "downloads": true}));
        let checked = checked.await;
        (checked["folder"] == true, checked["overlaps"].is_string())
    };
    assert_eq!(linked("films").await, "works", "the client's save path");
    assert_eq!(linked("kids").await, "not_checked", "its own is not there");
    assert_eq!(checked(&own).await, (false, false), "not there");
    std::fs::create_dir_all(&own).unwrap();
    assert_eq!(linked("kids").await, "works");
    assert_eq!(checked(&own).await, (true, false), "there");
    assert_eq!(
        checked(&rig.path("films")).await,
        (true, true),
        "a Media path"
    );
}
