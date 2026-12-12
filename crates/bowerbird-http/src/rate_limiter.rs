use std::collections::HashMap;
use std::fmt;
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use bowerbird_core::id::IndexerId;
use bowerbird_core::plugin::MetadataSourceName;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tokio::time::Instant;

use crate::lock_or_reset;

/// The longest a service's Retry-After is obeyed: past it, one call an hour asks again.
pub(crate) const MAX_PAUSE: Duration = Duration::from_secs(60 * 60);

/// A 429 with no Retry-After leaves the service alone this long.
const DEFAULT_PAUSE: Duration = Duration::from_secs(60);

/// How often one service may be called. 0 in either field counts as 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RateLimit {
    /// Requests a minute, on average.
    pub per_minute: u32,
    /// Requests that may go at once after a quiet spell.
    pub burst: u32,
}

impl RateLimit {
    /// What an Indexer without its own `rate_limit` gets.
    pub const INDEXER: Self = Self {
        per_minute: 10,
        burst: 5,
    };

    fn interval(self) -> Duration {
        Duration::from_secs(60) / self.per_minute.max(1)
    }

    fn tolerance(self) -> Duration {
        self.interval() * (self.burst.max(1) - 1)
    }
}

/// Which service a rate limit counts calls to.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum RateLimitKey {
    Indexer(IndexerId),
    Tmdb,
    /// Skyhook or Radarr's metadata service. TMDB keeps its own key.
    Metadata(MetadataSourceName),
    /// A Takeover source, by its display name: `Radarr`, `Sonarr`.
    Takeover(&'static str),
}

impl RateLimitKey {
    pub fn indexer(id: &IndexerId) -> Self {
        Self::Indexer(id.clone())
    }

    pub fn tmdb() -> Self {
        Self::Tmdb
    }

    /// A call that could not go at once: it queued, or was refused while paused.
    fn count_wait(&self) {
        match self {
            Self::Indexer(id) => {
                metrics::counter!("bowerbird_indexer_rate_limit_waits_total", "indexer" => id.to_string())
                    .increment(1);
            }
            Self::Tmdb => metrics::counter!("bowerbird_tmdb_rate_limit_waits_total").increment(1),
            Self::Metadata(source) => {
                metrics::counter!("bowerbird_metadata_rate_limit_waits_total", "source" => source.as_str())
                    .increment(1);
            }
            Self::Takeover(source) => {
                // A label is one lowercase word, as the source's settings key spells it.
                let source = source.to_ascii_lowercase();
                metrics::counter!("bowerbird_takeover_rate_limit_waits_total", "source" => source)
                    .increment(1);
            }
        }
    }

    pub fn takeover(source: &'static str) -> Self {
        Self::Takeover(source)
    }

    /// Services that publish no limit of their own: a 5xx pauses them as a 429 would,
    /// so a struggling one is not asked again at once.
    pub(crate) fn backs_off_on_server_error(&self) -> bool {
        matches!(self, Self::Metadata(_))
    }

    /// Radarr and Sonarr run on the person's own network: their Rate limit alone paces
    /// them, without the per-host interval, which would hold a Takeover of 150 shows to a
    /// minute.
    pub(crate) fn own_network(&self) -> bool {
        matches!(self, Self::Takeover(_))
    }
}

impl fmt::Display for RateLimitKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Indexer(id) => write!(f, "Indexer {id}"),
            Self::Tmdb => f.write_str("TMDB"),
            Self::Metadata(source) => f.write_str(source.label()),
            Self::Takeover(source) => f.write_str(source),
        }
    }
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum RateLimitError {
    #[error("{key} asked Bowerbird to wait; it is left alone for another {}s", .wait.as_secs().max(1))]
    Paused { key: RateLimitKey, wait: Duration },
    #[error(
        "{key}: the next free turn is {}s away, past the {}s a call waits",
        .wait.as_secs(),
        .max_wait.as_secs()
    )]
    QueueTooLong {
        key: RateLimitKey,
        wait: Duration,
        max_wait: Duration,
    },
}

/// Per service, in memory: a token bucket kept as the time the next call is due (GCRA).
/// Callers take turns in arrival order.
pub(crate) struct RateLimiter {
    default: RateLimit,
    max_wait: Duration,
    services: Mutex<HashMap<RateLimitKey, Service>>,
}

enum Waited {
    Yes,
    No,
}

struct Service {
    limit: RateLimit,
    /// The next call's time at the steady rate; the burst lets it go up to `tolerance` early.
    due: Instant,
    paused_until: Option<Instant>,
}

impl RateLimiter {
    pub(crate) fn new(default: RateLimit, max_wait: Duration) -> Self {
        Self {
            default,
            max_wait,
            services: Mutex::default(),
        }
    }

    /// `None` puts the service back on the default.
    pub(crate) fn set_limit(&self, key: &RateLimitKey, limit: Option<RateLimit>) {
        let limit = limit.unwrap_or(self.default);
        let now = Instant::now();
        self.services()
            .entry(key.clone())
            .or_insert_with(|| Service::new(limit, now))
            .limit = limit;
    }

    pub(crate) fn limit(&self, key: &RateLimitKey) -> RateLimit {
        self.services()
            .get(key)
            .map_or(self.default, |service| service.limit)
    }

    /// Waits for `key`'s turn; refuses at once while it is paused or the wait is too long.
    pub(crate) async fn wait_turn(&self, key: &RateLimitKey) -> Result<(), RateLimitError> {
        let result = self.take_turn(key).await;
        if !matches!(result, Ok(Waited::No)) {
            key.count_wait();
        }
        result.map(|_| ())
    }

    async fn take_turn(&self, key: &RateLimitKey) -> Result<Waited, RateLimitError> {
        let (slot, waited) = {
            let now = Instant::now();
            let mut services = self.services();
            let service = services
                .entry(key.clone())
                .or_insert_with(|| Service::new(self.default, now));
            service.check_pause(key, now)?;
            let due = service.due.max(now);
            let slot = due
                .checked_sub(service.limit.tolerance())
                .map_or(now, |slot| slot.max(now));
            let wait = slot - now;
            if wait > self.max_wait {
                return Err(RateLimitError::QueueTooLong {
                    key: key.clone(),
                    wait,
                    max_wait: self.max_wait,
                });
            }
            // Taken now: a caller dropped while it sleeps gives up its turn, never hands
            // it on, so the error is always toward fewer calls.
            service.due = due + service.limit.interval();
            (slot, if slot > now { Waited::Yes } else { Waited::No })
        };
        tokio::time::sleep_until(slot).await;
        // A 429 may have come back while this call queued.
        let now = Instant::now();
        if let Some(service) = self.services().get(key) {
            service.check_pause(key, now)?;
        }
        Ok(waited)
    }

    /// Leaves `key` alone for `wait`, capped at [`MAX_PAUSE`]; `None` is the default pause.
    pub(crate) fn pause(&self, key: &RateLimitKey, wait: Option<Duration>) -> RateLimitError {
        let wait = wait.unwrap_or(DEFAULT_PAUSE).min(MAX_PAUSE);
        let now = Instant::now();
        let mut services = self.services();
        let service = services
            .entry(key.clone())
            .or_insert_with(|| Service::new(self.default, now));
        let until = now + wait;
        service.paused_until = Some(service.paused_until.map_or(until, |p| p.max(until)));
        RateLimitError::Paused {
            key: key.clone(),
            wait,
        }
    }

    fn services(&self) -> MutexGuard<'_, HashMap<RateLimitKey, Service>> {
        lock_or_reset(&self.services)
    }
}

impl Service {
    fn new(limit: RateLimit, now: Instant) -> Self {
        Self {
            limit,
            due: now,
            paused_until: None,
        }
    }

    fn check_pause(&self, key: &RateLimitKey, now: Instant) -> Result<(), RateLimitError> {
        match self.paused_until {
            Some(until) if until > now => Err(RateLimitError::Paused {
                key: key.clone(),
                wait: until - now,
            }),
            _ => Ok(()),
        }
    }
}

/// Retry-After as delta-seconds or an HTTP-date. `None` when absent or unreadable.
pub(crate) fn retry_after(value: &str) -> Option<Duration> {
    let value = value.trim();
    if let Ok(seconds) = value.parse::<u64>() {
        return Some(Duration::from_secs(seconds));
    }
    let at = jiff::fmt::rfc2822::parse(value).ok()?.timestamp();
    let wait = at.duration_since(jiff::Timestamp::now());
    Some(Duration::try_from(wait).unwrap_or(Duration::ZERO))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    fn limiter(limit: RateLimit) -> Arc<RateLimiter> {
        Arc::new(RateLimiter::new(limit, Duration::from_secs(24 * 60 * 60)))
    }

    fn key(name: &str) -> RateLimitKey {
        RateLimitKey::indexer(&IndexerId::new(name))
    }

    /// Each call's start, in seconds from the first, for `count` calls asked at once.
    async fn starts(limiter: &Arc<RateLimiter>, key: &RateLimitKey, count: usize) -> Vec<u64> {
        let start = Instant::now();
        let mut tasks = Vec::new();
        for _ in 0..count {
            let limiter = Arc::clone(limiter);
            let key = key.clone();
            tasks.push(tokio::spawn(async move {
                limiter.wait_turn(&key).await.unwrap();
                (Instant::now() - start).as_secs()
            }));
        }
        let mut starts = Vec::new();
        for task in tasks {
            starts.push(task.await.unwrap());
        }
        starts
    }

    #[tokio::test(start_paused = true)]
    async fn a_hundred_searches_at_once_leave_at_the_configured_rate() {
        let limit = RateLimit {
            per_minute: 10,
            burst: 5,
        };
        let limiter = limiter(limit);
        let starts = starts(&limiter, &key("a"), 100).await;
        let expected: Vec<u64> = (0..100u64).map(|n| n.saturating_sub(4) * 6).collect();
        assert_eq!(starts, expected, "five at once, then one every six seconds");
    }

    #[tokio::test(start_paused = true)]
    async fn two_indexers_do_not_slow_each_other() {
        let limiter = limiter(RateLimit {
            per_minute: 1,
            burst: 1,
        });
        let (a, b) = (key("a"), key("b"));
        let (a, b) = tokio::join!(starts(&limiter, &a, 3), starts(&limiter, &b, 3));
        assert_eq!(a, [0, 60, 120]);
        assert_eq!(b, [0, 60, 120], "b keeps its own pace beside a");
    }

    #[tokio::test(start_paused = true)]
    async fn a_pause_is_honoured_until_it_ends_and_spares_other_services() {
        let limiter = limiter(RateLimit::INDEXER);
        let busy = key("busy");
        limiter.pause(&busy, Some(Duration::from_secs(120)));
        let refused = limiter.wait_turn(&busy).await.unwrap_err();
        assert!(
            matches!(refused, RateLimitError::Paused { wait, .. } if wait == Duration::from_secs(120)),
            "{refused:?}"
        );
        limiter.wait_turn(&key("other")).await.unwrap();

        tokio::time::advance(Duration::from_secs(119)).await;
        assert!(limiter.wait_turn(&busy).await.is_err(), "still paused");
        tokio::time::advance(Duration::from_secs(1)).await;
        limiter.wait_turn(&busy).await.unwrap();
    }

    #[tokio::test(start_paused = true)]
    async fn a_pause_is_capped_and_a_queued_call_sees_it() {
        let limiter = limiter(RateLimit {
            per_minute: 1,
            burst: 1,
        });
        let a = key("a");
        limiter.wait_turn(&a).await.unwrap();
        let queued = {
            let limiter = Arc::clone(&limiter);
            let a = a.clone();
            tokio::spawn(async move { limiter.wait_turn(&a).await })
        };
        tokio::task::yield_now().await;
        let paused = limiter.pause(&a, Some(Duration::from_secs(7 * 24 * 60 * 60)));
        assert_eq!(
            paused,
            RateLimitError::Paused {
                key: a,
                wait: MAX_PAUSE
            }
        );
        assert!(queued.await.unwrap().is_err(), "queued before the 429");
    }

    #[tokio::test(start_paused = true)]
    async fn a_wait_past_the_bound_names_the_service_and_the_wait() {
        let limiter = RateLimiter::new(
            RateLimit {
                per_minute: 1,
                burst: 1,
            },
            Duration::from_secs(90),
        );
        let a = key("a");
        limiter.wait_turn(&a).await.unwrap();
        // The second call is due in 60s and waits; the third would wait 120s.
        let second = limiter.wait_turn(&a);
        let third = async {
            tokio::task::yield_now().await;
            limiter.wait_turn(&a).await
        };
        let (second, third) = tokio::join!(second, third);
        second.unwrap();
        assert_eq!(
            third.unwrap_err().to_string(),
            "Indexer a: the next free turn is 120s away, past the 90s a call waits"
        );
    }

    #[test]
    fn retry_after_reads_seconds_and_dates() {
        assert_eq!(retry_after(" 120 "), Some(Duration::from_secs(120)));
        assert_eq!(
            retry_after("Sun, 06 Nov 1994 08:49:37 GMT"),
            Some(Duration::ZERO),
            "a date in the past"
        );
        let later = jiff::Timestamp::now() + jiff::SignedDuration::from_secs(600);
        let header = jiff::fmt::rfc2822::DateTimePrinter::new()
            .timestamp_to_rfc9110_string(&later)
            .unwrap();
        let wait = retry_after(&header).unwrap();
        assert!(wait > Duration::from_secs(590), "{header}: {wait:?}");
        assert_eq!(retry_after("soon"), None);
    }
}
