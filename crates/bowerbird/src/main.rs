mod cli;
mod serve;
mod system;

use bowerbird_core::Registry;

/// Every crate with operations exposes `register`; add one line here per crate.
fn registry() -> anyhow::Result<Registry> {
    let mut registry = Registry::default();
    bowerbird_parser::register(&mut registry)?;
    bowerbird_placer::register(&mut registry)?;
    bowerbird_script::register(&mut registry, bowerbird_script::ScriptSettings::default())?;
    let caches = bowerbird_cache::Caches::new(bowerbird_cache::CacheSettings::default());
    bowerbird_cache::register(&mut registry, &caches)?;
    system::register(&mut registry)?;
    Ok(registry)
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                // rmcp logs every MCP request at info.
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info,rmcp=warn")),
        )
        .with_writer(std::io::stderr)
        .init();
    cli::run(registry()?).await
}
