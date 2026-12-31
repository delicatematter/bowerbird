//! Each Download is saved in a folder of its own, named by its info hash.
#![allow(clippy::unwrap_used, reason = "tests")]
#![allow(clippy::disallowed_methods, reason = "tests set up their own files")]

use crate::common;
use crate::zips::zip_of;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use bowerbird_core::fake::{FakeFeed, torrent_of, torrent_of_files};
use bowerbird_core::plugin::{ClientDownloadId, DownloadFile, TorrentFile};
use bowerbird_core::{ErrorKind, InfoHash, OperationError, PartState, Release, TorrentHashes};
use bowerbird_files::placer::FilePlacer;
use common::{Rig, World, hd};

const FILM: &[u8] = include_bytes!("fixtures/ffmpeg/film-1h52m-1920x800.avi");
const HERON: &str = "Heron.2021.1080p.BluRay.x264-SPARKS";
const DUNE: &str = "Dune.2021.1080p.BluRay.x264-OTHER";
const HOUR: i64 = 3_600;

struct Owned {
    rig: Rig,
    feed: Arc<FakeFeed>,
}

/// Its files are of any size.
fn release(name: &str) -> Release {
    Release {
        bytes: None,
        ..common::release_from("fake", name)
    }
}

fn id(n: usize) -> ClientDownloadId {
    ClientDownloadId::new(format!("fake-{n}"))
}

fn hash_of(torrent: &TorrentFile) -> InfoHash {
    TorrentHashes::of(&torrent.0).unwrap().best().clone()
}

fn owned() -> Owned {
    let mut world = World::with_media_paths(|dir| vec![("media", dir.join("media"))]);
    world.storage.allow_unchecked_files = false;
    let feed = FakeFeed::finding(vec![release(HERON), release(DUNE)]);
    let mut rig = Rig::with(world, hd(), |plugins| {
        plugins.indexers = common::indexers(vec![("fake", feed.clone())]);
        plugins.processor = Some(Arc::new(bowerbird_files::process::Unpack));
        plugins.container_reader = Arc::new(bowerbird_files::process::HeaderReader);
        plugins.placer = Arc::new(FilePlacer);
    });
    rig.engine = rig.saving_engine(rig.plugins.clone()).0;
    Owned { rig, feed }
}

impl Owned {
    async fn ask(&self, film: &str, name: &str, torrent: &TorrentFile) {
        (self.feed.torrents.lock().unwrap()).insert(name.to_owned(), torrent.clone());
        let wanted = (self.rig).matched_film(film, 2021, "hd", PartState::Missing, None);
        let title_id = wanted.await.0.title.id;
        self.rig.engine.search_title(title_id).await.unwrap();
        self.rig.engine.tick().await.unwrap();
    }

    /// The client writes the files of its Download `n` where it was told to, over any there, and
    /// says it has them.
    async fn downloaded(&self, n: usize, files: &[(&str, &[u8])]) -> PathBuf {
        let folder = self.rig.client.added_to()[n - 1].clone();
        let files = files.iter().map(|(name, bytes)| {
            let path = folder.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            // In place: a hard link in the Library is then written too.
            let mut file = fs::File::options();
            let mut file = (file.write(true).create(true).truncate(false))
                .open(&path)
                .unwrap();
            std::io::Write::write_all(&mut file, bytes).unwrap();
            file.set_len(bytes.len() as u64).unwrap();
            DownloadFile {
                path,
                bytes: bytes.len() as u64,
            }
        });
        self.rig.client.complete(&id(n), files.collect());
        self.rig.client.set_save_path(&id(n), folder.clone());
        self.rig.tick().await;
        folder
    }

    fn library(&self) -> Vec<Vec<u8>> {
        fn walk(dir: &Path, found: &mut Vec<Vec<u8>>) {
            for entry in fs::read_dir(dir).into_iter().flatten() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    walk(&path, found);
                } else {
                    found.push(fs::read(path).unwrap());
                }
            }
        }
        let mut found = Vec::new();
        walk(&self.rig.path("media"), &mut found);
        found
    }
}

/// The second torrent names the very files of the first, whose Library file is a hard link.
#[tokio::test]
async fn two_downloads_that_name_the_same_file_never_write_one() {
    let other = [FILM, &[7; 1000]].concat();
    let junk = vec![0xAA; 5000];
    let in_folder = |bytes: &[u8]| torrent_of_files(HERON, &[("film.avi", bytes)], 16_384);
    let nested = format!("{HERON}/film.avi");
    for (case, name, first, second, bytes) in [
        (
            "a folder",
            &nested[..],
            in_folder(FILM),
            in_folder(&junk),
            &junk,
        ),
        (
            "one file",
            "movie.avi",
            torrent_of("movie.avi", FILM),
            torrent_of("movie.avi", &other),
            &other,
        ),
    ] {
        let o = owned();
        o.ask("Heron", HERON, &first).await;
        o.downloaded(1, &[(name, FILM)]).await;
        assert_eq!(o.library(), [FILM], "{case}: Heron is placed");
        o.ask("Dune", DUNE, &second).await;
        o.downloaded(2, &[(name, bytes)]).await;
        let library = o.library();
        assert!(library.iter().any(|film| film == FILM), "{case}: as before");
        let at = |torrent| (o.rig.path("downloads")).join(String::from(hash_of(torrent)));
        assert_eq!(o.rig.client.added_to(), [at(&first), at(&second)], "{case}");
    }
}

/// A Download refused for its program is removed with its files. The client deletes them a moment
/// after it answers.
#[tokio::test]
async fn a_removed_downloads_own_folder_goes_once_it_is_empty() {
    let zip = zip_of(&[("setup.exe", b"MZ")]);
    let files: [(&str, &[u8]); 2] = [("Mine/holiday.avi", FILM), ("Mine/a.zip", &zip)];
    let torrent = torrent_of_files("Mine", &[("holiday.avi", FILM), ("a.zip", &zip)], 16_384);
    for (case, theirs, late) in [
        ("empty", false, 0),
        ("deleted late", false, 1),
        ("a file of a person in it", true, 0),
    ] {
        let o = owned();
        // By the same names, outside any Download's folder.
        let persons = o.rig.path("downloads/Mine/holiday.avi");
        fs::create_dir_all(persons.parent().unwrap()).unwrap();
        fs::write(&persons, b"of a person").unwrap();
        o.ask("Dune", DUNE, &torrent).await;
        let folder = o.downloaded(1, &files).await;
        assert_eq!(o.rig.client.removed(), [id(1)], "{case}");
        assert_eq!(o.rig.client.kept_files(), [], "{case}: with its files");
        for _ in 0..late {
            o.rig.tick().await;
        }
        assert!(
            folder.join("Mine/a.zip").exists(),
            "{case}: nothing but empty folders"
        );
        fs::remove_dir_all(folder.join("Mine")).unwrap();
        if theirs {
            fs::write(folder.join("notes.txt"), b"of a person").unwrap();
        }
        o.rig.tick().await;
        assert_eq!(folder.exists(), theirs, "{case}");
        assert_eq!(fs::read(&persons).unwrap(), b"of a person", "{case}");
    }
}

/// A person removes a Download with its files in the client itself.
#[tokio::test]
async fn a_download_removed_in_the_client_by_hand_leaves_no_empty_folder() {
    let torrent = torrent_of("movie.avi", FILM);
    for (case, placed, theirs) in [
        ("still downloading", false, false),
        ("placed and seeding", true, false),
        ("a file of a person in it", true, true),
    ] {
        let o = owned();
        o.rig.client.go_by_hash();
        o.ask("Dune", DUNE, &torrent).await;
        let id = ClientDownloadId::from(hash_of(&torrent));
        let folder = o.rig.client.added_to()[0].clone();
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join("movie.avi");
        fs::write(&path, FILM).unwrap();
        if placed {
            let file = DownloadFile {
                path: path.clone(),
                bytes: FILM.len() as u64,
            };
            o.rig.client.complete(&id, vec![file]);
            o.rig.client.set_save_path(&id, folder.clone());
        }
        o.rig.tick().await;
        assert_eq!(o.library().len(), usize::from(placed), "{case}");
        assert!(folder.exists(), "{case}: still in the client");

        o.rig.client.forget(&id);
        fs::remove_file(&path).unwrap();
        if theirs {
            fs::write(folder.join("notes.txt"), b"of a person").unwrap();
        }
        o.rig.tick().await;
        assert_eq!(folder.exists(), theirs, "{case}");
        assert_eq!(o.rig.client.removed(), [], "{case}: not by Bowerbird");
        assert_eq!(
            o.library().len(),
            usize::from(placed),
            "{case}: the film stays"
        );
    }
}

/// An add the client turned down can leave the folder. One of a later add stays, empty as it is.
#[tokio::test]
async fn a_folder_is_left_by_a_failed_add_and_taken_again_by_the_next() {
    let o = owned();
    let torrent = torrent_of("movie.avi", FILM);
    let error = OperationError::new(ErrorKind::Unavailable, "no");
    let begun = o
        .rig
        .path("downloads")
        .join(String::from(hash_of(&torrent)));
    fs::create_dir_all(&begun).unwrap();
    o.rig.client.fail_adds(Some(error.clone()));
    o.ask("Dune", DUNE, &torrent).await;
    assert!(!begun.exists(), "left empty");

    // Not empty, so it is still looked at when the next add takes it.
    fs::create_dir_all(&begun).unwrap();
    fs::write(begun.join("part"), b"").unwrap();
    o.rig.engine.tick_at(common::now() + HOUR).await.unwrap();
    assert_eq!(o.rig.client.added_to().len(), 2, "tried again");
    o.rig.client.fail_adds(None);
    o.rig
        .engine
        .tick_at(common::now() + 2 * HOUR)
        .await
        .unwrap();
    assert_eq!(o.rig.client.added_to(), vec![begun.clone(); 3]);
    fs::remove_file(begun.join("part")).unwrap();
    o.rig.tick().await;
    assert!(begun.exists(), "the client saves into it");
}

/// Added by a build that saved every Download in the download folder itself: found where the
/// client says it is, placed from there, and that folder stays when it is removed.
#[tokio::test]
async fn a_download_an_older_build_added_is_placed_from_where_it_is() {
    let zip = zip_of(&[("setup.exe", b"MZ")]);
    for refused in [false, true] {
        let o = owned();
        let torrent = torrent_of("movie.avi", FILM);
        o.ask("Dune", DUNE, &torrent).await;
        let flat = o.rig.path("downloads");
        fs::create_dir_all(&flat).unwrap();
        let (name, bytes) = if refused {
            ("a.zip", &zip[..])
        } else {
            ("movie.avi", FILM)
        };
        let path = flat.join(name);
        fs::write(&path, bytes).unwrap();
        let file = DownloadFile {
            path: path.clone(),
            bytes: bytes.len() as u64,
        };
        o.rig.client.complete(&id(1), vec![file]);
        o.rig.client.set_save_path(&id(1), flat.clone());
        o.rig.tick().await;
        if refused {
            assert_eq!(o.rig.client.removed(), [id(1)]);
            fs::remove_file(&path).unwrap();
            o.rig.tick().await;
            assert!(flat.exists());
        } else {
            assert_eq!(o.library(), [FILM]);
        }
    }
}
