mod cli;
mod serve;
mod system;
#[cfg(test)]
mod ui_types;

use std::sync::Arc;

use bowerbird_auth::Auth;
use bowerbird_core::plugin::{DownloadClient, MetadataSource};
use bowerbird_core::{EventBus, Registry};
use bowerbird_engine::{Engine, Indexers, Named, Plugins};
use bowerbird_events::Events;
use bowerbird_http::HttpClient;
use bowerbird_rules::Profiles;
use bowerbird_script::ScriptHost;
use bowerbird_settings::Settings;
use bowerbird_store::Store;

/// The registry, and what `serve` runs beside it.
struct App {
    registry: Registry,
    auth: Auth,
    events: Events,
    engine: Engine,
    store: Store,
}

/// Every crate with operations exposes `register`; add one line here per crate, passing
/// `settings.section()?` when it has a settings section.
fn app(mut settings: Settings) -> anyhow::Result<App> {
    let mut registry = Registry::default();
    bowerbird_parser::register(&mut registry)?;
    bowerbird_placer::register(&mut registry)?;
    let scripts = Arc::new(ScriptHost::new(settings.section()?));
    bowerbird_script::register(&mut registry, &scripts)?;
    let caches = bowerbird_cache::Caches::new(settings.section()?);
    bowerbird_cache::register(&mut registry, &caches)?;
    // Built once: clones share the connection pool and the per-host rate limit. Plugin
    // crates take a clone at registration.
    let http = HttpClient::new(&settings.section()?)?;
    let qbittorrent =
        bowerbird_qbittorrent::Qbittorrent::new(settings.section()?, http.clone())?.map(Arc::new);
    let download_client = qbittorrent
        .clone()
        .map(|client| client as Arc<dyn DownloadClient>);
    bowerbird_qbittorrent::register(&mut registry, qbittorrent)?;
    let bus = EventBus::default();
    // A crate with tables adds its `Migrations` to this list.
    let store = Store::new(
        settings.section()?,
        &[
            bowerbird_events::MIGRATIONS,
            bowerbird_auth::MIGRATIONS,
            bowerbird_engine::MIGRATIONS,
            bowerbird_library::MIGRATIONS,
        ],
    );
    bowerbird_events::register(&mut registry, &store)?;
    let tmdb = bowerbird_tmdb::Tmdb::new(settings.section()?, http.clone(), &caches)?;
    bowerbird_tmdb::register(&mut registry, &tmdb, &store, &bus)?;
    let auth = Auth::new(settings.section()?, store.clone())?;
    bowerbird_auth::register(&mut registry, &auth)?;
    // A crate with a Config kind claims it here and hands the receiver to whatever uses it.
    let mut config = bowerbird_config::Config::new(settings.section()?, store.clone(), bus.clone());
    let libraries = config.kind::<bowerbird_core::Library>()?;
    let profiles = Profiles::new(
        config.kind_validated(bowerbird_rules::validate_profile(&scripts))?,
        &scripts,
    );
    bowerbird_rules::register(&mut registry, &profiles)?;
    bowerbird_store::register(&mut registry, &store, &bus, &profiles, &libraries)?;
    let indexers = config.kind::<bowerbird_torznab::Indexer>()?;
    bowerbird_torznab::register(&mut registry, indexers.clone(), http.clone())?;
    let torznab = bowerbird_torznab::Indexers::new(indexers, http.clone());
    let indexers: Arc<dyn Indexers> = Arc::new(move || torznab.indexers());
    bowerbird_library::register(&mut registry, &store, &bus, libraries.clone())?;
    let webhooks = config.kind::<bowerbird_events::Webhook>()?;
    let webhook_sinks = config.kind::<bowerbird_events::WebhookSink>()?;
    bowerbird_config::register(&mut registry, &config)?;
    let engine_settings: bowerbird_engine::EngineSettings = settings.section()?;
    // Caught here rather than at the first Workspace.
    if let Some(error) = engine_settings.validate().first() {
        anyhow::bail!("{}: {}", error.field, error.message);
    }
    let engine = Engine::new(
        engine_settings,
        store.clone(),
        bus.clone(),
        plugins(Arc::new(tmdb), indexers, profiles, download_client),
        libraries,
    );
    bowerbird_engine::register(&mut registry, &engine, &store)?;
    let events = Events::new(webhooks, webhook_sinks, store.clone(), bus, http);
    system::register(&mut registry)?;
    // Last: it rejects any section no crate claimed above.
    bowerbird_settings::register(&mut registry, settings.finish()?)?;
    Ok(App {
        registry,
        auth,
        events,
        engine,
        store,
    })
}

/// The one place plugins are chosen.
fn plugins(
    metadata_source: Arc<dyn MetadataSource>,
    indexers: Arc<dyn Indexers>,
    profiles: Profiles,
    download_client: Option<Arc<dyn DownloadClient>>,
) -> Plugins {
    Plugins {
        metadata_source,
        indexers,
        profiles,
        download_client,
        processors: vec![Named {
            name: "unpack".to_owned(),
            plugin: Arc::new(bowerbird_process::Unpack),
        }],
        matcher: Arc::new(bowerbird_library::KindMatcher),
        container_reader: Arc::new(bowerbird_process::HeaderReader),
        placer: Arc::new(bowerbird_placer::FilePlacer),
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    cli::run().await
}
