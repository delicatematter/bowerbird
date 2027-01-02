use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Context as _;
use bowerbird_relay::clock::{Clock as _, SystemClock};
use bowerbird_relay::config::Startup;
use bowerbird_relay::connections;
use bowerbird_relay::log::{Log as _, Stderr};
use bowerbird_relay::{Deps, Handler, hosted, server, tls};
use tokio::net::TcpListener;
use tokio::sync::watch;

const SAVE_EVERY: Duration = Duration::from_secs(60);
const RUN_EVERY: Duration = Duration::from_secs(3600);
/// How late past its deadline an unread answer may be cut.
const CUT_EVERY: Duration = Duration::from_secs(1);

fn main() -> anyhow::Result<()> {
    let mut arguments = std::env::args().skip(1);
    if arguments.next().as_deref() == Some(hosted::MODE) {
        let config = arguments.next().context("usage: hosted <config>")?;
        return Err(hosted::start(Path::new(&config)).into());
    }
    serve()
}

#[tokio::main]
async fn serve() -> anyhow::Result<()> {
    bowerbird_metadata_api::metadata_types::build::stamp(
        option_env!("BOWERBIRD_VERSION"),
        option_env!("BOWERBIRD_COMMIT"),
    );
    let path = std::env::args()
        .nth(1)
        .or_else(|| std::env::var("RELAY_CONFIG").ok())
        .unwrap_or_else(|| "relay.toml".to_owned());
    let text = tokio::fs::read_to_string(&path)
        .await
        .with_context(|| format!("read config {path}"))?;
    let config = Startup::from_toml(&text).with_context(|| format!("config {path}"))?;
    let (acceptor, validity) = match &config.tls {
        Some(files) => (
            Some(tls::acceptor(files).await?),
            Some(tls::validity(files).await?),
        ),
        None => (None, None),
    };
    let warn_validity = move || {
        if let Some(line) = validity.and_then(|v| v.warning(SystemClock.now())) {
            Stderr.line(&line);
        }
    };
    warn_validity();
    let deps = Deps {
        connections: Arc::new(tokio::sync::Semaphore::new(connections::TOTAL)),
        clock: Arc::new(SystemClock),
        log: Arc::new(Stderr),
    };
    let relay = Arc::new(Handler::start(&config, deps).await?);
    let public = TcpListener::bind(config.listen)
        .await
        .with_context(|| format!("listen: cannot bind {}", config.listen))?;
    let private = TcpListener::bind(config.metrics_listen)
        .await
        .with_context(|| format!("metrics_listen: cannot bind {}", config.metrics_listen))?;
    Stderr.line(&format!(
        "listening on {}{}, metrics on {}",
        config.listen,
        if acceptor.is_some() { " with TLS" } else { "" },
        config.metrics_listen
    ));

    // The hosted relay sleeps between requests: the Durable Object in front of it asks for its
    // runs (`POST /run`).
    let runner = config.store_url.is_none().then(|| relay.clone());
    tokio::spawn(async move {
        let mut every = tokio::time::interval(RUN_EVERY);
        loop {
            every.tick().await;
            // The served certificate is the one read at start, whatever the file holds now.
            warn_validity();
            if let Some(relay) = &runner {
                relay.run().await;
            }
        }
    });
    let cutter = relay.clone();
    tokio::spawn(async move {
        let mut every = tokio::time::interval(CUT_EVERY);
        loop {
            every.tick().await;
            cutter.cut_slow();
        }
    });
    let saver = relay.clone();
    tokio::spawn(async move {
        let mut every = tokio::time::interval(SAVE_EVERY);
        loop {
            every.tick().await;
            saver.save_egress().await;
        }
    });
    let (stop, stopped) = watch::channel(());
    let public = tokio::spawn(server::serve(
        public,
        relay.clone(),
        acceptor,
        signal(stopped.clone()),
    ));
    let private = tokio::spawn(server::serve_metrics(
        private,
        relay.clone(),
        signal(stopped),
    ));
    tokio::select! {
        _ = tokio::signal::ctrl_c() => {}
        () = terminated() => {}
    }
    Stderr.line("stopping: finishing the answers in flight");
    let _ = stop.send(());
    let _ = tokio::join!(public, private);
    relay.save_egress().await;
    Ok(())
}

async fn signal(mut stopped: watch::Receiver<()>) {
    let _ = stopped.changed().await;
}

/// `docker stop` sends SIGTERM; without a handler, PID 1 ignores it and is killed unsaved.
async fn terminated() {
    match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
        Ok(mut signal) => {
            signal.recv().await;
        }
        Err(_) => std::future::pending().await,
    }
}
