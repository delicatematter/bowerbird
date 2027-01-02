//! The download client `downloads.client` names. Each program has a settings section of its own.

use std::sync::Arc;

use bowerbird_config::{Live, Settings, SettingsSection};
use bowerbird_core::plugin::{DownloadClient, DownloadClientKind};
use bowerbird_core::{ErrorKind, OperationError};
use bowerbird_download_clients::deluge::{Deluge, DelugeSettings};
use bowerbird_download_clients::qbittorrent::{Qbittorrent, QbittorrentSettings};
use bowerbird_download_clients::rtorrent::{RTorrent, RTorrentSettings};
use bowerbird_download_clients::transmission::{Transmission, TransmissionSettings};
use bowerbird_download_clients::{PathMapping, client_address};
use bowerbird_engine::{DownloadClientNow, DownloadSettings, FormerClient};
use bowerbird_http::HttpClient;
use bowerbird_secrets::Secrets;
use serde_json::{Map, Value};

/// The client chosen now, `None` while it has no address, whatever the others have; and any client
/// chosen before.
pub(crate) fn chosen(
    settings: &mut Settings,
    downloads: Live<DownloadSettings>,
    http: &HttpClient,
    secrets: &Secrets,
) -> anyhow::Result<(Arc<DownloadClientNow>, Arc<FormerClient>)> {
    let with = || (http.clone(), secrets.clone());
    let (qbittorrent, transmission) = (settings.section(), settings.section());
    let (deluge, rtorrent) = (settings.section(), settings.section());
    let (http, secrets) = with();
    let former = {
        let (qbittorrent, transmission) = (qbittorrent.clone(), transmission.clone());
        let (deluge, rtorrent) = (deluge.clone(), rtorrent.clone());
        move |kind, address: Option<&str>| {
            let values = [
                (DownloadSettings::KEY.to_owned(), Map::new().into()),
                held::<QbittorrentSettings>(&qbittorrent),
                held::<TransmissionSettings>(&transmission),
                held::<DelugeSettings>(&deluge),
                held::<RTorrentSettings>(&rtorrent),
            ];
            let values = values.into_iter().collect();
            former_in(values, kind, address, http.clone(), secrets.clone())
        }
    };
    let (http, secrets) = with();
    let qbittorrent = bowerbird_download_clients::following(
        qbittorrent,
        move |section: &QbittorrentSettings| {
            Qbittorrent::new(section.clone(), http.clone(), secrets.clone())
        },
    )?;
    let (http, secrets) = with();
    let transmission = bowerbird_download_clients::following(
        transmission,
        move |section: &TransmissionSettings| {
            Transmission::new(section.clone(), http.clone(), secrets.clone())
        },
    )?;
    let (http, secrets) = with();
    let deluge = bowerbird_download_clients::following(deluge, move |section: &DelugeSettings| {
        Deluge::new(section.clone(), http.clone(), secrets.clone())
    })?;
    let (http, secrets) = with();
    let rtorrent =
        bowerbird_download_clients::following(rtorrent, move |section: &RTorrentSettings| {
            RTorrent::new(section.clone(), http.clone(), secrets.clone())
        })?;
    let now = move || match downloads.get().client {
        DownloadClientKind::Qbittorrent => qbittorrent(),
        DownloadClientKind::Transmission => transmission(),
        DownloadClientKind::Deluge => deluge(),
        DownloadClientKind::RTorrent => rtorrent(),
    };
    Ok((Arc::new(now), Arc::new(former)))
}

fn held<S: SettingsSection>(live: &Live<S>) -> (String, Value) {
    let value = serde_json::to_value(&*live.get()).unwrap_or_default();
    (S::KEY.to_owned(), value)
}

/// The client `kind` by its section in `values`, at `address` when given.
pub(crate) fn former_in(
    mut values: Map<String, Value>,
    kind: DownloadClientKind,
    address: Option<&str>,
    http: HttpClient,
    secrets: Secrets,
) -> Option<Arc<dyn DownloadClient>> {
    let mut set = |section: &str, key: &str, value: &str| {
        if let Some(Value::Object(section)) = values.get_mut(section) {
            section.insert(key.to_owned(), value.into());
        }
    };
    set(DownloadSettings::KEY, "client", kind.as_str());
    if let Some(address) = address {
        // Each client's section has its kind's name.
        set(kind.as_str(), "url", address);
    }
    chosen_in(&values, http, secrets).unwrap_or_else(|error| {
        tracing::warn!(%error, "building the download client chosen before");
        None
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
