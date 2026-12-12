use std::net::IpAddr;
use std::path::PathBuf;
use std::time::Duration;

use bowerbird_stubs::{QbittorrentStubSettings, StubSettings, Stubs};
use clap::Parser;
use tracing_subscriber::EnvFilter;

/// Stand-ins for TMDB, a Torznab Indexer, qBittorrent, Jellyfin, Radarr and Sonarr, one port
/// each.
#[derive(Debug, Parser)]
#[command(version)]
struct Args {
    /// Address every stub listens on; the image sets 0.0.0.0.
    #[arg(long, env = "BOWERBIRD_STUBS_HOST", default_value = "127.0.0.1")]
    host: IpAddr,
    #[arg(long, env = "BOWERBIRD_STUBS_TMDB_PORT", default_value_t = 7980)]
    tmdb_port: u16,
    #[arg(long, env = "BOWERBIRD_STUBS_TORZNAB_PORT", default_value_t = 7981)]
    torznab_port: u16,
    #[arg(long, env = "BOWERBIRD_STUBS_QBITTORRENT_PORT", default_value_t = 7982)]
    qbittorrent_port: u16,
    #[arg(long, env = "BOWERBIRD_STUBS_JELLYFIN_PORT", default_value_t = 7985)]
    jellyfin_port: u16,
    #[arg(long, env = "BOWERBIRD_STUBS_RADARR_PORT", default_value_t = 7983)]
    radarr_port: u16,
    #[arg(long, env = "BOWERBIRD_STUBS_SONARR_PORT", default_value_t = 7984)]
    sonarr_port: u16,
    /// Where a download lands when Bowerbird sends no save path.
    #[arg(long, env = "BOWERBIRD_STUBS_DOWNLOADS")]
    downloads: Option<PathBuf>,
    /// The shortest a download takes.
    #[arg(
        long,
        env = "BOWERBIRD_STUBS_DOWNLOAD_MIN_SECONDS",
        default_value_t = 60.0
    )]
    download_min_seconds: f64,
    /// The longest a download takes.
    #[arg(
        long,
        env = "BOWERBIRD_STUBS_DOWNLOAD_MAX_SECONDS",
        default_value_t = 600.0
    )]
    download_max_seconds: f64,
    /// How often the Torznab stub's Feed gains a Release.
    #[arg(long, env = "BOWERBIRD_STUBS_FEED_SECONDS", default_value_t = 20.0)]
    feed_seconds: f64,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .init();
    let args = Args::parse();
    let seconds = |value: f64, flag: &str| {
        Duration::try_from_secs_f64(value).map_err(|error| anyhow::anyhow!("--{flag}: {error}"))
    };
    let min_duration = seconds(args.download_min_seconds, "download-min-seconds")?;
    let max_duration = seconds(args.download_max_seconds, "download-max-seconds")?;
    anyhow::ensure!(
        min_duration <= max_duration,
        "--download-min-seconds is above --download-max-seconds"
    );
    let downloads = args
        .downloads
        .unwrap_or_else(|| std::env::temp_dir().join("bowerbird-stubs"));
    let stubs = Stubs::start(StubSettings {
        host: args.host,
        tmdb_port: args.tmdb_port,
        torznab_port: args.torznab_port,
        qbittorrent_port: args.qbittorrent_port,
        jellyfin_port: args.jellyfin_port,
        radarr_port: args.radarr_port,
        sonarr_port: args.sonarr_port,
        qbittorrent: QbittorrentStubSettings {
            downloads,
            min_duration,
            max_duration,
        },
        feed_every: seconds(args.feed_seconds, "feed-seconds")?,
    })
    .await?;
    tracing::info!(
        tmdb = %stubs.tmdb_url(),
        torznab = %stubs.torznab_url(),
        qbittorrent = %stubs.qbittorrent_url(),
        jellyfin = %stubs.jellyfin_url(),
        radarr = %stubs.radarr_url(),
        sonarr = %stubs.sonarr_url(),
        "stubs ready"
    );
    shutdown().await;
    Ok(())
}

// SIGTERM matters: in a container the binary is PID 1.
async fn shutdown() {
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut signal) => {
                signal.recv().await;
            }
            Err(_) => std::future::pending::<()>().await,
        }
    };
    tokio::select! {
        _ = tokio::signal::ctrl_c() => {},
        () = terminate => {},
    }
}
