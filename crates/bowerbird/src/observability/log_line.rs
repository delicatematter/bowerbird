//! The JSON log line a log reader can forward: fields in docs/architecture/observability.md.

use std::backtrace::Backtrace;
use std::fmt;

use serde_json::{Map, Value};
use tracing::field::{Field, Visit};
use tracing::{Event, Subscriber};
use tracing_subscriber::Layer;
use tracing_subscriber::fmt::format::{Format, JsonFields, Writer};
use tracing_subscriber::fmt::time::{FormatTime as _, SystemTime};
use tracing_subscriber::fmt::{FmtContext, FormatEvent, FormatFields, FormattedFields, MakeWriter};
use tracing_subscriber::registry::LookupSpan;

use bowerbird_http::{redact_header, redact_names};

/// The panic hook's target. The filter always passes it and the line says `FATAL`.
pub(crate) const PANIC_TARGET: &str = "bowerbird::panic";

/// One JSON object per line. Public for tests.
pub fn json_layer<S, W>(writer: W, commit: &str) -> impl Layer<S> + use<S, W>
where
    S: Subscriber + for<'a> LookupSpan<'a>,
    W: for<'w> MakeWriter<'w> + Send + Sync + 'static,
{
    tracing_subscriber::fmt::layer()
        .fmt_fields(JsonFields::new())
        .event_format(Line {
            commit: commit.to_owned(),
        })
        .with_writer(writer)
}

/// The library's JSON format nests fields and has its own names: this writes
/// OpenTelemetry's, flat.
struct Line {
    commit: String,
}

impl<S> FormatEvent<S, JsonFields> for Line
where
    S: Subscriber + for<'a> LookupSpan<'a>,
{
    fn format_event(
        &self,
        ctx: &FmtContext<'_, S, JsonFields>,
        mut writer: Writer<'_>,
        event: &Event<'_>,
    ) -> fmt::Result {
        let mut line = Map::new();
        // Outer spans first, so an inner span's field or the event's wins.
        for span in ctx
            .event_scope()
            .into_iter()
            .flat_map(|scope| scope.from_root())
        {
            let extensions = span.extensions();
            let stored = extensions.get::<FormattedFields<JsonFields>>();
            if let Some(Ok(Value::Object(fields))) = stored.map(|f| serde_json::from_str(f)) {
                line.extend(fields);
            }
        }
        event.record(&mut Fields(&mut line));
        let metadata = event.metadata();
        let mut timestamp = String::new();
        SystemTime.format_time(&mut Writer::new(&mut timestamp))?;
        let level = match metadata.target() {
            PANIC_TARGET => "FATAL",
            _ => metadata.level().as_str(),
        };
        for (name, value) in &mut line {
            if let Value::String(text) = value {
                *text = redact_header(name, text);
            }
        }
        line.insert("timestamp".to_owned(), timestamp.into());
        line.insert("level".to_owned(), level.into());
        // A panic's hook names where the panic was.
        if let Some(file) = metadata.file() {
            line.entry("code.file.path").or_insert(file.into());
        }
        if let Some(number) = metadata.line() {
            line.entry("code.line.number").or_insert(number.into());
        }
        line.insert("service.name".to_owned(), "bowerbird".into());
        line.insert(
            "service.version".to_owned(),
            bowerbird_metadata_api::metadata_types::build::version().into(),
        );
        line.insert("commit".to_owned(), self.commit.as_str().into());
        let text = serde_json::to_string(&line).map_err(|_| fmt::Error)?;
        writeln!(writer, "{text}")
    }
}

/// The library's text lines for a terminal, each redacted as [`Line`]'s fields are.
pub(crate) fn text_layer<S, W>(writer: W) -> impl Layer<S> + use<S, W>
where
    S: Subscriber + for<'a> LookupSpan<'a>,
    W: for<'w> MakeWriter<'w> + Send + Sync + 'static,
{
    tracing_subscriber::fmt::layer()
        .event_format(RedactedText(Format::default()))
        .with_writer(writer)
}

struct RedactedText(Format);

impl<S, N> FormatEvent<S, N> for RedactedText
where
    S: Subscriber + for<'a> LookupSpan<'a>,
    N: for<'w> FormatFields<'w> + 'static,
{
    fn format_event(
        &self,
        ctx: &FmtContext<'_, S, N>,
        mut writer: Writer<'_>,
        event: &Event<'_>,
    ) -> fmt::Result {
        let mut line = String::new();
        let format = self.0.clone().with_ansi(writer.has_ansi_escapes());
        format.format_event(ctx, Writer::new(&mut line), event)?;
        writer.write_str(&redact_names(&line))
    }
}

/// An event's fields as JSON values, `error` under OpenTelemetry's name.
struct Fields<'a>(&'a mut Map<String, Value>);

impl Fields<'_> {
    fn insert(&mut self, field: &Field, value: Value) {
        let name = match field.name() {
            "error" => "exception.message",
            name => name,
        };
        self.0.insert(name.to_owned(), value);
    }
}

impl Visit for Fields<'_> {
    fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
        self.insert(field, format!("{value:?}").into());
    }

    fn record_str(&mut self, field: &Field, value: &str) {
        self.insert(field, value.into());
    }

    fn record_i64(&mut self, field: &Field, value: i64) {
        self.insert(field, value.into());
    }

    fn record_u64(&mut self, field: &Field, value: u64) {
        self.insert(field, value.into());
    }

    fn record_f64(&mut self, field: &Field, value: f64) {
        self.insert(field, value.into());
    }

    fn record_bool(&mut self, field: &Field, value: bool) {
        self.insert(field, value.into());
    }
}

/// A panic on any thread or task becomes one FATAL line, in place of the standard library's
/// text. What follows is unchanged: a task's panic ends the task, and one on the main thread
/// ends the process. `Observability::init` installs it; this is public for tests.
pub fn log_panics() {
    std::panic::set_hook(Box::new(|info| {
        let message = info.payload_as_str().unwrap_or("a panic with no message");
        let location = info.location();
        // Braces: after `target:` the macro reads a leading string as the message.
        tracing::error!(
            target: PANIC_TARGET,
            {
                "exception.type" = "panic",
                "exception.message" = message,
                "exception.stacktrace" = %Backtrace::force_capture(),
                "code.file.path" = location.map(|l| l.file()),
                "code.line.number" = location.map(|l| l.line()),
            },
            "panicked",
        );
    }));
}

#[cfg(test)]
mod tests {
    use std::io;
    use std::sync::{Arc, Mutex};

    use serde_json::json;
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

    fn written<L>(layer: impl FnOnce(Lines) -> L, log: impl FnOnce()) -> String
    where
        L: Layer<tracing_subscriber::Registry> + Send + Sync,
    {
        let lines = Lines::default();
        let subscriber = tracing_subscriber::registry().with(layer(lines.clone()));
        tracing::subscriber::with_default(subscriber, log);
        String::from_utf8(lines.0.lock().unwrap().clone()).unwrap()
    }

    fn line(log: impl FnOnce()) -> Value {
        let text = written(|lines| json_layer(move || lines.clone(), "abc123"), log);
        serde_json::from_str(text.trim()).unwrap()
    }

    #[test]
    fn an_info_line_carries_the_service_and_the_span() {
        let line = line(|| {
            let _span = tracing::info_span!("operation", operation = "wants_add").entered();
            tracing::info!(want_id = 7, "added");
        });
        for (field, value) in [
            ("level", json!("INFO")),
            ("message", json!("added")),
            ("want_id", json!(7)),
            ("operation", json!("wants_add")),
            ("code.file.path", json!(file!())),
            ("service.name", json!("bowerbird")),
            (
                "service.version",
                json!(bowerbird_metadata_api::metadata_types::build::version()),
            ),
            ("commit", json!("abc123")),
        ] {
            assert_eq!(line[field], value, "{field} in {line}");
        }
        assert!(line["code.line.number"].is_u64(), "{line}");
        assert!(line["timestamp"].as_str().unwrap().ends_with('Z'), "{line}");
    }

    #[test]
    fn an_error_line_carries_its_exception() {
        let line = line(|| {
            tracing::error!(
                error = "internal: the disk is gone",
                "exception.type" = "internal",
                "x failed"
            );
        });
        assert_eq!(line["level"], "ERROR");
        assert_eq!(line["exception.message"], "internal: the disk is gone");
        assert_eq!(line["exception.type"], "internal");
        assert_eq!(line.get("error"), None, "{line}");
    }

    /// A site's or a library's own text, which no type of ours holds.
    #[test]
    fn a_secret_in_any_field_or_span_is_redacted_in_both_formats() {
        let log = || {
            let _span =
                tracing::info_span!("fetch", url = "https://t/rss?passkey=made-up-1").entered();
            tracing::warn!(
                error = "got https://t/dl?apikey=made-up-2&id=7",
                "sent {}",
                r#"{"token":"made-up-3"}"#
            );
        };
        for text in [
            written(|lines| json_layer(move || lines.clone(), "abc123"), log),
            written(|lines| text_layer(move || lines.clone()), log),
        ] {
            assert!(!text.contains("made-up"), "{text}");
            assert_eq!(text.matches(bowerbird_http::REDACTED).count(), 3, "{text}");
            assert!(text.contains("id=7"), "{text}");
        }
        let named = line(|| tracing::info!(password = "made-up", "in"));
        assert_eq!(named["password"], bowerbird_http::REDACTED);
    }
}
