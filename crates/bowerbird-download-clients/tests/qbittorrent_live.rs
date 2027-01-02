//! The client against a real qBittorrent of your own, off by default: how to run it is in
//! `tests/fixtures/qbittorrent/README.md`. It makes trackerless torrents, so it talks to nobody else
//! as long as that qBittorrent has DHT, PeX and LSD off.
#![allow(clippy::unwrap_used, reason = "test setup outside #[test] functions")]

mod made_torrent;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use bowerbird_core::ErrorKind;
use bowerbird_core::plugin::{
    ClientDownload, ClientDownloadId, DownloadClient, DownloadState, FetchedLink, RemoveFiles,
    TorrentFile,
};
use bowerbird_core::words::UNAUTHORIZED;
use bowerbird_download_clients::qbittorrent::{Qbittorrent, QbittorrentSettings};
use bowerbird_http::HttpClient;
use serde_json::json;

use made_torrent::{PIECE, also_on, bytes, release, torrent};

const DEADLINE: Duration = Duration::from_secs(20);

struct Live {
    url: String,
    password: String,
    /// qBittorrent's save path, as it sees it.
    save_path: PathBuf,
    /// The same folder as this test sees it.
    here: PathBuf,
}

impl Live {
    fn from_env() -> Self {
        let var = |name: &str| {
            std::env::var(name).unwrap_or_else(|_| panic!("{name} is unset: see the README"))
        };
        Self {
            url: var("BOWERBIRD_LIVE_QBITTORRENT_URL"),
            password: var("BOWERBIRD_LIVE_QBITTORRENT_PASSWORD"),
            save_path: var("BOWERBIRD_LIVE_QBITTORRENT_SAVE_PATH").into(),
            here: var("BOWERBIRD_LIVE_QBITTORRENT_SAVE_PATH_HERE").into(),
        }
    }

    fn client(&self, category: &str, password: &str) -> (Qbittorrent, tempfile::TempDir) {
        let sign_in = json!({"username": "admin", "password": "qbittorrent.password"});
        self.client_as(category, sign_in, ("qbittorrent.password", password))
    }

    /// Signs in by `settings` and the Secret they name.
    fn client_as(
        &self,
        category: &str,
        mut settings: serde_json::Value,
        secret: (&str, &str),
    ) -> (Qbittorrent, tempfile::TempDir) {
        let (dir, secrets) = bowerbird_secrets::testing::secrets_with(&[secret]);
        settings["url"] = json!(self.url);
        settings["category"] = json!(category);
        settings["path_mappings"] =
            json!([{"path_in_client": self.save_path, "path_in_bowerbird": self.here}]);
        let settings: QbittorrentSettings = serde_json::from_value(settings).unwrap();
        let http = HttpClient::new().unwrap();
        (
            Qbittorrent::new(settings, http, secrets).unwrap().unwrap(),
            dir,
        )
    }
}

async fn add(client: &Qbittorrent, torrent: &[u8]) -> Result<ClientDownloadId, String> {
    let folder = client.default_folder().await.unwrap().unwrap();
    add_to(client, torrent, &folder).await
}

async fn add_to(
    client: &Qbittorrent,
    torrent: &[u8],
    folder: &Path,
) -> Result<ClientDownloadId, String> {
    let started = Instant::now();
    let added = client
        .add(
            &release(),
            FetchedLink::Torrent(TorrentFile(torrent.to_vec())),
            folder,
        )
        .await;
    eprintln!("add answered in {:?}", started.elapsed());
    let id = added.map_err(|error| format!("{:?}: {}", error.kind, error.message))?;
    listed(client, &id).await;
    eprintln!("listed in {:?}", started.elapsed());
    Ok(id)
}

/// qBittorrent answers an add before it lists the torrent.
async fn listed(client: &Qbittorrent, id: &ClientDownloadId) {
    let started = Instant::now();
    let mut tick = tokio::time::interval(Duration::from_millis(100));
    while (client.downloads(std::slice::from_ref(id)).await.unwrap()).is_empty() {
        tick.tick().await;
        assert!(started.elapsed() < DEADLINE, "never listed");
    }
}

/// The Download once it is out of `Queued` (qBittorrent checks the files first).
async fn settled(client: &Qbittorrent, id: &ClientDownloadId) -> ClientDownload {
    let started = Instant::now();
    let mut tick = tokio::time::interval(Duration::from_millis(100));
    loop {
        tick.tick().await;
        let status = client
            .downloads(std::slice::from_ref(id))
            .await
            .unwrap()
            .remove(0);
        if status.state != DownloadState::Queued || started.elapsed() > DEADLINE {
            return status;
        }
    }
}

/// Whether both the torrent and its file are gone.
async fn removed(client: &Qbittorrent, id: &ClientDownloadId, file: &Path) -> bool {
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
#[ignore = "needs a qBittorrent of your own: tests/fixtures/qbittorrent/README.md"]
async fn the_client_reads_a_real_qbittorrent() {
    let live = Live::from_env();
    let run = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let (client, _a) = live.client("bowerbird-live", &live.password);
    let (other, _b) = live.client("bowerbird-live-other", &live.password);

    // Data in place: qBittorrent checks it and seeds to nobody.
    let name = format!("live-{run}-present.bin");
    let data = bytes(&name, 40_000);
    std::fs::write(live.here.join(&name), &data).unwrap();
    let present = torrent(&name, &data, false);
    let id = add(&client, &present).await.unwrap();
    let status = settled(&client, &id).await;
    assert_eq!(status.state, DownloadState::Completed, "{status:?}");
    assert!((status.progress - 1.0).abs() < f32::EPSILON, "{status:?}");
    assert_eq!(status.figures.seconds_left, None, "{status:?}");
    assert_eq!(status.figures.ratio, Some(0.0), "{status:?}");
    assert_eq!(status.figures.bytes_done, Some(40_000), "{status:?}");
    let files = client.files(&id).await.unwrap().files;
    let paths: Vec<&Path> = files.iter().map(|f| f.path.as_path()).collect();
    assert_eq!(paths, [live.here.join(&name)], "mapped to this side");

    assert_eq!(
        add(&client, &present).await,
        Ok(id.clone()),
        "ours: claimed"
    );
    let conflict = add(&other, &present).await.unwrap_err();
    assert!(conflict.starts_with("Conflict"), "{conflict}");
    let error = other.remove(&id, RemoveFiles::Delete).await.unwrap_err();
    assert_eq!(error.kind, ErrorKind::Conflict, "{error:?}");

    // No data and no peer: it stalls.
    let absent_name = format!("live-{run}-absent.bin");
    let absent = torrent(&absent_name, &bytes(&absent_name, 40_000), false);
    let absent_id = add(&client, &absent).await.unwrap();
    let status = settled(&client, &absent_id).await;
    assert_eq!(status.state, DownloadState::Downloading, "{status:?}");
    assert!(status.progress.abs() < f32::EPSILON, "{status:?}");
    assert_eq!(status.figures.seconds_left, None, "{status:?}");

    let hybrid_name = format!("live-{run}-hybrid.bin");
    let hybrid_data = bytes(&hybrid_name, 12_000);
    std::fs::write(live.here.join(&hybrid_name), &hybrid_data).unwrap();
    let hybrid = torrent(&hybrid_name, &hybrid_data, true);
    let hybrid_id = add(&client, &hybrid).await.unwrap();
    let status = settled(&client, &hybrid_id).await;
    assert_eq!(status.state, DownloadState::Completed, "{status:?}");
    assert_eq!(
        add(&client, &hybrid).await,
        Ok(hybrid_id.clone()),
        "claimed"
    );

    let unreadable = add(&client, b"d4:infod6:pieces0:ee").await.unwrap_err();
    assert!(unreadable.starts_with("InvalidInput"), "{unreadable}");

    let listed: Vec<ClientDownloadId> = client
        .list()
        .await
        .unwrap()
        .into_iter()
        .map(|d| d.client_download_id)
        .collect();
    for wanted in [&id, &absent_id, &hybrid_id] {
        assert!(listed.contains(wanted), "{wanted} in {listed:?}");
    }

    client.remove(&id, RemoveFiles::Keep).await.unwrap();
    client
        .remove(&absent_id, RemoveFiles::Delete)
        .await
        .unwrap();
    client
        .remove(&hybrid_id, RemoveFiles::Delete)
        .await
        .unwrap();
    let hybrid_file = live.here.join(&hybrid_name);
    assert!(removed(&client, &hybrid_id, &hybrid_file).await, "deleted");
    let gone = client.downloads(std::slice::from_ref(&id)).await.unwrap();
    assert_eq!(gone, [], "left out once gone");
    assert!(live.here.join(&name).exists(), "kept its file");
    // Added again to its kept file, then removed with it.
    let id = add(&client, &present).await.unwrap();
    client.remove(&id, RemoveFiles::Delete).await.unwrap();
    assert!(
        removed(&client, &id, &live.here.join(&name)).await,
        "deleted"
    );

    // One failure counts toward qBittorrent's ban; the client tries no second.
    let (refused, _c) = live.client("bowerbird-live", "wrong");
    for _ in 0..2 {
        let error = refused
            .downloads(std::slice::from_ref(&id))
            .await
            .unwrap_err();
        assert_eq!(error.message, UNAUTHORIZED, "{error:?}");
    }
}

/// A Download added with a folder is saved there, the category and save path as they are.
#[tokio::test]
#[ignore = "needs a qBittorrent of your own: tests/fixtures/qbittorrent/README.md"]
async fn a_download_goes_to_the_folder_it_names_at_a_real_qbittorrent() {
    let live = Live::from_env();
    let (client, _a) = live.client("bowerbird-live", &live.password);
    let name = format!("bowerbird-folder-{}.bin", std::process::id());
    let data = bytes(&name, PIECE);
    let here = live.here.join("own");
    std::fs::create_dir_all(&here).unwrap();
    std::fs::write(here.join(&name), &data).unwrap();
    let id = add_to(&client, &torrent(&name, &data, false), &here)
        .await
        .unwrap();
    // Complete only where its data is.
    let status = settled(&client, &id).await;
    assert_eq!(status.state, DownloadState::Completed, "{status:?}");
    let files = client.files(&id).await.unwrap();
    assert_eq!(files.save_path, here);
    client.remove(&id, RemoveFiles::Delete).await.unwrap();
    assert!(removed(&client, &id, &here.join(&name)).await);
}

/// Every call with an API key alone, then a wrong one.
#[tokio::test]
#[ignore = "needs a qBittorrent of your own: tests/fixtures/qbittorrent/README.md"]
async fn an_api_key_does_for_every_call_at_a_real_qbittorrent() {
    let live = Live::from_env();
    let key = std::env::var("BOWERBIRD_LIVE_QBITTORRENT_API_KEY").unwrap();
    let with = |key: &str| {
        let sign_in = json!({"api_key": "qbittorrent.api_key"});
        live.client_as("bowerbird-live", sign_in, ("qbittorrent.api_key", key))
    };
    let (client, _a) = with(&key);
    let name = format!("bowerbird-key-{}.bin", std::process::id());
    let data = bytes(&name, PIECE);
    std::fs::write(live.here.join(&name), &data).unwrap();
    let id = add(&client, &torrent(&name, &data, false)).await.unwrap();
    assert!(
        client
            .list()
            .await
            .unwrap()
            .iter()
            .any(|one| one.client_download_id == id)
    );
    assert_eq!(client.files(&id).await.unwrap().files.len(), 1);
    client.why_stuck(&id).await.unwrap();
    client.default_folder().await.unwrap();
    client.remove(&id, RemoveFiles::Delete).await.unwrap();
    assert!(removed(&client, &id, &live.here.join(&name)).await);

    let (refused, _b) = with("qbt_0000000000000000000000000000");
    // Past the five failures that ban a password.
    for _ in 0..7 {
        let error = refused.list().await.unwrap_err();
        assert_eq!(error.message, UNAUTHORIZED, "{error:?}");
    }
    client.list().await.unwrap();
}

/// The very same file seeds under both torrents; one a byte off stays stopped, and goes with the
/// file as it was.
#[tokio::test]
#[ignore = "needs a qBittorrent of your own: tests/fixtures/qbittorrent/README.md"]
async fn a_torrent_seeds_over_files_already_there_at_a_real_qbittorrent() {
    let live = Live::from_env();
    let (client, _a) = live.client("bowerbird-live", &live.password);
    let name = format!("bowerbird-over-{}.bin", std::process::id());
    let data = bytes(&name, 40_000);
    let folder = live.here.join("own");
    std::fs::create_dir_all(&folder).unwrap();
    let file = folder.join(&name);
    std::fs::write(&file, &data).unwrap();
    let own = add_to(&client, &torrent(&name, &data, false), &folder)
        .await
        .unwrap();
    let _ = settled(&client, &own).await;

    let over = async |data: &[u8]| {
        let torrent = TorrentFile(also_on("away", &torrent(&name, data, false)));
        let id = client.add_over_files(&release(), &torrent, &folder).await;
        let id = id.unwrap();
        // As the engine does where the check came before the torrent was listed.
        listed(&client, &id).await;
        client.check_again(&id).await.unwrap();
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
    client: &Qbittorrent,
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
