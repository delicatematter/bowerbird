//! What every download client does with its settings and a refused sign-in.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use bowerbird_core::plugin::DownloadClient;
use bowerbird_settings::Live;

/// How long a refused username or password is believed before Bowerbird tries again:
/// qBittorrent bans the address for an hour after five failures in a row, and Transmission can
/// be set to refuse every sign-in after some.
pub const REFUSED_FOR: Duration = Duration::from_secs(15 * 60);

/// The client handed out last and the settings it was built from.
struct Built<S> {
    settings: Arc<S>,
    client: Option<Arc<dyn DownloadClient>>,
}

/// The client `live` names now, `None` while its `url` is unset. A changed value builds a new
/// client, which signs in again; a call holding the old one finishes on it. Fails only on the
/// start's value: a section's `validate` keeps an unparsable `url` from being saved.
pub fn following<S, C, E>(
    live: Live<S>,
    build: impl Fn(&S) -> Result<Option<C>, E> + Send + Sync,
) -> Result<impl Fn() -> Option<Arc<dyn DownloadClient>> + Send + Sync, E>
where
    S: Send + Sync,
    C: DownloadClient + 'static,
    E: std::fmt::Display,
{
    let build = move |settings: &S| -> Result<Option<Arc<dyn DownloadClient>>, E> {
        Ok(build(settings)?.map(|client| Arc::new(client) as Arc<dyn DownloadClient>))
    };
    let settings = live.get();
    let client = build(&settings)?;
    let built = Mutex::new(Built { settings, client });
    let rebuild = move |settings: &S| {
        build(settings).unwrap_or_else(|error| {
            tracing::warn!(%error, "building the download client");
            None
        })
    };
    Ok(move || {
        let now = live.get();
        // A poisoned lock only loses the cache: build afresh and leave it.
        let Ok(mut built) = built.lock() else {
            return rebuild(&now);
        };
        if !Arc::ptr_eq(&built.settings, &now) {
            built.client = rebuild(&now);
            built.settings = now;
        }
        built.client.clone()
    })
}
