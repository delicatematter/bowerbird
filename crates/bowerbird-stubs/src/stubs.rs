use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use tokio::net::TcpListener;

use crate::catalogue::{Catalogue, add_days};
use crate::qbittorrent::{QbittorrentStub, QbittorrentStubSettings};

#[derive(Debug, Clone)]
pub struct StubSettings {
    pub host: IpAddr,
    /// 0 picks a free port, as tests do.
    pub tmdb_port: u16,
    pub torznab_port: u16,
    pub qbittorrent_port: u16,
    pub qbittorrent: QbittorrentStubSettings,
    /// How often the Torznab stub's Feed gains a Release.
    pub feed_every: Duration,
}

/// The running stubs, each on its own port.
pub struct Stubs {
    pub tmdb: SocketAddr,
    pub torznab: SocketAddr,
    pub qbittorrent: SocketAddr,
}

#[derive(Debug, thiserror::Error)]
#[error("binding {service} to {address}: {source}")]
pub struct BindError {
    service: &'static str,
    address: SocketAddr,
    source: std::io::Error,
}

impl Stubs {
    /// Binds all three and serves them on the current runtime until it stops.
    pub async fn start(settings: StubSettings) -> Result<Self, BindError> {
        let days = jiff::Timestamp::now().as_second().div_euclid(86_400);
        let today = add_days(jiff::civil::Date::constant(1970, 1, 1), days);
        let catalogue = Arc::new(Catalogue::new(today));
        let qbittorrent = QbittorrentStub::new(settings.qbittorrent);
        let host = settings.host;
        Ok(Self {
            tmdb: serve(
                "tmdb",
                (host, settings.tmdb_port).into(),
                crate::tmdb::router(Arc::clone(&catalogue)),
            )
            .await?,
            torznab: serve(
                "torznab",
                (host, settings.torznab_port).into(),
                crate::torznab::router(catalogue, settings.feed_every),
            )
            .await?,
            qbittorrent: serve(
                "qbittorrent",
                (host, settings.qbittorrent_port).into(),
                qbittorrent.router(),
            )
            .await?,
        })
    }

    /// What `tmdb.url` points at.
    pub fn tmdb_url(&self) -> String {
        format!("http://{}/3", self.tmdb)
    }

    /// An Indexer's `url`.
    pub fn torznab_url(&self) -> String {
        format!("http://{}/", self.torznab)
    }

    /// What `qbittorrent.url` points at.
    pub fn qbittorrent_url(&self) -> String {
        format!("http://{}", self.qbittorrent)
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
