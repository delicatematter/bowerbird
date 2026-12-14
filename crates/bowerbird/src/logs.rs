//! Log capture for tests: one global subscriber that writes to the capturing thread.
//!
//! Not a per-test `set_default` (#1088): tracing caches a callsite's interest when any
//! thread first hits it. A test thread with no subscriber caches it as never, and the
//! capturing test loses its line.

use std::cell::RefCell;
use std::io;
use std::marker::PhantomData;
use std::sync::Once;

thread_local! {
    static CAPTURED: RefCell<Option<Vec<u8>>> = const { RefCell::new(None) };
}

/// [`crate::try_app_in`] calls it first, so every callsite an app reaches is first hit after
/// the global subscriber exists.
pub(crate) fn install() {
    static INSTALL: Once = Once::new();
    INSTALL.call_once(|| {
        let subscriber = tracing_subscriber::fmt()
            .with_writer(|| ThreadWriter)
            .with_ansi(false)
            .finish();
        tracing::subscriber::set_global_default(subscriber).expect("the only global subscriber");
    });
}

/// Every log line this thread writes between `capture` and `finish`, as the console and
/// Sentry get them. Not `Send`: the capture is per thread.
pub(crate) struct Logs(PhantomData<*const ()>);

impl Logs {
    pub(crate) fn capture() -> Self {
        install();
        CAPTURED.with(|captured| *captured.borrow_mut() = Some(Vec::new()));
        Self(PhantomData)
    }

    pub(crate) fn finish(self) -> String {
        let bytes = CAPTURED.with(|captured| captured.borrow_mut().take().expect("capturing"));
        String::from_utf8_lossy(&bytes).into_owned()
    }
}

struct ThreadWriter;

impl io::Write for ThreadWriter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        CAPTURED.with(|captured| {
            if let Some(buffer) = captured.borrow_mut().as_mut() {
                buffer.extend_from_slice(bytes);
            }
        });
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
