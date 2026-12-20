//! Its own binary: the panic hook is process-wide and would swallow other tests' panics.
#![allow(clippy::unwrap_used, reason = "a failure should be loud")]

use std::io;
use std::sync::{Arc, Mutex};

use tracing_subscriber::layer::SubscriberExt as _;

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
fn a_panicking_task_is_one_fatal_line() {
    let lines = Lines::default();
    let writer = lines.clone();
    let subscriber = tracing_subscriber::registry().with(bowerbird::observability::json_layer(
        move || writer.clone(),
        "abc123",
    ));
    let _default = tracing::subscriber::set_default(subscriber);
    bowerbird::observability::log_panics();
    // One thread, so the task panics where the subscriber is set.
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let joined = runtime.block_on(async {
        tokio::spawn(async { panic!("reading https://tracker.test/rss?passkey=s3cret") }).await
    });
    // The standard hook back, so a failed assert below shows its message.
    drop(std::panic::take_hook());
    assert!(joined.unwrap_err().is_panic());

    let text = String::from_utf8(lines.0.lock().unwrap().clone()).unwrap();
    let lines: Vec<serde_json::Value> = text
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let [line] = lines.as_slice() else {
        panic!("one line: {text}");
    };
    assert_eq!(line["level"], "FATAL");
    assert_eq!(line["exception.type"], "panic");
    assert_eq!(
        line["exception.message"],
        "reading https://tracker.test/rss?passkey=REDACTED"
    );
    assert_eq!(line["code.file.path"], file!(), "where it panicked: {line}");
    assert!(
        line["exception.stacktrace"]
            .as_str()
            .unwrap()
            .contains("a_panicking_task_is_one_fatal_line"),
        "{line}"
    );
}
