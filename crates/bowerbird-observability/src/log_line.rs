//! The log line a log reader can forward: fields in docs/architecture/observability.md.

use std::backtrace::Backtrace;
use std::fmt;

use tracing::{Event, Subscriber};
use tracing_subscriber::Layer;
use tracing_subscriber::fmt::format::Writer;
use tracing_subscriber::fmt::{FmtContext, FormatEvent, FormatFields, MakeWriter};
use tracing_subscriber::registry::LookupSpan;

use bowerbird_http::redact_names;

/// One JSON object per line, with the code location and the build.
pub(crate) fn json_layer<S, W>(writer: W, commit: &str) -> impl Layer<S> + use<S, W>
where
    S: Subscriber + for<'a> LookupSpan<'a>,
    W: for<'w> MakeWriter<'w> + Send + Sync + 'static,
{
    let build = format!(
        "\"version\":{},\"commit\":{},",
        serde_json::Value::from(env!("CARGO_PKG_VERSION")),
        serde_json::Value::from(commit),
    );
    tracing_subscriber::fmt::layer()
        .json()
        .with_file(true)
        .with_line_number(true)
        .with_writer(writer)
        .map_event_format(|json| WithBuild { json, build })
}

/// The JSON format, with the build's fields spliced in after the opening brace: the
/// formatter has no way to add a fixed field.
struct WithBuild<F> {
    json: F,
    build: String,
}

impl<S, N, F> FormatEvent<S, N> for WithBuild<F>
where
    S: Subscriber + for<'a> LookupSpan<'a>,
    N: for<'a> FormatFields<'a> + 'static,
    F: FormatEvent<S, N>,
{
    fn format_event(
        &self,
        ctx: &FmtContext<'_, S, N>,
        mut writer: Writer<'_>,
        event: &Event<'_>,
    ) -> fmt::Result {
        let mut line = String::new();
        self.json.format_event(ctx, Writer::new(&mut line), event)?;
        match line.strip_prefix('{') {
            Some(rest) => {
                writer.write_char('{')?;
                writer.write_str(&self.build)?;
                writer.write_str(rest)
            }
            // Unreachable: the JSON formatter always opens with `{`.
            None => writer.write_str(&line),
        }
    }
}

/// A panic on any thread or task becomes one ERROR line, in place of the standard
/// library's text. What follows is unchanged: a task's panic ends the task, and one on the
/// main thread ends the process. `Observability::init` installs it; this is public for tests.
pub fn log_panics() {
    std::panic::set_hook(Box::new(|info| {
        let message = info.payload_as_str().unwrap_or("a panic with no message");
        let location = info.location().map(ToString::to_string);
        tracing::error!(
            error = %redact_names(message),
            location = location.as_deref(),
            backtrace = %Backtrace::force_capture(),
            "panicked",
        );
    }));
}

#[cfg(test)]
mod tests {
    use std::io;
    use std::sync::{Arc, Mutex};

    use tracing_subscriber::layer::SubscriberExt as _;

    use super::*;

    #[derive(Clone, Default)]
    struct Lines(Arc<Mutex<Vec<u8>>>);

    impl io::Write for Lines {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn an_error_line_carries_every_documented_field() {
        let lines = Lines::default();
        let writer = lines.clone();
        let subscriber =
            tracing_subscriber::registry().with(json_layer(move || writer.clone(), "abc123"));
        tracing::subscriber::with_default(subscriber, || {
            tracing::error!(
                error = "internal: the disk is gone",
                kind = "internal",
                "x failed"
            );
        });
        let text = String::from_utf8(lines.0.lock().unwrap().clone()).unwrap();
        let line: serde_json::Value = serde_json::from_str(text.trim()).unwrap();
        for field in [
            "/timestamp",
            "/level",
            "/target",
            "/filename",
            "/line_number",
            "/version",
            "/commit",
            "/fields/message",
            "/fields/error",
            "/fields/kind",
        ] {
            assert!(line.pointer(field).is_some(), "{field} in {line}");
        }
        assert_eq!(line["level"], "ERROR");
        assert_eq!(line["commit"], "abc123");
    }
}
