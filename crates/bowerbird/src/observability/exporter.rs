use std::future::Future;
use std::io::{self, IsTerminal as _};
use std::pin::Pin;
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::Router;
use axum::extract::Request;
use axum::http::{Method, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse as _, Response};
use axum::routing::get;
use bowerbird_settings::Live;
use metrics_exporter_prometheus::{BuildError, Matcher, PrometheusBuilder, PrometheusHandle};
use tracing_subscriber::filter::{LevelFilter, Targets};
use tracing_subscriber::layer::SubscriberExt as _;
use tracing_subscriber::util::{SubscriberInitExt as _, TryInitError};
use tracing_subscriber::{Registry, reload};

use crate::observability::log_line::{PANIC_TARGET, json_layer, log_panics};
use crate::observability::observability_settings::{LogLevel, ObservabilitySettings};

#[derive(Debug, thiserror::Error)]
pub enum ObservabilityError {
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

/// Holds the metrics handle `/metrics` renders and the live settings that switch it.
pub struct Observability {
    metrics: PrometheusHandle,
    settings: Live<ObservabilitySettings>,
}

impl Observability {
    /// Installs the process-wide log subscriber, metrics recorder and panic hook, and follows
    /// the saved log level. Call once, inside the runtime, as soon as settings load. `commit`
    /// is the build's, for every JSON line.
    pub fn init(
        settings: Live<ObservabilitySettings>,
        commit: &str,
    ) -> Result<Self, ObservabilityError> {
        let (filter, handle) = reload::Layer::new(filter(settings.get().log_level));
        let json = !io::stderr().is_terminal();
        let text_layer = (!json).then(|| tracing_subscriber::fmt::layer().with_writer(io::stderr));
        let json_layer = json.then(|| json_layer(io::stderr, commit));
        tracing_subscriber::registry()
            .with(filter)
            .with(text_layer)
            .with(json_layer)
            .try_init()?;
        log_panics();
        tokio::spawn(follow(settings.clone(), handle));
        let metrics = builder()?.install_recorder()?;
        // Registered, so they render empty before their first sample. Not the HTTP one: its
        // series are per method, and an unlabeled one would stay at 0.
        let _ = metrics::histogram!("bowerbird_operation_duration_seconds");
        let _ = metrics::histogram!("bowerbird_want_placed_seconds");
        metrics::gauge!("bowerbird_build_info", "version" => bowerbird_upstream::metadata_types::build::version())
            .set(1.0);
        Ok(Self { metrics, settings })
    }

    /// `GET /metrics` in the Prometheus text format, or 404 while `observability.metrics` is
    /// off. A scrape runs `set_gauges` first, at most once every `GAUGES_EVERY`.
    pub fn router(&self, set_gauges: SetGauges) -> Router {
        metrics_router(
            self.metrics.clone(),
            self.settings.clone(),
            set_gauges,
            GAUGES_EVERY,
        )
    }
}

/// `level` for Bowerbird's own lines. Dependencies' are held at WARN: rmcp logs whole MCP
/// requests below it, `settings_save`'s Secrets included.
fn filter(level: LogLevel) -> Targets {
    let own = level.own();
    Targets::new()
        .with_default(own.min(LevelFilter::WARN))
        .with_target("bowerbird", own)
        .with_target(PANIC_TARGET, LevelFilter::ERROR)
}

/// Swaps the filter for each saved level: the next line obeys it.
async fn follow(
    mut settings: Live<ObservabilitySettings>,
    handle: reload::Handle<Targets, Registry>,
) {
    while settings.changed().await {
        if let Err(error) = handle.reload(filter(settings.get().log_level)) {
            tracing::error!(%error, "applying the log level");
        }
    }
}

/// The last read of the gauges, rendered.
#[derive(Default)]
struct Gauges {
    at: Option<Instant>,
    rendered: String,
}

fn metrics_router(
    metrics: PrometheusHandle,
    settings: Live<ObservabilitySettings>,
    set_gauges: SetGauges,
    every: Duration,
) -> Router {
    let gauges: Arc<tokio::sync::Mutex<Gauges>> = Arc::default();
    Router::new().route(
        "/metrics",
        // A 404 of its own: the UI's fallback would answer an unrouted path with the app.
        get(move || async move {
            if !settings.get().metrics {
                return StatusCode::NOT_FOUND.into_response();
            }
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
            text.into_response()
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

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use axum::body::Body;
    use bowerbird_settings::{SavedSettings, Settings};
    use tower::ServiceExt as _;
    use tracing::Level;

    use super::*;

    /// One line per level of ours, two of a dependency's and a panic's.
    #[test]
    fn each_level_writes_what_it_says() {
        let written = |level: LogLevel| {
            let targets = filter(level);
            [
                ("bowerbird_wants", Level::DEBUG),
                ("bowerbird_wants", Level::INFO),
                ("bowerbird_wants", Level::WARN),
                ("bowerbird_wants", Level::ERROR),
                ("bowerbird_indexers::script::host", Level::DEBUG),
                ("rmcp::service", Level::INFO),
                ("rmcp::service", Level::WARN),
                (PANIC_TARGET, Level::ERROR),
            ]
            .into_iter()
            .filter(|(target, at)| targets.would_enable(target, at))
            .map(|(target, at)| format!("{target} {at}"))
            .collect::<Vec<_>>()
        };
        let ours = ["DEBUG", "INFO", "WARN", "ERROR"].map(|at| format!("bowerbird_wants {at}"));
        let script = "bowerbird_indexers::script::host DEBUG".to_owned();
        let rmcp = "rmcp::service WARN".to_owned();
        let panic = "bowerbird::panic ERROR".to_owned();
        assert_eq!(
            written(LogLevel::Debug),
            [&ours[..], &[script, rmcp.clone(), panic.clone()]].concat()
        );
        assert_eq!(
            written(LogLevel::Info),
            [&ours[1..], &[rmcp.clone(), panic.clone()]].concat()
        );
        assert_eq!(
            written(LogLevel::Warn),
            [&ours[2..], &[rmcp, panic.clone()]].concat()
        );
        assert_eq!(
            written(LogLevel::Error),
            [&ours[3..], std::slice::from_ref(&panic)].concat()
        );
        assert_eq!(written(LogLevel::Fatal), [panic]);
    }

    #[test]
    fn an_unknown_level_is_refused_naming_the_five() {
        for value in ["\"trace\"", "\"info,rmcp=warn\""] {
            let error = serde_json::from_str::<LogLevel>(value).unwrap_err();
            assert!(
                error
                    .to_string()
                    .contains("`debug`, `info`, `warn`, `error`, `fatal`"),
                "{error}"
            );
        }
    }

    /// #1308: a saved level applies to the next line, with no restart.
    #[tokio::test]
    async fn a_saved_level_applies_to_the_next_line() {
        let dir = tempfile::tempdir().unwrap();
        let mut settings = Settings::load(dir.path()).unwrap();
        let live = settings.section::<ObservabilitySettings>().unwrap();
        let saved = SavedSettings::new(settings.finish().unwrap());
        let (layer, handle) = reload::Layer::new(filter(live.get().log_level));
        let subscriber = tracing_subscriber::registry().with(layer);
        let _default = tracing::subscriber::set_default(subscriber);
        tokio::spawn(follow(live, handle));
        let debug_on = || tracing::enabled!(target: "bowerbird_wants", Level::DEBUG);
        assert!(!debug_on());

        bowerbird_settings::testing::save(
            &saved,
            serde_json::json!({"observability.log_level": "debug"}),
        );
        for _ in 0..10 {
            tokio::task::yield_now().await;
        }
        assert!(debug_on());
    }

    async fn scrape(router: &Router) -> String {
        let (status, text) = answer(router).await;
        assert_eq!(status, StatusCode::OK, "{text}");
        text
    }

    async fn answer(router: &Router) -> (StatusCode, String) {
        let request = axum::http::Request::get("/metrics")
            .body(Body::empty())
            .unwrap();
        let response = router.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        (status, String::from_utf8(body.to_vec()).unwrap())
    }

    /// #1519: `observability.metrics` off answers 404 and reads no gauges; on again, it
    /// serves at the next scrape, with no restart.
    #[tokio::test]
    async fn the_metrics_switch_turns_the_endpoint_off_and_on() {
        let dir = tempfile::tempdir().unwrap();
        let mut settings = Settings::load(dir.path()).unwrap();
        let live = settings.section::<ObservabilitySettings>().unwrap();
        let saved = SavedSettings::new(settings.finish().unwrap());
        let reads = Arc::new(Mutex::new(0));
        let counted = Arc::clone(&reads);
        let set_gauges: SetGauges = Arc::new(move |recorder: ScrapeRecorder| {
            *counted.lock().unwrap() += 1;
            Box::pin(async move {
                metrics::with_local_recorder(&*recorder, || {
                    metrics::gauge!("bowerbird_live_streams").set(2.0);
                });
            })
        });
        let handle = PrometheusBuilder::new().build_recorder().handle();
        let router = metrics_router(handle, live, set_gauges, Duration::ZERO);
        assert!(scrape(&router).await.contains("bowerbird_live_streams 2"));

        bowerbird_settings::testing::save(
            &saved,
            serde_json::json!({"observability.metrics": false}),
        );
        assert_eq!(
            answer(&router).await,
            (StatusCode::NOT_FOUND, String::new())
        );
        assert_eq!(*reads.lock().unwrap(), 1);

        bowerbird_settings::testing::save(
            &saved,
            serde_json::json!({"observability.metrics": true}),
        );
        assert!(scrape(&router).await.contains("bowerbird_live_streams 2"));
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
        let on = Live::fixed(ObservabilitySettings::default());
        let router = metrics_router(handle, on, set_gauges, Duration::ZERO);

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
