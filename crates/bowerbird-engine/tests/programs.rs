//! A torrent that holds a program, before and after its download, by
//! `security.refuse_programs.enabled`: with the real Unpack and Placer on a temp folder.
#![allow(clippy::unwrap_used, reason = "test helpers")]
#![allow(clippy::disallowed_methods, reason = "tests set up their own files")]

use crate::common;
use crate::zips::zip_of;

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use bowerbird_core::fake::{FakeFeed, torrent_of_files};
use bowerbird_core::plugin::{ClientDownloadId, DownloadFile};
use bowerbird_core::{PartState, Release};
use bowerbird_files::placer::FilePlacer;
use common::{DAY, Rig, Saving, World, hd};
use serde_json::json;

const SWITCH: &str = "security.refuse_programs.enabled";
const FILM: &[u8] = include_bytes!("fixtures/ffmpeg/film-1h52m-1920x800.avi");
const EXE: &[u8] = b"MZ";
const NAME: &str = "Dune.2021.1080p.BluRay.x264-SPARKS";
const OTHER: &str = "Dune.2021.1080p.BluRay.x264-OTHER";

/// Its files are of any size.
fn release(name: &str) -> Release {
    Release {
        bytes: None,
        ..common::release_from("fake", name)
    }
}

fn id(n: u32) -> ClientDownloadId {
    ClientDownloadId::new(format!("fake-{n}"))
}

struct Hunt {
    rig: Rig,
    feed: Arc<FakeFeed>,
    saving: Saving,
}

/// Trackers are unmanaged: by their rule no finished Download is ever removed.
fn hunt(refuses: bool) -> Hunt {
    let mut world = World::with_media_paths(|dir| vec![("media", dir.join("media"))]);
    world.storage.allow_unchecked_files = false;
    let feed = FakeFeed::finding(vec![release(NAME), release(OTHER)]);
    let mut rig = Rig::with(world, hd(), |plugins| {
        plugins.indexers = common::indexers(vec![("fake", feed.clone())]);
        plugins.processor = Some(Arc::new(bowerbird_files::process::Unpack));
        plugins.container_reader = Arc::new(bowerbird_files::process::HeaderReader);
        plugins.placer = Arc::new(FilePlacer);
    });
    let (engine, saving) = rig.saving_engine(rig.plugins.clone());
    rig.engine = engine;
    if !refuses {
        saving.save(SWITCH, json!(false));
    }
    Hunt { rig, feed, saving }
}

impl Hunt {
    /// The film's first Release is chosen, or picked, and sent if nothing refuses it.
    async fn ask(&self, film: &str, name: &str, picked: bool) {
        let wanted = self
            .rig
            .matched_film(film, 2021, "hd", PartState::Missing, None);
        let title_id = wanted.await.0.title.id;
        if picked {
            let input = json!({"title_id": title_id, "release_name": name});
            self.rig.call("title_set_pick", input).await;
        } else {
            self.rig.engine.search_title(title_id).await.unwrap();
        }
        self.rig.engine.tick().await.unwrap();
    }

    fn write(&self, folder: &str, files: &[(&str, &[u8])]) -> Vec<DownloadFile> {
        let written = files.iter().map(|(name, bytes)| {
            let path = self.rig.path(folder).join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, bytes).unwrap();
            DownloadFile {
                path,
                bytes: bytes.len() as u64,
            }
        });
        written.collect()
    }

    /// The Download completes with these files, and the worker goes on.
    async fn complete(&self, n: u32, files: Vec<DownloadFile>) {
        self.rig.client.complete(&id(n), files);
        self.rig.tick().await;
    }

    /// Every file below `folder`, with its bytes.
    fn tree(&self, folder: &str) -> BTreeMap<String, Vec<u8>> {
        fn walk(root: &Path, dir: &Path, found: &mut BTreeMap<String, Vec<u8>>) {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    walk(root, &path, found);
                } else {
                    let name = path.strip_prefix(root).unwrap().to_str().unwrap();
                    found.insert(name.to_owned(), std::fs::read(&path).unwrap());
                }
            }
        }
        let root = self.rig.path(folder);
        let mut found = BTreeMap::new();
        walk(&root, &root, &mut found);
        found
    }

    async fn refused(&self) -> Vec<(String, String)> {
        let read = |c: &mut rusqlite::Connection| {
            let mut statement = c.prepare(
                "SELECT json_extract(payload, '$.release_name'), json_extract(payload, '$.cause')
                 FROM event WHERE name = 'title.refused' ORDER BY rowid",
            )?;
            let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
            Ok(rows.collect::<Result<_, _>>()?)
        };
        self.rig.store.call(read).await.unwrap()
    }
}

/// What becomes of the first Release.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Becomes {
    /// Refused for this cause, and never sent.
    NotSent(&'static str),
    /// Refused after the download, and gone from the client with its files.
    Removed,
    /// Refused after the download, for this cause, and left to its Tracker's rule.
    Kept(&'static str),
    /// The film is placed, and nothing else.
    Placed,
}

/// The same for a person's pick, which only has no other Release taken in its place.
#[tokio::test]
async fn a_program_refuses_a_torrent_only_while_the_switch_is_on() {
    use Becomes::{Kept, NotSent, Placed, Removed};
    let only = zip_of(&[("setup.exe", EXE), ("read me.txt", b"run it")]);
    let both = zip_of(&[("sparks-dune.avi", FILM), ("setup.exe", EXE)]);
    let film: (&str, &[u8]) = ("sparks-dune.avi", FILM);
    let exe: (&str, &[u8]) = ("setup.exe", EXE);
    let magnet = false;
    for (case, listed, files, on, off) in [
        (
            "listed",
            true,
            vec![film, exe],
            NotSent("holds_program"),
            Placed,
        ),
        (
            "only it, listed",
            true,
            vec![exe],
            NotSent("holds_program"),
            NotSent("not_media"),
        ),
        ("a magnet's", magnet, vec![film, exe], Removed, Placed),
        (
            "a zip of only it",
            true,
            vec![("a.zip", &only[..])],
            Removed,
            Kept("no_video"),
        ),
        (
            "a zip with the film",
            true,
            vec![("a.zip", &both[..])],
            Removed,
            Placed,
        ),
    ] {
        for (picked, refuses) in [(false, true), (true, true), (false, false), (true, false)] {
            let becomes = if refuses { on } else { off };
            let case = format!("{case}, picked {picked}, on {refuses}");
            let h = hunt(refuses);
            if listed {
                let torrent = torrent_of_files(NAME, &files, 16_384);
                let mut torrents = h.feed.torrents.lock().unwrap();
                torrents.insert(NAME.to_owned(), torrent);
            }
            h.ask("Dune", NAME, picked).await;
            if matches!(becomes, NotSent(_)) {
                h.rig.tick().await;
            } else {
                assert_eq!(h.rig.taken(), [NAME], "{case}: sent");
                h.complete(1, h.write(&format!("downloads/{NAME}"), &files))
                    .await;
            }

            let cause = match becomes {
                NotSent(cause) | Kept(cause) => Some(cause),
                Removed => Some("holds_program"),
                Placed => None,
            };
            let cause = cause.map(|cause| (NAME.to_owned(), cause.to_owned()));
            assert_eq!(h.refused().await, Vec::from_iter(cause), "{case}");
            let removed = if becomes == Removed {
                vec![id(1)]
            } else {
                vec![]
            };
            assert_eq!(h.rig.client.removed(), removed, "{case}");
            assert_eq!(h.rig.client.kept_files(), [], "{case}: with its files");
            let taken: &[&str] = match (becomes, picked) {
                (NotSent(_), true) => &[],
                (NotSent(_), false) => &[OTHER],
                (Placed, _) | (_, true) => &[NAME],
                (_, false) => &[NAME, OTHER],
            };
            assert_eq!(h.rig.taken(), taken, "{case}");
            let placed: Vec<Vec<u8>> = h.tree("media").into_values().collect();
            let film = (becomes == Placed).then(|| FILM.to_vec());
            assert_eq!(placed.len(), usize::from(film.is_some()), "{case}");
            assert_eq!(placed, Vec::from_iter(film), "{case}: never the program");
        }
    }
}

/// It can hold programs, and it can be the film.
#[tokio::test]
async fn a_disc_image_is_a_program_until_unchecked_files_are_allowed() {
    let zipped = zip_of(&[("dune.iso", FILM)]);
    for (case, listed) in [
        (
            "beside a film",
            [("sparks-dune.avi", FILM), ("extra.iso", EXE)],
        ),
        (
            "in a zip",
            [("a.zip", &zipped[..]), ("read me.txt", b"about")],
        ),
    ] {
        for allowed in [false, true] {
            let h = hunt(true);
            (h.saving).save("storage.allow_unchecked_files", json!(allowed));
            let torrent = torrent_of_files(NAME, &listed, 16_384);
            h.feed
                .torrents
                .lock()
                .unwrap()
                .insert(NAME.to_owned(), torrent);
            h.ask("Dune", NAME, true).await;
            if h.rig.taken() == [NAME] {
                let files = h.write(&format!("downloads/{NAME}"), &listed);
                h.complete(1, files).await;
            }
            let causes: Vec<_> = (h.refused().await.into_iter())
                .map(|(_, cause)| cause)
                .collect();
            let refused: &[&str] = if allowed { &[] } else { &["holds_program"] };
            assert_eq!(causes, refused, "{case}, allowed: {allowed}");
        }
    }
}

/// Turned on after a film was placed from a zip with a program: that Download seeds on and the
/// Library keeps every file. The next Download with one goes, and it alone.
#[tokio::test]
async fn only_the_refused_download_is_removed() {
    let h = hunt(false);
    let heron = "Heron.2021.1080p.BluRay.x264-SPARKS";
    h.feed.find(vec![release(heron), release(NAME)]);
    let both = zip_of(&[("sparks-heron.avi", FILM), ("setup.exe", EXE)]);
    h.ask("Heron", heron, false).await;
    h.complete(
        1,
        h.write(&format!("downloads/{heron}"), &[("a.zip", &both)]),
    )
    .await;
    let library = h.tree("media");
    assert_eq!(library.len(), 1, "{:?}", library.keys());

    h.saving.save(SWITCH, json!(true));
    h.ask("Dune", NAME, false).await;
    assert_eq!(h.rig.taken(), [heron, NAME]);
    let only = zip_of(&[("setup.exe", EXE)]);
    h.complete(
        2,
        h.write(&format!("downloads/{NAME}"), &[("a.zip", &only)]),
    )
    .await;
    h.rig
        .engine
        .tick_at(common::now() + 30 * DAY)
        .await
        .unwrap();
    assert_eq!(h.rig.client.removed(), [id(2)]);
    assert_eq!(h.rig.client.kept_files(), [], "with its files");
    assert_eq!(h.tree("media"), library);
}

/// A Download saved inside a Media path, by a save path set wrong: no file there is deleted.
#[tokio::test]
async fn a_program_in_a_media_path_is_never_deleted() {
    let zip = zip_of(&[("setup.exe", EXE)]);
    for (file, bytes, removed) in [("setup.exe", EXE, true), ("a.zip", &zip[..], false)] {
        let h = hunt(true);
        h.ask("Dune", NAME, true).await;
        let films: [(&str, &[u8]); 2] = [(file, bytes), ("held.avi", FILM)];
        let files = h.write("media/incoming", &films);
        let before = h.tree("media");
        h.complete(1, files).await;
        let gone = if removed { vec![id(1)] } else { vec![] };
        assert_eq!(h.rig.client.removed(), gone, "{file}");
        assert_eq!(h.rig.client.kept_files(), gone, "{file}");
        assert_eq!(h.tree("media"), before, "{file}");
    }
}
