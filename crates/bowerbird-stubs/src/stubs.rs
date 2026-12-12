use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use axum::Router;
use axum::extract::Request;
use axum::middleware::{self, Next};
use axum::routing::get;
use tokio::net::TcpListener;

use crate::catalogue::{Catalogue, add_days};
use crate::generated_catalogue::GeneratedCatalogue;
use crate::jellyfin::JellyfinStub;
use crate::qbittorrent::{QbittorrentStub, QbittorrentStubSettings};
use crate::sign_in_sites::SiteSessions;
use crate::torznab::FeedClock;

#[derive(Debug, Clone)]
pub struct StubSettings {
    pub host: IpAddr,
    /// 0 picks a free port, as tests do.
    pub tmdb_port: u16,
    pub torznab_port: u16,
    pub qbittorrent_port: u16,
    pub jellyfin_port: u16,
    pub radarr_port: u16,
    pub sonarr_port: u16,
    pub qbittorrent: QbittorrentStubSettings,
    /// How often the Torznab stub's Feed gains a Release.
    pub feed_every: Duration,
    /// Where the Radarr and Sonarr Stubs say their files are, as [`crate::write_arr_files`]
    /// writes them. None: they hold no files.
    pub arr_files: Option<PathBuf>,
}

/// The running stubs, each on its own port.
pub struct Stubs {
    pub tmdb: SocketAddr,
    pub torznab: SocketAddr,
    pub qbittorrent: SocketAddr,
    pub jellyfin: SocketAddr,
    pub radarr: SocketAddr,
    pub sonarr: SocketAddr,
    feed_clock: FeedClock,
    feed_len: usize,
    sessions: SiteSessions,
}

#[derive(Debug, thiserror::Error)]
#[error("binding {service} to {address}: {source}")]
pub struct BindError {
    service: &'static str,
    address: SocketAddr,
    source: std::io::Error,
}

/// Where each stub answers how many calls it has taken, `{"requests": n}`; calls to it
/// are not counted.
pub const REQUESTS_PATH: &str = "/debug/requests";

/// The day the Stubs take as today, in UTC.
pub fn today() -> jiff::civil::Date {
    let days = now().as_second().div_euclid(86_400);
    add_days(jiff::civil::Date::constant(1970, 1, 1), days)
}

/// Now, on the Playground clock when `--clock` set one.
pub(crate) fn now() -> jiff::Timestamp {
    match bowerbird_core::date::playground_clock() {
        // Cannot fail: jiff spans years -9999 to 9999, far past any clock a soak sets.
        Some(_) => jiff::Timestamp::from_second(bowerbird_core::date::now_seconds())
            .unwrap_or_else(|_| jiff::Timestamp::now()),
        None => jiff::Timestamp::now(),
    }
}

impl Stubs {
    /// Binds every stub over the hand-written catalogue and serves them on the current
    /// runtime until it stops.
    pub async fn start(settings: StubSettings) -> Result<Self, BindError> {
        Self::serve_catalogue(settings, Catalogue::new(today()), None).await
    }

    /// As [`Stubs::start`], over a generated catalogue instead.
    pub async fn start_generated(
        settings: StubSettings,
        generated: &GeneratedCatalogue,
    ) -> Result<Self, BindError> {
        Self::serve_catalogue(settings, generated.build(today()), None).await
    }

    /// As [`Stubs::start`], but TMDB answers from the recorded Fixtures
    /// (`bowerbird_stubs::tmdb_fixtures`).
    pub async fn start_with_tmdb_fixtures(settings: StubSettings) -> Result<Self, BindError> {
        let tmdb = crate::tmdb_fixtures::router(crate::tmdb_fixtures::recorded());
        Self::serve_catalogue(settings, Catalogue::new(today()), Some(tmdb)).await
    }

    async fn serve_catalogue(
        settings: StubSettings,
        catalogue: Catalogue,
        tmdb: Option<Router>,
    ) -> Result<Self, BindError> {
        let catalogue = Arc::new(catalogue);
        let tmdb = tmdb.unwrap_or_else(|| crate::tmdb::router(Arc::clone(&catalogue)));
        // Skyhook and Radarr's metadata service share TMDB's port: one address for metadata.
        let tmdb = Router::new()
            .nest(
                crate::skyhook::PREFIX,
                crate::skyhook::router(Arc::clone(&catalogue)),
            )
            .nest(
                crate::radarr_metadata::PREFIX,
                crate::radarr_metadata::router(Arc::clone(&catalogue)),
            )
            .merge(tmdb);
        let qbittorrent = QbittorrentStub::new(settings.qbittorrent);
        let host = settings.host;
        let feed_clock = FeedClock::default();
        let feed_len = crate::torznab::feed_entries(&catalogue).len();
        let sessions = SiteSessions::default();
        Ok(Self {
            tmdb: serve("tmdb", (host, settings.tmdb_port).into(), tmdb).await?,
            torznab: serve(
                "torznab",
                (host, settings.torznab_port).into(),
                crate::torznab::router(
                    Arc::clone(&catalogue),
                    settings.feed_every,
                    feed_clock.clone(),
                    sessions.clone(),
                ),
            )
            .await?,
            qbittorrent: serve(
                "qbittorrent",
                (host, settings.qbittorrent_port).into(),
                qbittorrent.router(),
            )
            .await?,
            jellyfin: serve(
                "jellyfin",
                (host, settings.jellyfin_port).into(),
                JellyfinStub::default().router(),
            )
            .await?,
            radarr: serve(
                "radarr",
                (host, settings.radarr_port).into(),
                crate::arr::radarr(Arc::clone(&catalogue), settings.arr_files.clone()),
            )
            .await?,
            sonarr: serve(
                "sonarr",
                (host, settings.sonarr_port).into(),
                crate::arr::sonarr(catalogue, settings.arr_files),
            )
            .await?,
            feed_clock,
            feed_len,
            sessions,
        })
    }

    /// Every session cookie value the form site gave out: what a leak check looks for.
    pub fn site_sessions(&self) -> Vec<String> {
        self.sessions.given()
    }

    /// Sign-in forms the form site was sent, right or wrong.
    pub fn site_sign_ins(&self) -> usize {
        self.sessions.sign_ins()
    }

    /// How many Releases the Torznab Feed publishes before it starts over.
    pub fn feed_len(&self) -> usize {
        self.feed_len
    }

    /// Stops the Torznab Feed's clock `since_start` after the stubs started, so pages read
    /// one after another line up.
    pub fn hold_feed(&self, since_start: Duration) {
        self.feed_clock.hold(since_start);
    }

    /// Stops the Torznab Stub's clock, its Feed's and the out-today film's, at `at`, Unix
    /// seconds: to keep step with a Bowerbird on a Playground clock.
    pub fn hold_feed_at(&self, at: i64) {
        if let Ok(at) = jiff::Timestamp::from_second(at) {
            self.feed_clock.hold_at(at);
        }
    }

    /// What `tmdb.url` points at.
    pub fn tmdb_url(&self) -> String {
        format!("http://{}/3", self.tmdb)
    }

    /// `tmdb.image_url`: the TMDB Stub draws a poster for each catalogue entry.
    pub fn tmdb_image_url(&self) -> String {
        format!("http://{}/t/p/w342", self.tmdb)
    }

    /// What `skyhook.url` points at.
    pub fn skyhook_url(&self) -> String {
        format!("http://{}{}", self.tmdb, crate::skyhook::PREFIX)
    }

    /// What `radarr_metadata.url` points at.
    pub fn radarr_metadata_url(&self) -> String {
        format!("http://{}{}", self.tmdb, crate::radarr_metadata::PREFIX)
    }

    /// An Indexer's `url`.
    pub fn torznab_url(&self) -> String {
        format!("http://{}/", self.torznab)
    }

    /// What `qbittorrent.url` points at.
    pub fn qbittorrent_url(&self) -> String {
        format!("http://{}", self.qbittorrent)
    }

    /// A Jellyfin sink's `url`.
    pub fn jellyfin_url(&self) -> String {
        format!("http://{}", self.jellyfin)
    }

    /// The Radarr Stub, for an import.
    pub fn radarr_url(&self) -> String {
        format!("http://{}", self.radarr)
    }

    /// The Sonarr Stub, for an import.
    pub fn sonarr_url(&self) -> String {
        format!("http://{}", self.sonarr)
    }
}

async fn serve(
    service: &'static str,
    address: SocketAddr,
    router: Router,
) -> Result<SocketAddr, BindError> {
    let bind_error = |source| BindError {
        service,
        address,
        source,
    };
    let requests = Arc::new(AtomicU64::new(0));
    let counted = Arc::clone(&requests);
    let router = router
        .layer(middleware::from_fn(move |request: Request, next: Next| {
            counted.fetch_add(1, Ordering::Relaxed);
            next.run(request)
        }))
        .route(
            REQUESTS_PATH,
            get(move || {
                let requests = requests.load(Ordering::Relaxed);
                async move { axum::Json(serde_json::json!({ "requests": requests })) }
            }),
        );
    let listener = TcpListener::bind(address).await.map_err(bind_error)?;
    let bound = listener.local_addr().map_err(bind_error)?;
    tracing::info!(service, %bound, "stub listening");
    tokio::spawn(async move {
        if let Err(error) = axum::serve(listener, router).await {
            tracing::error!(service, %error, "stub stopped");
        }
    });
    Ok(bound)
}
