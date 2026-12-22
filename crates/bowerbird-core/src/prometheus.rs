//! What the `metrics` macros record, kept in memory and rendered as Prometheus text.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use metrics::{
    Counter, Gauge, Histogram, HistogramFn, Key, KeyName, Metadata, Recorder, SharedString, Unit,
};

/// A histogram's name and the upper bounds of its buckets, rising.
pub type Buckets = (&'static str, &'static [f64]);

/// A clone records into the same series. Metric and label names are written as they are, so
/// they must be valid ones.
#[derive(Clone, Default)]
pub struct PrometheusRecorder(Arc<Series>);

#[derive(Default)]
struct Series {
    buckets: &'static [Buckets],
    counters: Mutex<BTreeMap<Key, Arc<AtomicU64>>>,
    /// The bits of an `f64`.
    gauges: Mutex<BTreeMap<Key, Arc<AtomicU64>>>,
    histograms: Mutex<BTreeMap<Key, Arc<Samples>>>,
}

struct Samples {
    bounds: &'static [f64],
    counted: Mutex<Counted>,
}

#[derive(Clone)]
struct Counted {
    /// Per bound, the samples at or under it.
    at_most: Vec<u64>,
    sum: f64,
    count: u64,
}

impl HistogramFn for Samples {
    fn record(&self, value: f64) {
        let Ok(mut counted) = self.counted.lock() else {
            return;
        };
        for (count, bound) in counted.at_most.iter_mut().zip(self.bounds) {
            *count += u64::from(value <= *bound);
        }
        counted.sum += value;
        counted.count += 1;
    }
}

impl PrometheusRecorder {
    /// A histogram `buckets` does not name has only the `+Inf` one.
    pub fn new(buckets: &'static [Buckets]) -> Self {
        Self(Arc::new(Series {
            buckets,
            ..Series::default()
        }))
    }

    /// The [text format](https://prometheus.io/docs/instrumenting/exposition_formats/), by
    /// name; a blank line ends each metric.
    pub fn render(&self) -> String {
        let mut text = Text::default();
        for (key, value) in snapshot(&self.0.counters) {
            text.start(&key, "counter");
            text.line(&key, "", None, value.load(Ordering::Acquire));
        }
        text.end();
        for (key, value) in snapshot(&self.0.gauges) {
            text.start(&key, "gauge");
            text.line(
                &key,
                "",
                None,
                f64::from_bits(value.load(Ordering::Acquire)),
            );
        }
        text.end();
        for (key, samples) in snapshot(&self.0.histograms) {
            let Ok(counted) = samples.counted.lock().map(|counted| counted.clone()) else {
                continue;
            };
            text.start(&key, "histogram");
            for (bound, count) in samples.bounds.iter().zip(&counted.at_most) {
                text.line(&key, "_bucket", Some(&bound.to_string()), count);
            }
            text.line(&key, "_bucket", Some("+Inf"), counted.count);
            text.line(&key, "_sum", None, counted.sum);
            text.line(&key, "_count", None, counted.count);
        }
        text.end();
        text.out
    }
}

fn snapshot<T>(series: &Mutex<BTreeMap<Key, Arc<T>>>) -> Vec<(Key, Arc<T>)> {
    let Ok(series) = series.lock() else {
        return Vec::new();
    };
    let entries = series.iter();
    entries
        .map(|(key, value)| (key.clone(), Arc::clone(value)))
        .collect()
}

#[derive(Default)]
struct Text {
    out: String,
    /// The metric whose lines are being written.
    metric: Option<KeyName>,
}

impl Text {
    fn start(&mut self, key: &Key, kind: &str) {
        if self.metric.as_ref().map(KeyName::as_str) == Some(key.name()) {
            return;
        }
        self.end();
        let _ = writeln!(self.out, "# TYPE {} {kind}", key.name());
        self.metric = Some(key.name_shared());
    }

    fn end(&mut self) {
        if self.metric.take().is_some() {
            self.out.push('\n');
        }
    }

    fn line(&mut self, key: &Key, suffix: &str, le: Option<&str>, value: impl std::fmt::Display) {
        self.out.push_str(key.name());
        self.out.push_str(suffix);
        let labels = key.labels().map(|label| (label.key(), label.value()));
        let mut before = '{';
        for (name, value) in labels.chain(le.map(|le| ("le", le))) {
            let value = escaped(value);
            let _ = write!(self.out, "{before}{name}=\"{value}\"");
            before = ',';
        }
        if before == ',' {
            self.out.push('}');
        }
        let _ = writeln!(self.out, " {value}");
    }
}

fn escaped(label: &str) -> String {
    let label = label.replace('\\', r"\\");
    label.replace('"', r#"\""#).replace('\n', r"\n")
}

/// Descriptions are dropped: no metric has one, and docs/metrics.md says what each means.
impl Recorder for PrometheusRecorder {
    fn describe_counter(&self, _: KeyName, _: Option<Unit>, _: SharedString) {}

    fn describe_gauge(&self, _: KeyName, _: Option<Unit>, _: SharedString) {}

    fn describe_histogram(&self, _: KeyName, _: Option<Unit>, _: SharedString) {}

    fn register_counter(&self, key: &Key, _: &Metadata<'_>) -> Counter {
        let made = series(&self.0.counters, key, Arc::default);
        made.map_or_else(Counter::noop, Counter::from)
    }

    fn register_gauge(&self, key: &Key, _: &Metadata<'_>) -> Gauge {
        let made = series(&self.0.gauges, key, Arc::default);
        made.map_or_else(Gauge::noop, Gauge::from)
    }

    fn register_histogram(&self, key: &Key, _: &Metadata<'_>) -> Histogram {
        let made = series(&self.0.histograms, key, || {
            let mut buckets = self.0.buckets.iter();
            let bounds = buckets.find(|(name, _)| *name == key.name());
            let bounds = bounds.map_or(&[][..], |(_, bounds)| bounds);
            Arc::new(Samples {
                bounds,
                counted: Mutex::new(Counted {
                    at_most: vec![0; bounds.len()],
                    sum: 0.0,
                    count: 0,
                }),
            })
        });
        made.map_or_else(Histogram::noop, Histogram::from)
    }
}

/// `key`'s series, made on its first use.
fn series<T>(
    all: &Mutex<BTreeMap<Key, Arc<T>>>,
    key: &Key,
    make: impl FnOnce() -> Arc<T>,
) -> Option<Arc<T>> {
    let mut all = all.lock().ok()?;
    if let Some(held) = all.get(key) {
        return Some(Arc::clone(held));
    }
    let made = make();
    all.insert(key.to_retained(), Arc::clone(&made));
    Some(made)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The text `metrics-exporter-prometheus` 0.19 rendered of the same samples, its metrics
    /// and series put in order.
    #[test]
    fn it_renders_the_text_format() {
        let recorder = PrometheusRecorder::new(&[("wait_seconds", &[0.01, 1.0, 3_600.0])]);
        metrics::with_local_recorder(&recorder, || {
            metrics::counter!("requests_total", "method" => "GET", "status" => "200").increment(2);
            metrics::counter!("requests_total", "status" => "200", "method" => "GET").increment(1);
            metrics::counter!("requests_total", "method" => "PUT", "status" => "200").increment(1);
            metrics::counter!("starts_total").absolute(7);
            metrics::gauge!("free_bytes", "path" => "a \"b\"\\c\nd é").set(1.5e15);
            metrics::gauge!("ratio").set(0.25);
            metrics::gauge!("ratio").decrement(1.0);
            let _ = metrics::histogram!("wait_seconds");
            let waits = metrics::histogram!("wait_seconds", "stage" => "fetch");
            for wait in [0.01, 0.5, 7_200.0] {
                waits.record(wait);
            }
        });
        let expected = r##"# TYPE requests_total counter
requests_total{method="GET",status="200"} 3
requests_total{method="PUT",status="200"} 1

# TYPE starts_total counter
starts_total 7

# TYPE free_bytes gauge
free_bytes{path="a \"b\"\\c\nd é"} 1500000000000000

# TYPE ratio gauge
ratio -0.75

# TYPE wait_seconds histogram
wait_seconds_bucket{le="0.01"} 0
wait_seconds_bucket{le="1"} 0
wait_seconds_bucket{le="3600"} 0
wait_seconds_bucket{le="+Inf"} 0
wait_seconds_sum 0
wait_seconds_count 0
wait_seconds_bucket{stage="fetch",le="0.01"} 1
wait_seconds_bucket{stage="fetch",le="1"} 2
wait_seconds_bucket{stage="fetch",le="3600"} 2
wait_seconds_bucket{stage="fetch",le="+Inf"} 3
wait_seconds_sum{stage="fetch"} 7200.51
wait_seconds_count{stage="fetch"} 3

"##;
        assert_eq!(recorder.render(), expected);
    }

    #[test]
    fn a_recorder_with_nothing_recorded_renders_nothing() {
        assert_eq!(PrometheusRecorder::default().render(), "");
    }
}
