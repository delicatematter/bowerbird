//! Answers handed to a connection and not yet written out. A client that does not read keeps
//! its whole answer in memory: hyper holds the body until its last byte is written. So each
//! answer has a deadline to be written by, and all of them together a bound.

use std::io;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

/// 512 MiB at the default `max_body_bytes`. Honest answers average 12 KB and are written in
/// well under a second, so together they hold a few MB. Past it every new answer is 503: many
/// readers that never read are a flood, and a flood is for the service in front.
const TOTAL_IN_BODIES: u64 = 64;

pub struct Unsent {
    total: u64,
    used: AtomicU64,
    writers: Mutex<Vec<Weak<Mutex<Writer>>>>,
}

/// An answer's part of the bound. It goes back when the answer is written or its connection
/// ends.
pub struct Held {
    unsent: Arc<Unsent>,
    bytes: u64,
    /// On the relay's clock.
    pub deadline: Duration,
}

impl Drop for Held {
    fn drop(&mut self) {
        self.unsent.used.fetch_sub(self.bytes, Ordering::AcqRel);
    }
}

/// Carries a `Held` from the handler to the connection in the response's extensions, which
/// must be `Clone`.
#[derive(Clone)]
pub struct Handover(Arc<Mutex<Option<Held>>>);

impl Handover {
    pub fn new(held: Held) -> Self {
        Self(Arc::new(Mutex::new(Some(held))))
    }

    pub fn take(&self) -> Option<Held> {
        self.0.lock().unwrap_or_else(|p| p.into_inner()).take()
    }
}

/// One connection's answer in progress.
#[derive(Default)]
pub struct Writer {
    held: Option<Held>,
    /// Bytes still to write before `held` goes back.
    left: u64,
    cut: bool,
    waker: Option<Waker>,
}

impl Writer {
    /// Called with the answer before hyper writes it. Its head is written first and is not
    /// counted, so its part goes back a few hundred bytes early: memory, not egress.
    pub fn hold(&mut self, held: Held) {
        self.left = held.bytes;
        self.held = Some(held);
    }

    fn wrote(&mut self, n: usize) {
        self.left = self
            .left
            .saturating_sub(u64::try_from(n).unwrap_or(u64::MAX));
        if self.left == 0 {
            self.held = None;
        }
    }
}

impl Unsent {
    /// Sized from `max_body_bytes`, so the largest answer always fits.
    pub fn new(max_body: u64) -> Arc<Self> {
        Arc::new(Self {
            total: max_body.saturating_mul(TOTAL_IN_BODIES),
            used: AtomicU64::new(0),
            writers: Mutex::new(Vec::new()),
        })
    }

    pub fn bytes(&self) -> u64 {
        self.used.load(Ordering::Acquire)
    }

    /// Room for `bytes` more, or `None` past the bound.
    pub fn take(self: &Arc<Self>, bytes: u64, deadline: Duration) -> Option<Held> {
        self.used
            .try_update(Ordering::AcqRel, Ordering::Acquire, |used| {
                used.checked_add(bytes).filter(|total| *total <= self.total)
            })
            .ok()?;
        Some(Held {
            unsent: self.clone(),
            bytes,
            deadline,
        })
    }

    pub fn writer(&self) -> Arc<Mutex<Writer>> {
        let writer = Arc::new(Mutex::new(Writer::default()));
        self.writers
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .push(Arc::downgrade(&writer));
        writer
    }

    /// Ends every connection whose answer is past its deadline. Returns how many.
    pub fn cut(&self, now: Duration) -> usize {
        // Out of the list's lock before taking each writer's, so accept never waits on a pass.
        let live: Vec<_> = {
            let mut writers = self.writers.lock().unwrap_or_else(|p| p.into_inner());
            writers.retain(|w| w.strong_count() > 0);
            writers.iter().filter_map(Weak::upgrade).collect()
        };
        let mut cut = 0;
        for writer in live {
            let mut writer = writer.lock().unwrap_or_else(|p| p.into_inner());
            if writer.held.as_ref().is_some_and(|h| now >= h.deadline) {
                writer.held = None;
                writer.cut = true;
                cut += 1;
                if let Some(waker) = writer.waker.take() {
                    waker.wake();
                }
            }
        }
        cut
    }
}

/// A connection's stream, counting what is written and failing once the answer is cut.
pub struct Watched<S> {
    inner: S,
    writer: Arc<Mutex<Writer>>,
}

impl<S> Watched<S> {
    pub fn new(inner: S, writer: Arc<Mutex<Writer>>) -> Self {
        Self { inner, writer }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Writer> {
        self.writer.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn after(&self, cx: &Context<'_>, polled: Poll<io::Result<usize>>) -> Poll<io::Result<usize>> {
        let mut writer = self.lock();
        match &polled {
            Poll::Ready(Ok(n)) => writer.wrote(*n),
            Poll::Pending => writer.waker = Some(cx.waker().clone()),
            Poll::Ready(Err(_)) => {}
        }
        polled
    }

    fn cut(&self) -> Option<io::Error> {
        self.lock()
            .cut
            .then(|| io::Error::new(io::ErrorKind::TimedOut, "answer not read by its deadline"))
    }
}

impl<S: AsyncRead + Unpin> AsyncRead for Watched<S> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_read(cx, buf)
    }
}

impl<S: AsyncWrite + Unpin> AsyncWrite for Watched<S> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        if let Some(e) = self.cut() {
            return Poll::Ready(Err(e));
        }
        let polled = Pin::new(&mut self.inner).poll_write(cx, buf);
        self.after(cx, polled)
    }

    fn poll_write_vectored(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bufs: &[io::IoSlice<'_>],
    ) -> Poll<io::Result<usize>> {
        if let Some(e) = self.cut() {
            return Poll::Ready(Err(e));
        }
        let polled = Pin::new(&mut self.inner).poll_write_vectored(cx, bufs);
        self.after(cx, polled)
    }

    fn is_write_vectored(&self) -> bool {
        self.inner.is_write_vectored()
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        if let Some(e) = self.cut() {
            return Poll::Ready(Err(e));
        }
        let polled = Pin::new(&mut self.inner).poll_flush(cx);
        if polled.is_pending() {
            self.lock().waker = Some(cx.waker().clone());
        }
        polled
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_shutdown(cx)
    }
}
