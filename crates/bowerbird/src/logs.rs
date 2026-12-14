//! Log capture for tests: one global subscriber that writes to the capturing thread.
//!
//! Not a per-test `set_default` (#1088): tracing caches a callsite's interest when any
//! thread first hits it. A test thread with no subscriber caches it as never, and the
//! capturing test loses its line. The level is the capturing thread's, so the filter is
//! asked at every event rather than cached per callsite.

use std::cell::RefCell;
use std::io;
use std::marker::PhantomData;
use std::sync::Once;

use tracing::Level;
use tracing::subscriber::Interest;
use tracing_subscriber::layer::SubscriberExt as _;
use tracing_subscriber::{Layer as _, filter};

thread_local! {
    static CAPTURED: RefCell<Option<(Level, Vec<u8>)>> = const { RefCell::new(None) };
}

/// [`crate::try_app_in`] calls it first, so every callsite an app reaches is first hit after
/// the global subscriber exists.
pub(crate) fn install() {
    static INSTALL: Once = Once::new();
    INSTALL.call_once(|| {
        let captured = filter::dynamic_filter_fn(|metadata, _| {
            let Some(level) = CAPTURED.with(|captured| captured.borrow().as_ref().map(|c| c.0))
            else {
                return false;
            };
            // Dependencies stay at INFO: their DEBUG would drown ours.
            let level = if metadata.target().starts_with("bowerbird") {
                level
            } else {
                level.min(Level::INFO)
            };
            *metadata.level() <= level
        })
        .with_callsite_filter(|_| Interest::sometimes());
        let layer = tracing_subscriber::fmt::layer()
            .with_writer(|| ThreadWriter)
            .with_ansi(false)
            .with_filter(captured);
        let subscriber = tracing_subscriber::registry().with(layer);
        tracing::subscriber::set_global_default(subscriber).expect("the only global subscriber");
    });
}

/// Every log line this thread writes between `capture` and `finish`, as the console gets
/// them. Not `Send`: the capture is per thread.
pub(crate) struct Logs(PhantomData<*const ()>);

impl Logs {
    /// At INFO, the level a start runs at.
    pub(crate) fn capture() -> Self {
        Self::capture_at(Level::INFO)
    }

    pub(crate) fn capture_at(level: Level) -> Self {
        install();
        CAPTURED.with(|captured| *captured.borrow_mut() = Some((level, Vec::new())));
        Self(PhantomData)
    }

    pub(crate) fn finish(self) -> String {
        let (_, bytes) = CAPTURED.with(|captured| captured.borrow_mut().take().expect("capturing"));
        String::from_utf8_lossy(&bytes).into_owned()
    }
}

struct ThreadWriter;

impl io::Write for ThreadWriter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        CAPTURED.with(|captured| {
            if let Some((_, buffer)) = captured.borrow_mut().as_mut() {
                buffer.extend_from_slice(bytes);
            }
        });
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
