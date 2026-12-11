mod cli;
mod serve;
mod system;

use bowerbird_core::Registry;
use bowerbird_settings::Settings;
use bowerbird_store::Store;

/// Every crate with operations exposes `register`; add one line here per crate, passing
/// `settings.section()?` when it has a settings section.
fn registry(mut settings: Settings) -> anyhow::Result<Registry> {
    let mut registry = Registry::default();
    bowerbird_parser::register(&mut registry)?;
    bowerbird_placer::register(&mut registry)?;
    bowerbird_script::register(&mut registry, settings.section()?)?;
    let caches = bowerbird_cache::Caches::new(settings.section()?);
    bowerbird_cache::register(&mut registry, &caches)?;
    // A crate with tables adds its `Migrations` to this list.
    let store = Store::new(settings.section()?, &[]);
    bowerbird_store::register(&mut registry, &store)?;
    // A crate with a Config kind claims it here and hands the receiver to whatever uses it.
    let mut config = bowerbird_config::Config::new(settings.section()?, store.clone());
    let _libraries = config.kind::<bowerbird_core::Library>()?;
    bowerbird_config::register(&mut registry, &config)?;
    system::register(&mut registry)?;
    // Last: it rejects any section no crate claimed above.
    bowerbird_settings::register(&mut registry, settings.finish()?)?;
    Ok(registry)
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    cli::run().await
}
