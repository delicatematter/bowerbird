//! The download client `downloads.client` names. Each program has a settings section of its own.

use std::sync::Arc;

use bowerbird_core::plugin::{DownloadClient, DownloadClientKind};
use bowerbird_core::{ErrorKind, OperationError};
use bowerbird_engine::DownloadSettings;
use bowerbird_http::HttpClient;
use bowerbird_indexers::deluge::{Deluge, DelugeSettings};
use bowerbird_indexers::qbittorrent::{Qbittorrent, QbittorrentSettings};
use bowerbird_indexers::rtorrent::{RTorrent, RTorrentSettings};
use bowerbird_indexers::transmission::{Transmission, TransmissionSettings};
use bowerbird_indexers::{PathMapping, client_address};
use bowerbird_secrets::Secrets;
use bowerbird_settings::{Live, Settings, SettingsSection};
use serde_json::{Map, Value};

/// The client chosen now; `None` while it has no address, whatever the others have.
pub(crate) fn chosen(
    settings: &mut Settings,
    downloads: Live<DownloadSettings>,
    http: &HttpClient,
    secrets: &Secrets,
) -> anyhow::Result<impl Fn() -> Option<Arc<dyn DownloadClient>> + Send + Sync + use<>> {
    let with = || (http.clone(), secrets.clone());
    let (http, secrets) = with();
    let qbittorrent = bowerbird_indexers::following(
        settings.section()?,
        move |section: &QbittorrentSettings| {
            Qbittorrent::new(section.clone(), http.clone(), secrets.clone())
        },
    )?;
    let (http, secrets) = with();
    let transmission = bowerbird_indexers::following(
        settings.section()?,
        move |section: &TransmissionSettings| {
            Transmission::new(section.clone(), http.clone(), secrets.clone())
        },
    )?;
    let (http, secrets) = with();
    let deluge =
        bowerbird_indexers::following(settings.section()?, move |section: &DelugeSettings| {
            Deluge::new(section.clone(), http.clone(), secrets.clone())
        })?;
    let (http, secrets) = with();
    let rtorrent =
        bowerbird_indexers::following(settings.section()?, move |section: &RTorrentSettings| {
            RTorrent::new(section.clone(), http.clone(), secrets.clone())
        })?;
    Ok(move || match downloads.get().client {
        DownloadClientKind::Qbittorrent => qbittorrent(),
        DownloadClientKind::Transmission => transmission(),
        DownloadClientKind::Deluge => deluge(),
        DownloadClientKind::RTorrent => rtorrent(),
    })
}

/// The client `values`, every section's, choose; `None` when it has no address.
pub(crate) fn chosen_in(
    values: &Map<String, Value>,
    http: HttpClient,
    secrets: Secrets,
) -> Result<Option<Arc<dyn DownloadClient>>, OperationError> {
    fn built<C: DownloadClient + 'static, E: std::fmt::Display>(
        client: Result<Option<C>, E>,
    ) -> Result<Option<Arc<dyn DownloadClient>>, OperationError> {
        client
            .map(|client| client.map(|client| Arc::new(client) as Arc<dyn DownloadClient>))
            .map_err(|error| OperationError::new(ErrorKind::InvalidInput, error.to_string()))
    }
    match kind(values) {
        DownloadClientKind::Qbittorrent => built(Qbittorrent::new(section(values), http, secrets)),
        DownloadClientKind::Transmission => {
            built(Transmission::new(section(values), http, secrets))
        }
        DownloadClientKind::Deluge => built(Deluge::new(section(values), http, secrets)),
        DownloadClientKind::RTorrent => built(RTorrent::new(section(values), http, secrets)),
    }
}

pub(crate) fn kind(values: &Map<String, Value>) -> DownloadClientKind {
    section::<DownloadSettings>(values).client
}

/// The path mappings of the client chosen in `values`, every section's.
pub(crate) fn path_mappings(values: &Map<String, Value>) -> Vec<PathMapping> {
    match kind(values) {
        DownloadClientKind::Qbittorrent => section::<QbittorrentSettings>(values).path_mappings,
        DownloadClientKind::Transmission => section::<TransmissionSettings>(values).path_mappings,
        DownloadClientKind::Deluge => section::<DelugeSettings>(values).path_mappings,
        DownloadClientKind::RTorrent => section::<RTorrentSettings>(values).path_mappings,
    }
}

/// The address of the client chosen in `values`, every section's; empty when it has none.
pub(crate) fn address(values: &Map<String, Value>) -> String {
    let url = match kind(values) {
        DownloadClientKind::Qbittorrent => section::<QbittorrentSettings>(values).url,
        DownloadClientKind::Transmission => section::<TransmissionSettings>(values).url,
        DownloadClientKind::Deluge => section::<DelugeSettings>(values).url,
        DownloadClientKind::RTorrent => section::<RTorrentSettings>(values).url,
    };
    client_address(url.as_deref())
}

pub(crate) fn section<S: SettingsSection + Default>(values: &Map<String, Value>) -> S {
    (values.get(S::KEY))
        .and_then(|section| serde_json::from_value(section.clone()).ok())
        .unwrap_or_default()
}
