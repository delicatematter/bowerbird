use std::future::Future;
use std::io::{self, IsTerminal as _};
use std::pin::Pin;
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::Router;
use axum::extract::Request;
use axum::http::Method;
use axum::middleware::Next;
use axum::response::Response;
use axum::routing::get;
use metrics_exporter_prometheus::{BuildError, PrometheusBuilder, PrometheusHandle};
use sentry::integrations::tracing::{BreadcrumbLayer, ErrorLayer};
use sentry::transports::ReqwestHttpTransportOptions;
use sentry::{ClientInitGuard, ClientOptions, Transport, TransportOptions};
use tracing::Level;
use tracing_subscriber::EnvFilter;
use tracing_subscriber::filter::{self, LevelFilter};
use tracing_subscriber::layer::{Layer as _, SubscriberExt as _};
use tracing_subscriber::util::{SubscriberInitExt as _, TryInitError};

use bowerbird_secrets::{Plaintext, Secrets};

use crate::observability_settings::{LogFormat, ObservabilitySettings};

#[derive(Debug, thiserror::Error)]
pub enum ObservabilityError {
    #[error("log_level: {0}")]
    LogLevel(#[from] tracing_subscriber::filter::ParseError),
    // The parse error is not shown: it could echo the key.
    #[error("sentry_dsn is not a valid DSN")]
    SentryDsn,
    #[error("error reporting: {0}")]
    HttpClient(#[from] bowerbird_http::HttpError),
    #[error("installing the log subscriber: {0}")]
    Subscriber(#[from] TryInitError),
    #[error("installing the metrics recorder: {0}")]
    Metrics(#[from] BuildError),
}

/// Where a read of the gauges sets them: a recorder made fresh for each read, so a series
/// nothing sets any more (an Indexer, Root or Sink gone from Config) leaves `/metrics`.
/// The `metrics` facade has no way to remove a series from the global recorder.
pub type ScrapeRecorder = Arc<dyn metrics::Recorder + Send + Sync>;

/// Sets the gauges read from the store, under `metrics::with_local_recorder` on the
/// recorder it is given. Errors are its own to log: a scrape still answers.
pub type SetGauges =
    Arc<dyn Fn(ScrapeRecorder) -> Pin<Box<dyn Future<Output = ()> + Send>> + Send + Sync>;

/// Gauges are this stale at most. Each read holds the store's one connection, and
/// several scrapers may each scrape every few seconds.
const GAUGES_EVERY: Duration = Duration::from_secs(10);

/// Keep it alive for the life of the process: dropping it flushes pending error reports.
pub struct Observability {
    metrics: PrometheusHandle,
    _sentry: Option<ClientInitGuard>,
}

impl Observability {
    /// Installs the process-wide log subscriber, metrics recorder and, with a DSN, error
    /// reporting. Call once, as soon as settings load.
    pub fn init(
        settings: &ObservabilitySettings,
        secrets: &Secrets,
    ) -> Result<Self, ObservabilityError> {
        let filter = EnvFilter::try_new(&settings.log_level)?;
        let json = match settings.log_format {
            LogFormat::Auto => !io::stderr().is_terminal(),
            LogFormat::Text => false,
            LogFormat::Json => true,
        };
        let text_layer = (!json).then(|| tracing_subscriber::fmt::layer().with_writer(io::stderr));
        let json_layer = json.then(|| {
            tracing_subscriber::fmt::layer()
                .json()
                .with_writer(io::stderr)
        });
        let dsn = settings
            .sentry_dsn
            .as_ref()
            .map(|name| (name, secrets.get(name)));
        let sentry = dsn
            .as_ref()
            .and_then(|(_, value)| value.as_ref())
            .map(sentry_init)
            .transpose()?;
        // Error events become reports; info and warn ride along as breadcrumbs.
        let breadcrumb_layer = sentry.is_some().then(|| {
            BreadcrumbLayer::new().with_filter(filter::filter_fn(|metadata| {
                matches!(*metadata.level(), Level::WARN | Level::INFO)
            }))
        });
        let error_layer = sentry
            .is_some()
            .then(|| ErrorLayer::new().with_filter(LevelFilter::ERROR));
        tracing_subscriber::registry()
            .with(filter)
            .with(text_layer)
            .with(json_layer)
            .with(breadcrumb_layer)
            .with(error_layer)
            .try_init()?;
        if let Some((name, None)) = dsn {
            tracing::warn!("error reporting is off: Secret {name} is not set");
        }
        let metrics = PrometheusBuilder::new().install_recorder()?;
        Ok(Self {
            metrics,
            _sentry: sentry,
        })
    }

    /// `GET /metrics` in the Prometheus text format. A scrape runs `set_gauges` first, at
    /// most once every `GAUGES_EVERY`.
    pub fn router(&self, set_gauges: SetGauges) -> Router {
        metrics_router(self.metrics.clone(), set_gauges, GAUGES_EVERY)
    }
}

/// The last read of the gauges, rendered.
#[derive(Default)]
struct Gauges {
    at: Option<Instant>,
    rendered: String,
}

fn metrics_router(metrics: PrometheusHandle, set_gauges: SetGauges, every: Duration) -> Router {
    let gauges: Arc<tokio::sync::Mutex<Gauges>> = Arc::default();
    Router::new().route(
        "/metrics",
        get(move || async move {
            let rendered = {
                // Held while setting, so scrapes arriving together read the store once.
                let mut gauges = gauges.lock().await;
                if gauges.at.is_none_or(|at| at.elapsed() >= every) {
                    let recorder = PrometheusBuilder::new().build_recorder();
                    let handle = recorder.handle();
                    set_gauges(Arc::new(recorder)).await;
                    gauges.rendered = handle.render();
                    gauges.at = Some(Instant::now());
                }
                gauges.rendered.clone()
            };
            // Drains histogram samples; without it they grow until rendered.
            metrics.run_upkeep();
            let mut text = metrics.render();
            if !text.is_empty() && !text.ends_with('\n') {
                text.push('\n');
            }
            // Valid only while no metric name is set on both recorders: a second `# TYPE`
            // line for one name makes the exposition invalid.
            text.push_str(&rendered);
            text
        }),
    )
}

/// Middleware counting HTTP requests. Labels stay bounded: method and status, never the
/// path, which callers choose.
pub async fn track_requests(request: Request, next: Next) -> Response {
    // Clients may send any extension method token, so unknown ones share one label.
    let method = match *request.method() {
        Method::GET => "GET",
        Method::POST => "POST",
        Method::PUT => "PUT",
        Method::PATCH => "PATCH",
        Method::DELETE => "DELETE",
        Method::HEAD => "HEAD",
        Method::OPTIONS => "OPTIONS",
        _ => "other",
    };
    let started = Instant::now();
    let response = next.run(request).await;
    let status = response.status().as_u16().to_string();
    metrics::counter!("bowerbird_http_requests_total", "method" => method, "status" => status)
        .increment(1);
    metrics::histogram!("bowerbird_http_request_duration_seconds", "method" => method)
        .record(started.elapsed());
    response
}

fn sentry_init(dsn: &Plaintext) -> Result<ClientInitGuard, ObservabilityError> {
    let dsn: sentry::types::Dsn = dsn
        .expose()
        .parse()
        .map_err(|_| ObservabilityError::SentryDsn)?;
    let mut options = ClientOptions::default();
    options.dsn = Some(dsn);
    // Not `release_name!()`, which would name this crate; the version is workspace-wide.
    options.release = Some(concat!("bowerbird@", env!("CARGO_PKG_VERSION")).into());
    // `None` only without a DSN, which was set just above.
    if let Some(transport_options) = TransportOptions::try_from_client_options(&options) {
        let transport: Arc<dyn Transport> = Arc::new(
            ReqwestHttpTransportOptions::from(transport_options)
                .with_client(
                    bowerbird_http::client_builder()?
                        .build()
                        .map_err(bowerbird_http::HttpError::Build)?,
                )
                .build(),
        );
        options.transport = Some(Arc::new(move |_: &ClientOptions| Arc::clone(&transport)));
    }
    Ok(sentry::init(options))
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use axum::body::Body;
    use tower::ServiceExt as _;

    use super::*;

    async fn scrape(router: &Router) -> String {
        let request = axum::http::Request::get("/metrics")
            .body(Body::empty())
            .unwrap();
        let response = router.clone().oneshot(request).await.unwrap();
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        String::from_utf8(body.to_vec()).unwrap()
    }

    #[tokio::test]
    async fn a_series_nothing_sets_any_more_leaves_the_next_scrape() {
        let indexers = Arc::new(Mutex::new(vec!["kept", "removed"]));
        let configured = Arc::clone(&indexers);
        let set_gauges: SetGauges = Arc::new(move |recorder: ScrapeRecorder| {
            let indexers = configured.lock().unwrap().clone();
            Box::pin(async move {
                metrics::with_local_recorder(&*recorder, || {
                    for indexer in indexers {
                        metrics::gauge!("bowerbird_indexer_failing", "indexer" => indexer).set(1.0);
                    }
                });
            })
        });
        let handle = PrometheusBuilder::new().build_recorder().handle();
        let router = metrics_router(handle, set_gauges, Duration::ZERO);

        let before = scrape(&router).await;
        assert!(
            before.contains(r#"bowerbird_indexer_failing{indexer="removed"} 1"#),
            "{before}"
        );
        indexers.lock().unwrap().retain(|id| *id != "removed");
        let after = scrape(&router).await;
        assert!(
            after.contains(r#"bowerbird_indexer_failing{indexer="kept"} 1"#),
            "{after}"
        );
        assert!(!after.contains("removed"), "{after}");
    }
}
