//! The client against a real rTorrent of your own, off by default: how to run it is in
//! `tests/fixtures/rtorrent/README.md`. It makes trackerless torrents, so it talks to nobody
//! else as long as that rTorrent has DHT and PeX off.
#![allow(clippy::unwrap_used, reason = "test setup outside #[test] functions")]

mod made_torrent;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use bowerbird_core::ErrorKind;
use bowerbird_core::plugin::{
    ClientDownload, ClientDownloadId, ClientState, DownloadClient, DownloadState, FetchedLink,
    RemoveFiles, TorrentFile,
};
use bowerbird_core::words::UNAUTHORIZED;
use bowerbird_download_clients::rtorrent::{RTorrent, RTorrentSettings};
use bowerbird_http::HttpClient;
use serde_json::json;

use made_torrent::{also_on, bytes, release, torrent};

const DEADLINE: Duration = Duration::from_secs(20);

struct Live {
    url: String,
    username: String,
    password: String,
    /// rTorrent's download folder, as it sees it.
    folder: PathBuf,
    /// The same folder as this test sees it.
    here: PathBuf,
}

impl Live {
    fn from_env() -> Self {
        let var = |name: &str| {
            let name = format!("BOWERBIRD_LIVE_RTORRENT_{name}");
            std::env::var(&name).unwrap_or_else(|_| panic!("{name} is unset: see the README"))
        };
        Self {
            url: var("URL"),
            username: var("USERNAME"),
            password: var("PASSWORD"),
            folder: var("FOLDER").into(),
            here: var("FOLDER_HERE").into(),
        }
    }

    fn client(&self, category: &str, password: &str) -> (RTorrent, tempfile::TempDir) {
        let name = "rtorrent.password";
        let (dir, secrets) = bowerbird_secrets::testing::secrets_with(&[(name, password)]);
        let settings: RTorrentSettings = serde_json::from_value(json!({
            "url": self.url, "username": self.username, "password": name, "category": category,
            "path_mappings": [{"path_in_client": self.folder, "path_in_bowerbird": self.here}],
        }))
        .unwrap();
        let http = HttpClient::new().unwrap();
        let client = RTorrent::new(settings, http, secrets).unwrap().unwrap();
        (client, dir)
    }
}

async fn add(
    client: &RTorrent,
    torrent: &[u8],
    folder: &Path,
) -> Result<ClientDownloadId, ErrorKind> {
    let link = FetchedLink::Torrent(TorrentFile(torrent.to_vec()));
    let added = client.add(&release(), link, folder).await;
    added.map_err(|error| error.kind)
}

/// The Download once it is out of `Queued` (rTorrent checks the files first), or has
/// `state`.
async fn settled(client: &RTorrent, id: &ClientDownloadId, state: DownloadState) -> ClientDownload {
    let started = Instant::now();
    let mut tick = tokio::time::interval(Duration::from_millis(100));
    loop {
        tick.tick().await;
        let ids = std::slice::from_ref(id);
        let one = client.downloads(ids).await.unwrap().remove(0);
        if one.state == state || started.elapsed() > DEADLINE {
            return one;
        }
    }
}

/// Whether both the torrent and its file are gone.
async fn removed(client: &RTorrent, id: &ClientDownloadId, file: &Path) -> bool {
    let started = Instant::now();
    let mut tick = tokio::time::interval(Duration::from_millis(100));
    while started.elapsed() < DEADLINE {
        tick.tick().await;
        let files = client.files(id).await;
        if matches!(files, Err(e) if e.kind == ErrorKind::NotFound) && !file.exists() {
            return true;
        }
    }
    false
}

#[tokio::test]
#[ignore = "needs an rTorrent of your own: tests/fixtures/rtorrent/README.md"]
async fn the_client_reads_a_real_rtorrent() {
    let live = Live::from_env();
    let run = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let (client, _a) = live.client("bowerbird-live", &live.password);
    let (other, _b) = live.client("bowerbird-live-other", &live.password);
    client.default_folder().await.unwrap();

    // Data in place, in a folder of its own: complete only where its data is.
    let folder = live.here.join("own");
    std::fs::create_dir_all(&folder).unwrap();
    let name = format!("live-{run}-present.bin");
    let data = bytes(&name, 40_000);
    let file = folder.join(&name);
    std::fs::write(&file, &data).unwrap();
    let present = torrent(&name, &data, false);
    let id = add(&client, &present, &folder).await.unwrap();
    let one = settled(&client, &id, DownloadState::Completed).await;
    assert_eq!(one.state, DownloadState::Completed, "{one:?}");
    assert!((one.progress - 1.0).abs() < f32::EPSILON, "{one:?}");
    assert_eq!(one.figures.seconds_left, None, "{one:?}");
    assert_eq!(one.figures.bytes_done, Some(40_000), "{one:?}");
    let files = client.files(&id).await.unwrap();
    assert_eq!(files.save_path, folder);
    let paths: Vec<&Path> = files.files.iter().map(|f| f.path.as_path()).collect();
    assert_eq!(paths, [&file], "mapped to this side");

    let again = add(&client, &present, &folder).await;
    assert_eq!(again, Ok(id.clone()), "ours: claimed");
    let foreign = add(&other, &present, &folder).await;
    assert_eq!(foreign, Err(ErrorKind::Conflict));
    let error = other.remove(&id, RemoveFiles::Delete).await.unwrap_err();
    assert_eq!(error.kind, ErrorKind::Conflict, "{error:?}");

    // No data and no peer: it waits.
    let absent_name = format!("live-{run}-absent.bin");
    let absent = torrent(&absent_name, &bytes(&absent_name, 40_000), false);
    let absent_id = add(&client, &absent, &folder).await.unwrap();
    let one = settled(&client, &absent_id, DownloadState::Downloading).await;
    assert_eq!(one.state, DownloadState::Downloading, "{one:?}");
    assert!(one.progress.abs() < f32::EPSILON, "{one:?}");
    client.why_stuck(&absent_id).await.unwrap();

    let hybrid_name = format!("live-{run}-hybrid.bin");
    let hybrid_data = bytes(&hybrid_name, 12_000);
    let hybrid_file = folder.join(&hybrid_name);
    std::fs::write(&hybrid_file, &hybrid_data).unwrap();
    let hybrid = torrent(&hybrid_name, &hybrid_data, true);
    let hybrid_id = add(&client, &hybrid, &folder).await.unwrap();
    let one = settled(&client, &hybrid_id, DownloadState::Completed).await;
    assert_eq!(one.state, DownloadState::Completed, "{one:?}");

    // Another torrent over the same file.
    assert!(!client.shares_files(&hybrid_id).await.unwrap());
    let twin = torrent(&hybrid_name, &hybrid_data, false);
    let twin = add(&other, &twin, &folder).await.unwrap();
    assert!(client.shares_files(&hybrid_id).await.unwrap());
    other.remove(&twin, RemoveFiles::Keep).await.unwrap();

    let unreadable = add(&client, b"d4:infod6:pieces0:ee", &folder).await;
    let unreadable = client.downloads(&[unreadable.unwrap()]).await.unwrap();
    assert_eq!(unreadable, [], "never listed");

    let listed = client.list().await.unwrap();
    for wanted in [&id, &absent_id, &hybrid_id] {
        assert!(listed.iter().any(|one| one.client_download_id == *wanted));
    }
    assert_eq!(other.list().await.unwrap(), []);

    client.remove(&id, RemoveFiles::Keep).await.unwrap();
    client
        .remove(&absent_id, RemoveFiles::Delete)
        .await
        .unwrap();
    client
        .remove(&hybrid_id, RemoveFiles::Delete)
        .await
        .unwrap();
    assert!(removed(&client, &hybrid_id, &hybrid_file).await, "deleted");
    let gone = client.downloads(std::slice::from_ref(&id)).await.unwrap();
    assert_eq!(gone, [], "left out once gone");
    assert!(file.exists(), "kept its file");
    // Added again to its kept file, then removed with it.
    let id = add(&client, &present, &folder).await.unwrap();
    client.remove(&id, RemoveFiles::Delete).await.unwrap();
    assert!(removed(&client, &id, &file).await, "deleted");

    let (refused, _c) = live.client("bowerbird-live", "wrong");
    let error = refused.list().await.unwrap_err();
    assert_eq!(error.message, UNAUTHORIZED, "{error:?}");
    assert_eq!(error.client_state, Some(ClientState::Refused), "{error:?}");
}

/// The very same file seeds under both torrents; one a byte off stays stopped, and goes with the
/// file as it was.
#[tokio::test]
#[ignore = "needs an rTorrent of your own: tests/fixtures/rtorrent/README.md"]
async fn a_torrent_seeds_over_files_already_there_at_a_real_rtorrent() {
    let live = Live::from_env();
    let (client, _a) = live.client("bowerbird-live", &live.password);
    let name = format!("bowerbird-over-{}.bin", std::process::id());
    let data = bytes(&name, 40_000);
    let folder = live.here.join("own");
    std::fs::create_dir_all(&folder).unwrap();
    let file = folder.join(&name);
    std::fs::write(&file, &data).unwrap();
    let own = add(&client, &torrent(&name, &data, false), &folder)
        .await
        .unwrap();
    let _ = settled(&client, &own, DownloadState::Completed).await;

    let over = async |data: &[u8]| {
        let torrent = TorrentFile(also_on("away", &torrent(&name, data, false)));
        let id = client.add_over_files(&release(), &torrent, &folder).await;
        let id = id.unwrap();
        let checked = until(&client, &id, |one| {
            matches!(one.state, DownloadState::Completed | DownloadState::Paused)
                && one.progress > 0.0
        });
        (id.clone(), checked.await)
    };
    let (same, checked) = over(&data).await;
    assert!(checked.progress >= 1.0, "{checked:?}");
    client.start(&same).await.unwrap();
    let started = until(&client, &same, |one| one.state == DownloadState::Completed).await;
    assert_eq!(started.state, DownloadState::Completed, "{started:?}");
    client.remove(&same, RemoveFiles::Keep).await.unwrap();
    let gone = client.start(&same).await.unwrap_err();
    assert_eq!(gone.kind, ErrorKind::NotFound, "{gone:?}");

    let mut off = data.clone();
    off[39_999] ^= 1;
    let (short, checked) = over(&off).await;
    assert_eq!(checked.state, DownloadState::Paused, "{checked:?}");
    assert!(checked.progress < 1.0, "{checked:?}");
    client.remove(&short, RemoveFiles::Keep).await.unwrap();

    let held = client.downloads(std::slice::from_ref(&own)).await.unwrap();
    assert_eq!(held[0].state, DownloadState::Completed, "{held:?}");
    client.remove(&own, RemoveFiles::Delete).await.unwrap();
}

async fn until(
    client: &RTorrent,
    id: &ClientDownloadId,
    done: impl Fn(&ClientDownload) -> bool,
) -> ClientDownload {
    let started = Instant::now();
    let mut tick = tokio::time::interval(Duration::from_millis(100));
    loop {
        tick.tick().await;
        let one = client
            .downloads(std::slice::from_ref(id))
            .await
            .unwrap()
            .remove(0);
        if done(&one) || started.elapsed() > DEADLINE {
            return one;
        }
    }
}
