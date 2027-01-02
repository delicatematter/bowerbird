use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use bowerbird_core::id::TrackerId;
use bowerbird_core::plugin::MetadataSourceName;
use bowerbird_core::{Frequency, Span, ValidationError, date, duration_words};
use schemars::JsonSchema;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value};
use tokio::time::Instant;

use crate::lock_or_reset;

/// How long a service that asked for a pause is left alone.
struct PauseBounds {
    /// Also the pause of one that names no wait.
    least: Duration,
    /// The longest a Retry-After is obeyed: past it, one call asks again.
    most: Duration,
    /// Raises a shorter wait the service names to `least`.
    raised: bool,
}

const TRACKER_PAUSE: PauseBounds = PauseBounds {
    least: Duration::from_secs(10 * 60),
    most: Duration::from_secs(6 * 60 * 60),
    raised: true,
};

const SERVICE_PAUSE: PauseBounds = PauseBounds {
    least: Duration::from_secs(60),
    most: Duration::from_secs(60 * 60),
    raised: false,
};

/// How often one service may be called. A count of 0 counts as 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(extend("x-order" = ["calls", "at_once"]))]
pub struct RateLimit {
    /// Calls a minute or an hour on average, like 10/m or 100/h.
    ///
    /// Any more wait their turn.
    #[serde(deserialize_with = "per_minute_or_hour")]
    #[schemars(extend("pattern" = "^[0-9]+/1?[mh]$"))]
    pub calls: Frequency,
    /// How many calls may go at once after a quiet spell.
    ///
    /// Then `calls` slows them down.
    #[schemars(example = 5)]
    pub at_once: u32,
}

fn per_minute_or_hour<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Frequency, D::Error> {
    let calls = Frequency::deserialize(deserializer)?;
    if [Span::minutes(1), Span::hours(1)].contains(&calls.per()) {
        Ok(calls)
    } else {
        Err(serde::de::Error::custom(
            "a count per minute or per hour, like 10/m or 100/h",
        ))
    }
}

impl RateLimit {
    /// What a Tracker gets when neither it nor its Adapter sets a `rate_limit`.
    pub const TRACKER: Self = Self::per_minute(10, 5);

    pub const fn per_minute(calls: u32, at_once: u32) -> Self {
        Self {
            calls: Frequency::new(calls, Span::minutes(1)),
            at_once,
        }
    }

    /// Refuses a count of 0, which would act as 1, at its key under `key`. An unchanged
    /// limit is not checked.
    pub fn check_saved(key: &str, limit: Option<Self>, was: Option<Self>) -> Vec<ValidationError> {
        let Some(limit) = limit.filter(|_| limit != was) else {
            return Vec::new();
        };
        [("calls", limit.calls.count()), ("at_once", limit.at_once)]
            .into_iter()
            .filter(|(_, count)| *count == 0)
            .map(|(inner, _)| {
                ValidationError::new(format!("{key}.{inner}"), "a whole number, at least 1")
            })
            .collect()
    }

    /// For a config patch: takes the daily limit out of `item`'s `rate_limit`, and writes its
    /// `calls` over another length of time as the same rate per minute or per hour.
    pub fn migrate(item: &mut Map<String, Value>) -> Result<(), String> {
        let Some(limit) = item.get_mut("rate_limit").and_then(Value::as_object_mut) else {
            return Ok(());
        };
        limit.remove("daily");
        let Some(calls) = limit.get_mut("calls") else {
            return Ok(());
        };
        let old: Frequency = (calls.as_str().and_then(|text| text.parse().ok()))
            .ok_or_else(|| format!("rate_limit.calls: cannot read {calls}"))?;
        let was = old.per().to_std().as_secs_f64();
        let (per, seconds) = if was < 60.0 {
            (Span::minutes(1), 60.0)
        } else {
            (Span::hours(1), 3600.0)
        };
        if ![Span::minutes(1), Span::hours(1)].contains(&old.per()) {
            let count = (f64::from(old.count()) * seconds / was).round().max(1.0);
            // `as` stops at the most a `u32` holds.
            *calls = Frequency::new(count as u32, per).to_string().into();
        }
        Ok(())
    }

    fn interval(self) -> Duration {
        self.calls.per().to_std() / self.calls.count().max(1)
    }

    fn tolerance(self) -> Duration {
        self.interval().saturating_mul(self.at_once.max(1) - 1)
    }
}

/// Which service a rate limit counts calls to.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum RateLimitKey {
    Tracker(TrackerId),
    Metadata(MetadataSourceName),
    /// A Radarr or Sonarr an Import reads, or the Prowlarr Trackers come from, by its display name.
    Import(&'static str),
    /// One relay address: each is its own server, with its own limits and pauses.
    Relay(String),
}

impl RateLimitKey {
    /// A call that could not go at once: it queued, or was refused while paused.
    fn count_wait(&self) {
        match self {
            Self::Tracker(id) => {
                metrics::counter!("bowerbird_tracker_rate_limit_waits_total", "tracker" => id.to_string())
                    .increment(1);
            }
            Self::Metadata(source) => {
                metrics::counter!("bowerbird_metadata_rate_limit_waits_total", "source" => source.as_str())
                    .increment(1);
            }
            Self::Relay(_) => {
                metrics::counter!("bowerbird_metadata_rate_limit_waits_total", "source" => MetadataSourceName::Relay.as_str())
                    .increment(1);
            }
            // An Import queues on its own pace by design; a wait there is no news.
            Self::Import(_) => {}
        }
    }

    /// Its `service` label: the Tracker's id, the Metadata source's name, the Import
    /// source's in lowercase, or the relay's address.
    pub fn service(&self) -> String {
        match self {
            Self::Tracker(id) => id.to_string(),
            Self::Metadata(source) => source.as_str().to_owned(),
            Self::Import(source) => source.to_ascii_lowercase(),
            Self::Relay(address) => address.clone(),
        }
    }

    /// One Tracker request that went: `outcome` is `ok`, `client_error`, `rate_limited`,
    /// `server_error` or `failed` (no answer).
    pub(crate) fn count_sent(&self, purpose: CallPurpose, outcome: &'static str) {
        if let Self::Tracker(id) = self {
            metrics::counter!("bowerbird_tracker_requests_total", "tracker" => id.to_string(), "purpose" => purpose.as_str(), "outcome" => outcome)
                .increment(1);
        }
    }

    /// A 5xx pauses a Metadata source as a 429 would, so a struggling one is not asked
    /// again at once.
    pub(crate) fn backs_off_on_server_error(&self) -> bool {
        matches!(self, Self::Metadata(_))
    }
}

impl fmt::Display for RateLimitKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            // Its messages stand under its Tracker's name.
            Self::Tracker(_) => f.write_str("The site"),
            Self::Metadata(source) => f.write_str(source.label()),
            Self::Import(source) => f.write_str(source),
            Self::Relay(address) => write!(f, "The relay at {address}"),
        }
    }
}

/// What a Tracker is called for, as `/metrics` counts its requests.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum CallPurpose {
    Search,
    Feed,
    SignIn,
    TorrentFile,
    /// A call to anything but a Tracker, which is not counted by purpose.
    #[default]
    Other,
}

impl CallPurpose {
    fn as_str(self) -> &'static str {
        match self {
            Self::Search => "search",
            Self::Feed => "feed",
            Self::SignIn => "sign_in",
            Self::TorrentFile => "torrent_file",
            Self::Other => "other",
        }
    }
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum RateLimitError {
    #[error("{key} asked Bowerbird to wait; it is left alone for another {}", duration_words((*.wait).max(Duration::from_secs(1))))]
    Paused { key: RateLimitKey, wait: Duration },
    #[error(
        "{key}: the next free turn is {} away, past the {} a call waits",
        duration_words(*.wait),
        duration_words(*.max_wait)
    )]
    QueueTooLong {
        key: RateLimitKey,
        wait: Duration,
        max_wait: Duration,
    },
}

/// Unix seconds; [`date::now_seconds`] but in tests.
pub type Clock = Arc<dyn Fn() -> i64 + Send + Sync>;

/// Per service: a token bucket kept as the time the next call is due (GCRA). Callers take
/// turns in arrival order. In memory alone: a restart starts every service afresh.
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
    /// Pauses in a row, no good answer between them: each is longer than the last.
    refusals: u32,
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

    /// When `key`'s pause ends, Unix seconds; `None` while it is not paused.
    pub(crate) fn paused_until(&self, key: &RateLimitKey) -> Option<i64> {
        let now = Instant::now();
        let until = self.services().get(key)?.paused_until?;
        (until > now).then(|| unix_seconds_after(until - now))
    }

    /// Every service given a limit or called since start.
    pub(crate) fn keys(&self) -> Vec<RateLimitKey> {
        self.services().keys().cloned().collect()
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
            let slot = service.slot(now);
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
            service.due = service.due.max(now) + service.limit.interval();
            (slot, if slot > now { Waited::Yes } else { Waited::No })
        };
        tokio::time::sleep_until(slot).await;
        // A 429 may have come back while this call queued.
        if let Some(service) = self.services().get(key) {
            service.check_pause(key, Instant::now())?;
        }
        Ok(waited)
    }

    /// Until when a call to `key` would be refused, Unix seconds: its pause, or a next free
    /// turn past what a call waits.
    pub(crate) fn held_until(&self, key: &RateLimitKey) -> Option<i64> {
        let paused = self.paused_until(key);
        if paused.is_some() {
            return paused;
        }
        let now = Instant::now();
        let wait = self.services().get(key)?.slot(now) - now;
        (wait > self.max_wait).then(|| unix_seconds_after(wait - self.max_wait))
    }

    /// A good answer from `key`: its next pause starts short again.
    pub(crate) fn answered(&self, key: &RateLimitKey) {
        if let Some(service) = self.services().get_mut(key) {
            service.refusals = 0;
        }
    }

    /// Leaves `key` alone for `wait`, within its [`PauseBounds`]; `None` is the least pause.
    /// A Tracker that refuses again once its pause ended is left alone twice as long each
    /// time, whatever shorter wait it names. Refusals of calls sent together count once.
    pub(crate) fn pause(&self, key: &RateLimitKey, wait: Option<Duration>) -> RateLimitError {
        let bounds = match key {
            RateLimitKey::Tracker(_) => TRACKER_PAUSE,
            _ => SERVICE_PAUSE,
        };
        let mut wait = wait.unwrap_or(bounds.least).min(bounds.most);
        if bounds.raised {
            wait = wait.max(bounds.least);
        }
        let now = Instant::now();
        let mut services = self.services();
        let service = services
            .entry(key.clone())
            .or_insert_with(|| Service::new(self.default, now));
        let again = service.paused_until.is_none_or(|until| until <= now);
        if again {
            service.refusals = service.refusals.saturating_add(1);
        }
        if matches!(key, RateLimitKey::Tracker(_)) && service.refusals > 1 {
            let doubled = 2_u32.saturating_pow(service.refusals - 1);
            wait = wait.max(bounds.least.saturating_mul(doubled).min(bounds.most));
        }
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
            refusals: 0,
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

    /// When a call asked for `now` may go.
    fn slot(&self, now: Instant) -> Instant {
        (self.due.max(now))
            .checked_sub(self.limit.tolerance())
            .map_or(now, |slot| slot.max(now))
    }
}

/// `wait` from now in Unix seconds, rounded up.
fn unix_seconds_after(wait: Duration) -> i64 {
    let seconds = wait.as_secs() + u64::from(wait.subsec_nanos() > 0);
    date::now_seconds().saturating_add_unsigned(seconds)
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
    use super::*;

    fn limiter(limit: RateLimit) -> Arc<RateLimiter> {
        Arc::new(RateLimiter::new(limit, Duration::from_secs(24 * 60 * 60)))
    }

    fn key(name: &str) -> RateLimitKey {
        RateLimitKey::Tracker(TrackerId::new(name))
    }

    #[test]
    fn a_rate_limit_counts_by_the_minute_or_by_the_hour() {
        let read = |calls: &str| {
            serde_json::from_value::<RateLimit>(serde_json::json!({"calls": calls, "at_once": 1}))
        };
        assert_eq!(read("6/m").unwrap(), RateLimit::per_minute(6, 1));
        assert_eq!(read("6/h").unwrap().interval(), Duration::from_secs(600));
        for other in ["1/s", "1/2m", "1000/d"] {
            let refused = read(other).unwrap_err().to_string();
            assert!(refused.contains("per minute or per hour"), "{other}");
        }
    }

    #[test]
    fn an_older_limit_keeps_its_rate_and_loses_its_daily_one() {
        for (old, new) in [
            (
                r#"{"calls": "10/m", "daily": "500/d"}"#,
                r#"{"calls": "10/m"}"#,
            ),
            (r#"{"calls": "1440/d"}"#, r#"{"calls": "60/h"}"#),
            (r#"{"calls": "30/s"}"#, r#"{"calls": "1800/m"}"#),
            (r#"{"calls": "1/2m"}"#, r#"{"calls": "30/h"}"#),
            (r#"{"calls": "2/w"}"#, r#"{"calls": "1/h"}"#),
            (r#"{"at_once": 2}"#, r#"{"at_once": 2}"#),
            ("null", "null"),
        ] {
            let item = |limit| serde_json::from_str(&format!(r#"{{"rate_limit": {limit}}}"#));
            let mut item_now: Map<String, Value> = item(old).unwrap();
            RateLimit::migrate(&mut item_now).unwrap();
            let want: Map<String, Value> = item(new).unwrap();
            assert_eq!(item_now, want, "{old}");
        }
        let mut wrong =
            Map::from_iter([("rate_limit".to_owned(), serde_json::json!({"calls": 7}))]);
        let error = RateLimit::migrate(&mut wrong).unwrap_err();
        assert_eq!(error, "rate_limit.calls: cannot read 7");
    }

    #[test]
    fn a_limit_of_zero_is_refused_and_one_already_saved_stays() {
        let refused = |limit, was| {
            (RateLimit::check_saved("limit", Some(limit), was).into_iter())
                .map(|error| error.field)
                .collect::<Vec<_>>()
        };
        let zeros = RateLimit::per_minute(0, 0);
        assert_eq!(refused(zeros, None), ["limit.calls", "limit.at_once"]);
        assert_eq!(refused(zeros, Some(zeros)), [""; 0]);
        let one_mended = RateLimit::per_minute(0, 5);
        assert_eq!(refused(one_mended, Some(zeros)), ["limit.calls"]);
        assert_eq!(refused(RateLimit::per_minute(1, 1), None), [""; 0]);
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
        let limit = RateLimit::per_minute(10, 5);
        let limiter = limiter(limit);
        let starts = starts(&limiter, &key("a"), 100).await;
        let expected: Vec<u64> = (0..100u64).map(|n| n.saturating_sub(4) * 6).collect();
        assert_eq!(starts, expected, "five at once, then one every six seconds");
    }

    #[tokio::test(start_paused = true)]
    async fn two_trackers_do_not_slow_each_other() {
        let limiter = limiter(RateLimit::per_minute(1, 1));
        let (a, b) = (key("a"), key("b"));
        let (a, b) = tokio::join!(starts(&limiter, &a, 3), starts(&limiter, &b, 3));
        assert_eq!(a, [0, 60, 120]);
        assert_eq!(b, [0, 60, 120], "b keeps its own pace beside a");
    }

    #[tokio::test(start_paused = true)]
    async fn a_pause_is_honored_until_it_ends_and_spares_other_services() {
        let limiter = limiter(RateLimit::TRACKER);
        let busy = key("busy");
        limiter.pause(&busy, Some(Duration::from_secs(1200)));
        let refused = limiter.wait_turn(&busy).await.unwrap_err();
        assert!(
            matches!(refused, RateLimitError::Paused { wait, .. } if wait == Duration::from_secs(1200)),
            "{refused:?}"
        );
        limiter.wait_turn(&key("other")).await.unwrap();

        tokio::time::advance(Duration::from_secs(1199)).await;
        assert!(limiter.wait_turn(&busy).await.is_err(), "still paused");
        tokio::time::advance(Duration::from_secs(1)).await;
        limiter.wait_turn(&busy).await.unwrap();
    }

    /// A site that refuses again once its pause ended is left alone twice as long each
    /// time, to six hours; calls it refused together count once; a good answer starts it short
    /// again. A search is held until then, and by a turn too far away.
    #[tokio::test(start_paused = true)]
    async fn a_refusal_after_a_pause_waits_longer_and_a_good_answer_resets_it() {
        let limiter = limiter(RateLimit::TRACKER);
        let busy = key("busy");
        let left = || limiter.held_until(&busy).unwrap() - date::now_seconds();
        let mut waits = Vec::new();
        for named in [
            None,
            None,
            Some(Duration::from_secs(5)),
            None,
            None,
            None,
            None,
            None,
        ] {
            limiter.pause(&busy, named);
            limiter.pause(&busy, named);
            let wait = left();
            waits.push(wait);
            tokio::time::advance(Duration::from_secs(wait.unsigned_abs())).await;
            assert_eq!(limiter.held_until(&busy), None);
        }
        assert_eq!(waits, [600, 1200, 2400, 4800, 9600, 19_200, 21_600, 21_600]);
        limiter.answered(&busy);
        limiter.pause(&busy, Some(Duration::from_secs(5)));
        assert_eq!(left(), 600, "short again, never under ten minutes");
    }

    /// The next free turn is an hour away and a call waits 5 minutes at most, so a
    /// search is held until 5 minutes before it.
    #[tokio::test(start_paused = true)]
    async fn a_turn_past_the_longest_wait_holds_a_search() {
        let limit = RateLimit {
            calls: Frequency::new(1, Span::hours(1)),
            ..RateLimit::per_minute(1, 1)
        };
        let limiter = Arc::new(RateLimiter::new(limit, Duration::from_secs(300)));
        let slow = key("slow");
        assert_eq!(limiter.held_until(&slow), None);
        limiter.wait_turn(&slow).await.unwrap();
        let until = limiter.held_until(&slow).unwrap();
        assert_eq!(until - date::now_seconds(), 3300);
        assert!(limiter.wait_turn(&slow).await.is_err(), "refused now");
        tokio::time::advance(Duration::from_secs(3300)).await;
        assert_eq!(limiter.held_until(&slow), None);
        limiter.wait_turn(&slow).await.unwrap();
    }

    #[tokio::test(start_paused = true)]
    async fn a_pause_is_capped_and_a_queued_call_sees_it() {
        let limiter = limiter(RateLimit::per_minute(1, 1));
        let a = key("a");
        limiter.wait_turn(&a).await.unwrap();
        let queued = {
            let limiter = Arc::clone(&limiter);
            let a = a.clone();
            tokio::spawn(async move { limiter.wait_turn(&a).await })
        };
        tokio::task::yield_now().await;
        let week = Some(Duration::from_secs(7 * 24 * 60 * 60));
        let paused = |key: RateLimitKey| match limiter.pause(&key, week) {
            RateLimitError::Paused { wait, .. } => wait.as_secs(),
            other => panic!("{other:?}"),
        };
        assert_eq!(paused(a), 6 * 3600);
        let relay = RateLimitKey::Relay("relay".to_owned());
        assert_eq!(paused(relay), 3600, "no Tracker");
        assert!(queued.await.unwrap().is_err(), "queued before the 429");
    }

    #[tokio::test(start_paused = true)]
    async fn a_wait_past_the_bound_names_the_service_and_the_wait() {
        let limiter = RateLimiter::new(RateLimit::per_minute(1, 1), Duration::from_secs(90));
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
            "The site: the next free turn is 2 mins away, past the 1 min 30 secs a call waits"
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
