use std::net::IpAddr;
use std::path::PathBuf;
use std::time::Duration;

use bowerbird_stubs::{
    GeneratedCatalogue, QbittorrentStubSettings, StubSettings, Stubs, write_arr_files,
    write_library_tree,
};
use clap::{Parser, Subcommand};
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
    /// The host and port posters in Skyhook's and Radarr's answers point at; by default
    /// the address Bowerbird called.
    #[arg(long, env = "BOWERBIRD_STUBS_POSTER_HOST")]
    poster_host: Option<String>,
    /// How often the Torznab stub's Feed gains a Release.
    #[arg(long, env = "BOWERBIRD_STUBS_FEED_SECONDS", default_value_t = 20.0)]
    feed_seconds: f64,
    /// Write the Radarr and Sonarr Stubs' files under this folder (`movies/`, `tv/` and
    /// `elsewhere/`) and report them there, for an import. Unset: they hold no files.
    #[arg(long, env = "BOWERBIRD_STUBS_ARR_FILES")]
    arr_files: Option<PathBuf>,
    /// Serve a generated catalogue of this many films instead of the hand-written one.
    #[arg(long, env = "BOWERBIRD_STUBS_GENERATE_FILMS", global = true)]
    generate_films: Option<u32>,
    /// ... and this many shows.
    #[arg(long, env = "BOWERBIRD_STUBS_GENERATE_SHOWS", global = true)]
    generate_shows: Option<u32>,
    /// The most seasons a generated show has.
    #[arg(long, env = "BOWERBIRD_STUBS_GENERATE_SEASONS", global = true)]
    generate_seasons: Option<u32>,
    /// The most episodes in a generated season.
    #[arg(long, env = "BOWERBIRD_STUBS_GENERATE_EPISODES", global = true)]
    generate_episodes: Option<u32>,
    /// The generated catalogue's seed.
    #[arg(long, env = "BOWERBIRD_STUBS_SEED", global = true)]
    seed: Option<u64>,
    /// The Playground clock, `RATE@SINCE`, the same as `bowerbird serve
    /// --playground-clock`: searches, the Feed and the library tree's today move with it.
    #[arg(long, env = "BOWERBIRD_STUBS_CLOCK", global = true)]
    clock: Option<bowerbird_core::date::PlaygroundClock>,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Write a library tree of tiny files matching the generated catalogue, then exit.
    Library {
        /// Root for the films.
        #[arg(long)]
        films: PathBuf,
        /// Root for the shows.
        #[arg(long)]
        shows: PathBuf,
    },
}

impl Args {
    /// A generated catalogue when any of its flags is given.
    fn generated(&self) -> Option<GeneratedCatalogue> {
        let given = [
            self.generate_films,
            self.generate_shows,
            self.generate_seasons,
            self.generate_episodes,
        ];
        if given.iter().all(Option::is_none) && self.seed.is_none() {
            return None;
        }
        let default = GeneratedCatalogue::default();
        Some(GeneratedCatalogue {
            seed: self.seed.unwrap_or(default.seed),
            films: self.generate_films.unwrap_or(default.films),
            shows: self.generate_shows.unwrap_or(default.shows),
            seasons: self.generate_seasons.unwrap_or(default.seasons),
            episodes: self.generate_episodes.unwrap_or(default.episodes),
        })
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .init();
    let args = Args::parse();
    if let Some(clock) = args.clock {
        bowerbird_core::date::set_playground_clock(clock);
    }
    if let Some(host) = args.poster_host.clone() {
        bowerbird_stubs::set_poster_host(host);
    }
    let generated = args.generated();
    if let Some(Command::Library { films, shows }) = &args.command {
        let generated = generated.unwrap_or_default();
        let tree = write_library_tree(&generated, bowerbird_stubs::today(), films, shows)?;
        println!(
            "{} videos and {} other files, {} bytes, under {} and {}",
            tree.videos,
            tree.junk,
            tree.bytes,
            films.display(),
            shows.display()
        );
        for troubled in generated.troubled(bowerbird_stubs::today()) {
            println!(
                "wanted, {}: {} ({}), tmdb {}",
                troubled.trouble.word(),
                troubled.title,
                troubled.year,
                troubled.tmdb_id
            );
        }
        return Ok(());
    }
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
    let settings = StubSettings {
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
        arr_files: args.arr_files.clone(),
    };
    if let Some(dir) = &args.arr_files {
        let written = dir.clone();
        tokio::task::spawn_blocking(move || write_arr_files(&written)).await??;
        tracing::info!(dir = %dir.display(), "wrote the Radarr and Sonarr files");
    }
    let stubs = match &generated {
        Some(generated) => {
            for troubled in generated.troubled(bowerbird_stubs::today()) {
                tracing::info!(
                    trouble = troubled.trouble.word(),
                    title = troubled.title,
                    year = troubled.year,
                    tmdb_id = troubled.tmdb_id,
                    "wanted film that goes wrong"
                );
            }
            Stubs::start_generated(settings, generated).await?
        }
        None => Stubs::start(settings).await?,
    };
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
