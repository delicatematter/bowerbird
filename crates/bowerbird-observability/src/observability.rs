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
use metrics_exporter_prometheus::{BuildError, Matcher, PrometheusBuilder, PrometheusHandle};
use sentry::integrations::tracing::{BreadcrumbLayer, ErrorLayer};
use sentry::transports::ReqwestHttpTransportOptions;
use sentry::{ClientInitGuard, ClientOptions, Transport, TransportOptions};
use tracing::Level;
use tracing_subscriber::EnvFilter;
use tracing_subscriber::filter::{self, LevelFilter};
use tracing_subscriber::layer::{Layer as _, SubscriberExt as _};
use tracing_subscriber::util::{SubscriberInitExt as _, TryInitError};

use bowerbird_secrets::{Plaintext, Secrets};

use crate::observability_settings::ObservabilitySettings;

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
/// nothing sets any more (an Indexer, Media path or Sink gone from Config) leaves `/metrics`.
/// The `metrics` facade has no way to remove a series from the global recorder.
pub type ScrapeRecorder = Arc<dyn metrics::Recorder + Send + Sync>;

/// Sets the gauges read from the store, under `metrics::with_local_recorder` on the
/// recorder it is given. Errors are its own to log: a scrape still answers.
pub type SetGauges =
    Arc<dyn Fn(ScrapeRecorder) -> Pin<Box<dyn Future<Output = ()> + Send>> + Send + Sync>;

/// Every histogram and its buckets, in seconds. One that is not here would render as a
/// summary, which cannot be added up across processes.
const HISTOGRAMS: [(&str, &[f64]); 3] = [
    ("bowerbird_operation_duration_seconds", &DURATION),
    ("bowerbird_http_request_duration_seconds", &DURATION),
    // 1h, 6h, 1d, 3d, 7d, 30d, 90d.
    (
        "bowerbird_want_placed_seconds",
        &[
            3_600.0,
            21_600.0,
            86_400.0,
            259_200.0,
            604_800.0,
            2_592_000.0,
            7_776_000.0,
        ],
    ),
];

/// From a cached read to a Library scan.
const DURATION: [f64; 12] = [
    0.005, 0.01, 0.025, 0.05, 0.1, 0.25, 0.5, 1.0, 2.5, 10.0, 60.0, 300.0,
];

/// The global recorder, knowing [`HISTOGRAMS`]' buckets. A scrape's recorder holds gauges
/// alone, so needs none.
fn builder() -> Result<PrometheusBuilder, BuildError> {
    HISTOGRAMS
        .iter()
        .try_fold(PrometheusBuilder::new(), |builder, (name, buckets)| {
            builder.set_buckets_for_metric(Matcher::Full((*name).to_owned()), buckets)
        })
}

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
        let json = !io::stderr().is_terminal();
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
            .with(filter::filter_fn(|metadata| {
                logged(metadata.target(), metadata.level())
            }))
            .with(text_layer)
            .with(json_layer)
            .with(breadcrumb_layer)
            .with(error_layer)
            .try_init()?;
        if let Some((name, None)) = dsn {
            tracing::warn!("error reporting is off: Secret {name} is not set");
        }
        let metrics = builder()?.install_recorder()?;
        // Registered, so they render empty before their first sample. Not the HTTP one: its
        // series are per method, and an unlabelled one would stay at 0.
        let _ = metrics::histogram!("bowerbird_operation_duration_seconds");
        let _ = metrics::histogram!("bowerbird_want_placed_seconds");
        metrics::gauge!("bowerbird_build_info", "version" => env!("CARGO_PKG_VERSION")).set(1.0);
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

/// rmcp logs whole MCP requests below warn, `settings_save`'s Secrets included, and any
/// caller can save `log_level`: no filter may raise it.
fn logged(target: &str, level: &Level) -> bool {
    let rmcp = target == "rmcp" || target.starts_with("rmcp::");
    !rmcp || *level <= Level::WARN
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

    #[test]
    fn rmcp_never_logs_below_warn() {
        assert!(!logged("rmcp", &Level::INFO));
        assert!(!logged("rmcp::service", &Level::TRACE));
        assert!(logged("rmcp::service", &Level::WARN));
        assert!(logged("rmcpx", &Level::TRACE), "another crate");
        assert!(logged("bowerbird_rest", &Level::TRACE));
    }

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

    /// #742: durations and the wait for a Want render as buckets, not as a summary.
    #[test]
    fn histograms_render_their_buckets() {
        let recorder = builder().unwrap().build_recorder();
        let handle = recorder.handle();
        metrics::with_local_recorder(&recorder, || {
            metrics::histogram!("bowerbird_want_placed_seconds").record(7_200.0);
            metrics::histogram!("bowerbird_operation_duration_seconds").record(0.02);
        });
        let rendered = handle.render();
        for line in [
            r#"bowerbird_want_placed_seconds_bucket{le="3600"} 0"#,
            r#"bowerbird_want_placed_seconds_bucket{le="21600"} 1"#,
            r#"bowerbird_operation_duration_seconds_bucket{le="0.01"} 0"#,
            r#"bowerbird_operation_duration_seconds_bucket{le="0.025"} 1"#,
        ] {
            assert!(rendered.lines().any(|l| l == line), "{line}\n{rendered}");
        }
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
