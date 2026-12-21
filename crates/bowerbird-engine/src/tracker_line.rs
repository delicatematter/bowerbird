//! Each Tracker's line of waiting searches (#2940). One search at a Tracker at a time, as
//! when the round searched Jobs one by one, so its Rate limit never queues more than one
//! search and no wait reaches the limiter's bound. The turn goes round the Titles waiting:
//! one Title's many searches never hold another Title's one.

use std::collections::{HashMap, VecDeque};
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use bowerbird_core::id::{IndexerId, TitleId};
use tokio::sync::oneshot;
use tokio::time::Instant;

/// How long a search may hold a turn and still be waiting for the Tracker's pace: past the
/// Rate limit's longest wait and the call itself, it is stuck.
const TURN_AT_MOST: Duration = Duration::from_secs(10 * 60);

#[derive(Default)]
pub(crate) struct TrackerLines(Mutex<HashMap<IndexerId, Line>>);

/// Present while a search holds the Tracker's turn.
struct Line {
    /// The Title the turn was last handed to: it goes after every other Title waiting.
    last: TitleId,
    /// When it was handed.
    since: Instant,
    waiting: VecDeque<(TitleId, VecDeque<oneshot::Sender<()>>)>,
}

/// A search's turn at its Tracker; dropping it passes the turn on.
pub(crate) struct Turn<'a> {
    lines: &'a TrackerLines,
    id: IndexerId,
}

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        self.lines.pass(&self.id);
    }
}

/// Dropped between being handed the turn and taking it, it passes the turn on.
struct Waiting<'a> {
    lines: &'a TrackerLines,
    id: &'a IndexerId,
    granted: Option<oneshot::Receiver<()>>,
}

impl Drop for Waiting<'_> {
    fn drop(&mut self) {
        if let Some(mut granted) = self.granted.take() {
            granted.close();
            if granted.try_recv().is_ok() {
                self.lines.pass(self.id);
            }
        }
    }
}

impl TrackerLines {
    /// Waits until `title`'s search may ask the Tracker `id`.
    pub(crate) async fn turn(&self, id: &IndexerId, title: &TitleId) -> Turn<'_> {
        let granted = {
            let mut lines = self.lines();
            match lines.get_mut(id) {
                None => {
                    let line = Line {
                        last: title.clone(),
                        since: Instant::now(),
                        waiting: VecDeque::new(),
                    };
                    lines.insert(id.clone(), line);
                    None
                }
                Some(line) => {
                    let (send, granted) = oneshot::channel();
                    match line.waiting.iter_mut().find(|(of, _)| of == title) {
                        Some((_, searches)) => searches.push_back(send),
                        None => line
                            .waiting
                            .push_back((title.clone(), VecDeque::from([send]))),
                    }
                    Some(granted)
                }
            }
        };
        let mut waiting = Waiting {
            lines: self,
            id,
            granted,
        };
        if let Some(granted) = waiting.granted.as_mut() {
            // An error is only the line dropped with the Engine: nothing waits behind.
            let _ = granted.await;
        }
        waiting.granted = None;
        Turn {
            lines: self,
            id: id.clone(),
        }
    }

    /// Whether a search of `title` waits in a line, or was handed its turn lately.
    pub(crate) fn paced(&self, title: &TitleId) -> bool {
        (self.lines().values()).any(|line| {
            line.waiting.iter().any(|(of, _)| of == title)
                || (line.last == *title && line.since.elapsed() < TURN_AT_MOST)
        })
    }

    /// Hands the Tracker's turn to the first search still waiting of the next Title round;
    /// with none waiting the line goes.
    fn pass(&self, id: &IndexerId) {
        let mut lines = self.lines();
        let Some(line) = lines.get_mut(id) else {
            return;
        };
        if line.waiting.len() > 1 && line.waiting.front().is_some_and(|(of, _)| *of == line.last) {
            line.waiting.rotate_left(1);
        }
        while let Some((title, mut searches)) = line.waiting.pop_front() {
            while let Some(send) = searches.pop_front() {
                if send.send(()).is_ok() {
                    if !searches.is_empty() {
                        line.waiting.push_back((title.clone(), searches));
                    }
                    line.last = title;
                    line.since = Instant::now();
                    return;
                }
            }
        }
        lines.remove(id);
    }

    fn lines(&self) -> MutexGuard<'_, HashMap<IndexerId, Line>> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    /// Three searches of one Title wait behind a running one, then a second Title's: the
    /// second Title goes next, not after the three. A search dropped while it waits does not
    /// stall the line.
    /// Mutation: `pass` without its rotation: A goes again before B.
    #[tokio::test]
    async fn the_turn_goes_round_the_titles_and_a_dropped_search_passes_it_on() {
        let lines = Arc::new(TrackerLines::default());
        let tracker = IndexerId::new("paced");
        let (a, b) = (TitleId::generate(), TitleId::generate());
        let first = lines.turn(&tracker, &a).await;
        let order = Arc::new(Mutex::new(Vec::new()));
        let mut waiting = Vec::new();
        for (n, title) in [(1, &a), (2, &a), (3, &a), (4, &b)] {
            let (lines, tracker, title, order) =
                (lines.clone(), tracker.clone(), title.clone(), order.clone());
            waiting.push(tokio::spawn(async move {
                let _turn = lines.turn(&tracker, &title).await;
                order.lock().unwrap().push(n);
                tokio::task::yield_now().await;
            }));
            tokio::task::yield_now().await;
        }
        waiting.remove(1).abort();
        drop(first);
        for search in waiting {
            let _ = search.await;
        }
        assert_eq!(*order.lock().unwrap(), [4, 1, 3]);
        let again =
            tokio::time::timeout(std::time::Duration::from_secs(1), lines.turn(&tracker, &a));
        assert!(again.await.is_ok(), "the line is free");
    }
}
