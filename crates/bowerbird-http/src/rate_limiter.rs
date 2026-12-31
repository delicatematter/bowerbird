use std::collections::HashMap;
use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::Duration;

use bowerbird_core::id::IndexerId;
use bowerbird_core::plugin::{FeedPace, FeedPaces, MetadataSourceName};
use bowerbird_core::want::NotSearched;
use bowerbird_core::{Frequency, Span, ValidationError, date, duration_words};
use futures::future::BoxFuture;
use schemars::JsonSchema;
use serde::{Deserialize, Deserializer, Serialize};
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

const DAY: i64 = 24 * 60 * 60;

/// Calls an Indexer's stored state is written ahead of, at most its burst: what a crash
/// may cost, never grant.
const WRITE_AHEAD: u32 = 5;

/// How often one service may be called. A count of 0 counts as 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(extend("x-order" = ["calls", "at_once", "daily"]))]
pub struct RateLimit {
    /// How many calls on average, like 10/m.
    ///
    /// Any more wait their turn.
    pub calls: Frequency,
    /// How many calls may go at once after a quiet spell.
    ///
    /// Then `calls` slows them down.
    #[schemars(example = 5)]
    pub at_once: u32,
    /// The most calls a day, like 1000/d, from midnight UTC.
    ///
    /// Once they are used up, requests fail until the next day. If empty, there is no daily limit.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "per_day"
    )]
    pub daily: Option<Frequency>,
}

/// The quota resets at 00:00 UTC, so it counts a day and nothing else.
fn per_day<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Frequency>, D::Error> {
    match Option::<Frequency>::deserialize(deserializer)? {
        Some(quota) if quota.per() != Span::days(1) => {
            Err(serde::de::Error::custom("a daily quota, like 1000/d"))
        }
        quota => Ok(quota),
    }
}

impl RateLimit {
    /// What an Indexer gets when neither it nor its Adapter sets a `rate_limit`.
    pub const INDEXER: Self = Self::per_minute(10, 5);

    pub const fn per_minute(calls: u32, at_once: u32) -> Self {
        Self {
            calls: Frequency::new(calls, Span::minutes(1)),
            at_once,
            daily: None,
        }
    }

    /// Refuses a count of 0, which would act as 1, at its key under `key`. A limit an older
    /// build saved with one stays.
    pub fn check_saved(key: &str, limit: Option<Self>, was: Option<Self>) -> Vec<ValidationError> {
        let Some(limit) = limit.filter(|_| limit != was) else {
            return Vec::new();
        };
        [
            ("calls", limit.calls.count()),
            ("at_once", limit.at_once),
            ("daily", limit.daily.map_or(1, |daily| daily.count())),
        ]
        .into_iter()
        .filter(|(_, count)| *count == 0)
        .map(|(inner, _)| {
            ValidationError::new(format!("{key}.{inner}"), "a whole number, at least 1")
        })
        .collect()
    }

    /// Calls a UTC day, at least 1.
    pub fn daily_quota(self) -> Option<u32> {
        self.daily.map(|quota| quota.count().max(1))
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
    Indexer(IndexerId),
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
            Self::Indexer(id) => {
                metrics::counter!("bowerbird_indexer_rate_limit_waits_total", "indexer" => id.to_string())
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

    /// Its `service` label: the Indexer's id, the Metadata source's name, the Import
    /// source's in lowercase, or the relay's address.
    pub fn service(&self) -> String {
        match self {
            Self::Indexer(id) => id.to_string(),
            Self::Metadata(source) => source.as_str().to_owned(),
            Self::Import(source) => source.to_ascii_lowercase(),
            Self::Relay(address) => address.clone(),
        }
    }

    /// One Indexer request that went: `outcome` is `ok`, `client_error`, `rate_limited`,
    /// `server_error` or `failed` (no answer).
    pub(crate) fn count_sent(&self, purpose: CallPurpose, outcome: &'static str) {
        if let Self::Indexer(id) = self {
            metrics::counter!("bowerbird_indexer_requests_total", "indexer" => id.to_string(), "purpose" => purpose.as_str(), "outcome" => outcome)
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
            Self::Indexer(_) => f.write_str("The site"),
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
    #[error(
        "{key}: daily quota of {per_day} spent{}, resets in {}",
        kept_words(*.kept_for_feed),
        duration_words(*.resets_in)
    )]
    QuotaSpent {
        key: RateLimitKey,
        per_day: u32,
        /// The calls left, which only its Feed may take: 0 but for a search.
        kept_for_feed: u32,
        resets_in: Duration,
    },
    /// What its stored state allows is unknown, so nothing goes.
    #[error("{key}: its stored rate limit cannot be read: {error}")]
    Unread { key: RateLimitKey, error: String },
}

fn kept_words(kept_for_feed: u32) -> String {
    match kept_for_feed {
        0 => String::new(),
        kept => format!(" but for {kept} kept for its feed"),
    }
}

/// An Indexer's Rate limit as stored, so a restart never grants a fresh burst or quota.
/// Times are Unix seconds on Bowerbird's clock; `quota_day` counts days since 1970.
///
/// Stored inside a record: a field added later must default to the limiting side, never
/// to a free quota. A body missing a field is refused, so a missing `paused_until` never
/// reads as "not paused".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RateLimitState {
    #[serde(with = "date::stored")]
    pub due_at: i64,
    #[serde(with = "date::stored_option")]
    pub paused_until: Option<i64>,
    #[serde(with = "date::stored_day")]
    pub quota_day: i64,
    /// Calls charged to `quota_day`, written ahead of those made.
    pub quota_used: u32,
    /// Calls made on `quota_day` and known by this write. Missing reads as 0: every charged call
    /// then reads as reserved, which grants nothing.
    #[serde(default)]
    pub quota_made: u32,
}

impl RateLimitState {
    /// Each field's later value: a newer day's count replaces an older one.
    pub fn later(self, other: Self) -> Self {
        let (quota_used, quota_made) = match self.quota_day.cmp(&other.quota_day) {
            std::cmp::Ordering::Less => (other.quota_used, other.quota_made),
            std::cmp::Ordering::Equal => (
                self.quota_used.max(other.quota_used),
                self.quota_made.max(other.quota_made),
            ),
            std::cmp::Ordering::Greater => (self.quota_used, self.quota_made),
        };
        Self {
            due_at: self.due_at.max(other.due_at),
            paused_until: self.paused_until.max(other.paused_until),
            quota_day: self.quota_day.max(other.quota_day),
            quota_used,
            quota_made,
        }
    }
}

/// Where Indexers' [`RateLimitState`] outlives the process. A save keeps
/// [`RateLimitState::later`] of what is stored and what it is given: saves can land out of
/// order.
pub trait RateLimitStore: Send + Sync {
    fn load<'a>(
        &'a self,
        indexer: &'a IndexerId,
    ) -> BoxFuture<'a, Result<Option<RateLimitState>, String>>;
    fn save<'a>(
        &'a self,
        indexer: &'a IndexerId,
        state: RateLimitState,
    ) -> BoxFuture<'a, Result<(), String>>;
    /// Stores `state` as it is, over a later one: the exact state at a clean stop.
    fn replace<'a>(
        &'a self,
        indexer: &'a IndexerId,
        state: RateLimitState,
    ) -> BoxFuture<'a, Result<(), String>>;
}

/// An Indexer's daily quota today.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Quota {
    pub per_day: u32,
    /// Calls made today.
    pub used: u32,
    /// Calls charged ahead at the last write before a crash and not known to be made:
    /// one made in a burst after that write is among them. They stay charged until the reset.
    pub reserved: u32,
    /// Unix seconds: the next 00:00 UTC.
    pub resets_at: i64,
}

impl Quota {
    pub fn left(&self) -> u32 {
        self.per_day.saturating_sub(self.used + self.reserved)
    }
}

/// The calls of `per_day` the day's Feed polls still need at `now_seconds`. 0 when a whole
/// day's polls need them all: searches would never run.
fn feed_share(pace: FeedPace, per_day: u32, now_seconds: i64) -> u32 {
    let every = pace.every.as_i64().max(1);
    let calls = |seconds: i64| {
        let polls = (seconds + every - 1) / every;
        polls.saturating_mul(i64::from(pace.pages))
    };
    if calls(DAY) >= i64::from(per_day) {
        return 0;
    }
    u32::try_from(calls(DAY - now_seconds.rem_euclid(DAY))).unwrap_or(per_day)
}

/// Unix seconds; [`date::now_seconds`] but in tests.
pub type Clock = Arc<dyn Fn() -> i64 + Send + Sync>;

/// Per service: a token bucket kept as the time the next call is due (GCRA), and the
/// calls counted today. Callers take turns in arrival order. An Indexer's state is
/// written ahead to the [`RateLimitStore`] once one is set.
pub(crate) struct RateLimiter {
    default: RateLimit,
    max_wait: Duration,
    services: Mutex<HashMap<RateLimitKey, Service>>,
    store: OnceLock<Arc<dyn RateLimitStore>>,
    /// Held for each write, so none lands over the exact state [`Self::settle`] stores.
    writing: tokio::sync::Mutex<()>,
    /// Set by [`Self::settle`] under the `services` lock.
    settled: AtomicBool,
    feed_paces: OnceLock<Arc<dyn FeedPaces>>,
    /// Unix seconds: [`date::now_seconds`] but in tests.
    now_seconds: Clock,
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
    quota_day: i64,
    /// Calls charged today: those made, and after a restart those the store held ahead.
    quota_charged: u32,
    quota_made: u32,
    /// Read from the store, or none to read.
    restored: bool,
    /// What the store holds: at or ahead of the state above.
    kept: Option<Kept>,
}

struct Kept {
    due: Instant,
    paused_until: Option<Instant>,
    quota_day: i64,
    quota_charged: u32,
}

impl RateLimiter {
    pub(crate) fn new(default: RateLimit, max_wait: Duration) -> Self {
        Self::with_clock(default, max_wait, Arc::new(date::now_seconds))
    }

    pub(crate) fn with_clock(default: RateLimit, max_wait: Duration, now_seconds: Clock) -> Self {
        Self {
            default,
            max_wait,
            services: Mutex::default(),
            store: OnceLock::new(),
            writing: tokio::sync::Mutex::default(),
            settled: AtomicBool::new(false),
            feed_paces: OnceLock::new(),
            now_seconds,
        }
    }

    /// Only the first call counts.
    pub(crate) fn keep_in(&self, store: Arc<dyn RateLimitStore>) {
        let _ = self.store.set(store);
    }

    /// Only the first call counts.
    pub(crate) fn follow_feed_paces(&self, paces: Arc<dyn FeedPaces>) {
        let _ = self.feed_paces.set(paces);
    }

    async fn feed_pace(&self, key: &RateLimitKey) -> Option<FeedPace> {
        match key {
            RateLimitKey::Indexer(id) => self.feed_paces.get()?.of(id).await,
            _ => None,
        }
    }

    /// How many of the calls left today a search leaves to `key`'s Feed; 0 without a quota.
    pub(crate) async fn kept_for_feed(&self, key: &RateLimitKey) -> u32 {
        let Some(pace) = self.feed_pace(key).await else {
            return 0;
        };
        let Some(quota) = self.quota(key).await else {
            return 0;
        };
        feed_share(pace, quota.per_day, (self.now_seconds)()).min(quota.left())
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

    /// `None` without a quota, or while the stored state cannot be read: a fresh quota
    /// would disagree with `take_turn`, which refuses then.
    pub(crate) async fn quota(&self, key: &RateLimitKey) -> Option<Quota> {
        self.restore(key).await.ok()?;
        let today = (self.now_seconds)().div_euclid(DAY);
        let services = self.services();
        let limit = services.get(key).map_or(self.default, |s| s.limit);
        let per_day = limit.daily_quota()?;
        let (charged, made) = services
            .get(key)
            .filter(|service| service.quota_day == today)
            .map_or((0, 0), |service| {
                (service.quota_charged, service.quota_made)
            });
        let charged = charged.min(per_day);
        let used = made.min(charged);
        Some(Quota {
            per_day,
            used,
            reserved: charged - used,
            resets_at: (today + 1) * DAY,
        })
    }

    /// Unix seconds until which `key`'s calls are refused at once: a pause (a 429, a 503's Retry-After),
    /// else its spent daily quota until 00:00 UTC. `None` while the stored state cannot be
    /// read, as for [`Self::quota`].
    pub(crate) async fn refused_until(&self, key: &RateLimitKey) -> Option<i64> {
        let paused = self.paused_until(key).await.ok()?;
        let spent = self
            .quota(key)
            .await
            .filter(|quota| quota.left() == 0)
            .map(|quota| quota.resets_at);
        paused.max(spent)
    }

    /// When `key`'s pause ends, Unix seconds; `None` while it is not paused. An error while
    /// its stored state cannot be read.
    pub(crate) async fn paused_until(
        &self,
        key: &RateLimitKey,
    ) -> Result<Option<i64>, RateLimitError> {
        self.restore(key).await?;
        let now = Instant::now();
        let now_seconds = (self.now_seconds)();
        Ok(self
            .services()
            .get(key)
            .and_then(|service| service.paused_until)
            .filter(|&until| until > now)
            .map(|until| {
                let left = until.duration_since(now);
                let seconds = left.as_secs() + u64::from(left.subsec_nanos() > 0);
                now_seconds + seconds.cast_signed()
            }))
    }

    /// Every service given a limit or called since start.
    pub(crate) fn keys(&self) -> Vec<RateLimitKey> {
        self.services().keys().cloned().collect()
    }

    /// Waits for `key`'s turn; refuses at once while it is paused, its daily quota is
    /// spent, or the wait is too long.
    pub(crate) async fn wait_turn(&self, key: &RateLimitKey) -> Result<(), RateLimitError> {
        self.wait_turn_leaving(key, None).await
    }

    /// [`Self::wait_turn`] for a search: refused too once only its Feed's share is left.
    pub(crate) async fn wait_search_turn(&self, key: &RateLimitKey) -> Result<(), RateLimitError> {
        let feed = self.feed_pace(key).await;
        self.wait_turn_leaving(key, feed).await
    }

    async fn wait_turn_leaving(
        &self,
        key: &RateLimitKey,
        feed: Option<FeedPace>,
    ) -> Result<(), RateLimitError> {
        let result = self.take_turn(key, feed).await;
        if !matches!(result, Ok(Waited::No)) {
            key.count_wait();
        }
        result.map(|_| ())
    }

    async fn take_turn(
        &self,
        key: &RateLimitKey,
        feed: Option<FeedPace>,
    ) -> Result<Waited, RateLimitError> {
        self.restore(key).await?;
        // The process is ending: a call now would go uncounted, and an error would be
        // recorded as the site's.
        if self.settled.load(Ordering::Relaxed) {
            std::future::pending::<()>().await;
        }
        let (slot, waited, keep, day) = {
            let now = Instant::now();
            let now_seconds = (self.now_seconds)();
            let mut services = self.services();
            let service = services
                .entry(key.clone())
                .or_insert_with(|| Service::new(self.default, now));
            service.check_pause(key, now)?;
            service.check_quota(key, now_seconds, feed)?;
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
            service.quota_charged += 1;
            service.quota_made += 1;
            // Taken now: a caller dropped while it sleeps gives up its turn, never hands
            // it on, so the error is always toward fewer calls.
            service.due = due + service.limit.interval();
            let keep = self
                .store_for(key)
                .and_then(|_| service.keep_ahead(now, now_seconds));
            (
                slot,
                if slot > now { Waited::Yes } else { Waited::No },
                keep,
                service.quota_day,
            )
        };
        // Written before the call goes, so a crash right after it cannot forget it.
        self.save(key, keep).await;
        tokio::time::sleep_until(slot).await;
        // A 429 may have come back while this call queued.
        let now = Instant::now();
        if let Some(service) = self.services().get_mut(key) {
            service
                .check_pause(key, now)
                .inspect_err(|_| service.refund(day))?;
        }
        Ok(waited)
    }

    /// Gives back the day's quota a turn took, for a call that never reached the service.
    /// Its pace stays spent. The store stays ahead: a crash may cost it, never grant it.
    pub(crate) fn refund(&self, key: &RateLimitKey) {
        let today = (self.now_seconds)().div_euclid(DAY);
        if let Some(service) = self.services().get_mut(key) {
            service.refund(today);
        }
    }

    /// Why a search of `key` would be refused now, and until when, Unix seconds: a pause, a
    /// spent quota, or a next free turn past what a call waits. `for_feed`: its Feed's share
    /// counts as spent. `None` while the stored state cannot be read, as for [`Self::quota`].
    pub(crate) async fn search_held(
        &self,
        key: &RateLimitKey,
        for_feed: bool,
    ) -> Option<(NotSearched, i64)> {
        self.restore(key).await.ok()?;
        let feed = if for_feed {
            self.feed_pace(key).await
        } else {
            None
        };
        let now = Instant::now();
        let now_seconds = (self.now_seconds)();
        let after = |wait: Duration| {
            let seconds = wait.as_secs() + u64::from(wait.subsec_nanos() > 0);
            now_seconds.saturating_add(seconds.cast_signed())
        };
        let mut services = self.services();
        let service = services.get_mut(key)?;
        let quota = service.check_quota(key, now_seconds, feed);
        if let Err(RateLimitError::QuotaSpent { resets_in, .. }) = quota {
            return Some((NotSearched::QuotaSpent, after(resets_in)));
        }
        if let Err(RateLimitError::Paused { wait, .. }) = service.check_pause(key, now) {
            return Some((NotSearched::RateLimited, after(wait)));
        }
        let slot = service.due.checked_sub(service.limit.tolerance())?;
        let wait = slot.saturating_duration_since(now);
        (wait > self.max_wait).then(|| (NotSearched::RateLimited, after(wait - self.max_wait)))
    }

    /// A good answer from `key`: its next pause starts short again.
    pub(crate) fn answered(&self, key: &RateLimitKey) {
        if let Some(service) = self.services().get_mut(key) {
            service.refusals = 0;
        }
    }

    /// Leaves `key` alone for `wait`, within its [`PauseBounds`]; `None` is the least pause.
    /// An Indexer that refuses again once its pause ended is left alone twice as long each
    /// time, whatever shorter wait it names. Refusals of calls sent together count once.
    pub(crate) async fn pause(&self, key: &RateLimitKey, wait: Option<Duration>) -> RateLimitError {
        let bounds = match key {
            RateLimitKey::Indexer(_) => TRACKER_PAUSE,
            _ => SERVICE_PAUSE,
        };
        let mut wait = wait.unwrap_or(bounds.least).min(bounds.most);
        if bounds.raised {
            wait = wait.max(bounds.least);
        }
        let (wait, keep) = {
            let now = Instant::now();
            let mut services = self.services();
            let service = services
                .entry(key.clone())
                .or_insert_with(|| Service::new(self.default, now));
            let again = service.paused_until.is_none_or(|until| until <= now);
            if again {
                service.refusals = service.refusals.saturating_add(1);
            }
            let wait = match key {
                RateLimitKey::Indexer(_) if service.refusals > 1 => {
                    let doubled = 2_u32.saturating_pow(service.refusals - 1);
                    wait.max(bounds.least.saturating_mul(doubled).min(bounds.most))
                }
                _ => wait,
            };
            let until = now + wait;
            service.paused_until = Some(service.paused_until.map_or(until, |p| p.max(until)));
            let keep = self
                .store_for(key)
                .and_then(|_| service.keep_ahead(now, (self.now_seconds)()));
            (wait, keep)
        };
        self.save(key, keep).await;
        RateLimitError::Paused {
            key: key.clone(),
            wait,
        }
    }

    /// The store and Indexer id when `key` is an Indexer's and a store is set.
    fn store_for<'a>(
        &'a self,
        key: &'a RateLimitKey,
    ) -> Option<(&'a Arc<dyn RateLimitStore>, &'a IndexerId)> {
        match key {
            RateLimitKey::Indexer(id) => Some((self.store.get()?, id)),
            _ => None,
        }
    }

    /// Reads `key`'s stored state once; a failed read is tried again next call, and until
    /// one works the Indexer is refused: going on would grant a fresh burst and quota.
    async fn restore(&self, key: &RateLimitKey) -> Result<(), RateLimitError> {
        let Some((store, id)) = self.store_for(key) else {
            return Ok(());
        };
        if self.services().get(key).is_some_and(|s| s.restored) {
            return Ok(());
        }
        let state = store
            .load(id)
            .await
            .map_err(|error| RateLimitError::Unread {
                key: key.clone(),
                error,
            })?;
        let now = Instant::now();
        let mut services = self.services();
        let service = services
            .entry(key.clone())
            .or_insert_with(|| Service::new(self.default, now));
        // A caller that restored first has saved a state written ahead since: merging it
        // would count that burst as calls made.
        if service.restored {
            return Ok(());
        }
        if let Some(state) = state {
            service.merge(state, now, (self.now_seconds)());
        }
        service.restored = true;
        Ok(())
    }

    async fn save(&self, key: &RateLimitKey, state: Option<RateLimitState>) {
        let (Some(state), Some((store, id))) = (state, self.store_for(key)) else {
            return;
        };
        let _writing = self.writing.lock().await;
        // The exact state is stored, this turn in it.
        if self.settled.load(Ordering::Relaxed) {
            return;
        }
        // The limit in memory still holds; only a restart would forget this turn.
        if let Err(error) = store.save(id, state).await {
            tracing::warn!(indexer_id = %id, %error, "storing the rate limit");
        }
    }

    /// Stores every Indexer's state as it is, no calls ahead, and gives no turn after: the
    /// last thing before the process ends.
    pub(crate) async fn settle(&self) {
        let states: Vec<(RateLimitKey, RateLimitState)> = {
            let services = self.services();
            self.settled.store(true, Ordering::Relaxed);
            let (now, now_seconds) = (Instant::now(), (self.now_seconds)());
            (services.iter())
                .filter(|(_, service)| service.kept.is_some())
                .map(|(key, service)| (key.clone(), service.state(now, now_seconds)))
                .collect()
        };
        let _writing = self.writing.lock().await;
        for (key, state) in states {
            if let Some((store, id)) = self.store_for(&key)
                && let Err(error) = store.replace(id, state).await
            {
                tracing::warn!(indexer_id = %id, %error, "storing the exact rate limit");
            }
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
            quota_day: 0,
            quota_charged: 0,
            quota_made: 0,
            restored: false,
            kept: None,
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

    /// Gives back the call charged to `day`; a day that is over has none to give.
    fn refund(&mut self, day: i64) {
        if self.quota_day == day {
            self.quota_charged = self.quota_charged.saturating_sub(1);
            self.quota_made = self.quota_made.saturating_sub(1);
        }
    }

    /// Refuses a call once today's quota is spent, or with `feed` once only its share is left.
    fn check_quota(
        &mut self,
        key: &RateLimitKey,
        now_seconds: i64,
        feed: Option<FeedPace>,
    ) -> Result<(), RateLimitError> {
        let today = now_seconds.div_euclid(DAY);
        if self.quota_day != today {
            self.quota_day = today;
            self.quota_charged = 0;
            self.quota_made = 0;
        }
        let Some(per_day) = self.limit.daily_quota() else {
            return Ok(());
        };
        let left = per_day.saturating_sub(self.quota_charged);
        if left <= feed.map_or(0, |pace| feed_share(pace, per_day, now_seconds)) {
            return Err(RateLimitError::QuotaSpent {
                key: key.clone(),
                per_day,
                kept_for_feed: left,
                resets_in: Duration::from_secs(((today + 1) * DAY - now_seconds).unsigned_abs()),
            });
        }
        Ok(())
    }

    /// What to store once the state has passed what is stored: that many calls ahead, so
    /// the store is written once every few calls, and a restart can only cost calls.
    /// Concurrent callers may go out before the write lands; a crash then grants at most
    /// `WRITE_AHEAD` calls.
    fn keep_ahead(&mut self, now: Instant, now_seconds: i64) -> Option<RateLimitState> {
        let passed = self.kept.as_ref().is_none_or(|kept| {
            self.due > kept.due
                || self.paused_until > kept.paused_until
                || self.quota_day != kept.quota_day
                || self.quota_charged > kept.quota_charged
        });
        if !passed {
            return None;
        }
        let ahead = self.limit.at_once.clamp(1, WRITE_AHEAD);
        let kept = Kept {
            due: self.due + self.limit.interval() * ahead,
            paused_until: self.paused_until,
            quota_day: self.quota_day,
            // Never past the quota: a restart would read the day as spent.
            quota_charged: match self.limit.daily_quota() {
                Some(per_day) => (self.quota_charged + ahead).min(per_day.max(self.quota_charged)),
                None => self.quota_charged + ahead,
            },
        };
        let state = RateLimitState {
            due_at: unix_seconds(kept.due, now, now_seconds),
            quota_used: kept.quota_charged,
            ..self.state(now, now_seconds)
        };
        self.kept = Some(kept);
        Some(state)
    }

    /// The state as it is, no calls ahead.
    fn state(&self, now: Instant, now_seconds: i64) -> RateLimitState {
        RateLimitState {
            due_at: unix_seconds(self.due, now, now_seconds),
            paused_until: (self.paused_until).map(|until| unix_seconds(until, now, now_seconds)),
            quota_day: self.quota_day,
            quota_used: self.quota_charged,
            quota_made: self.quota_made,
        }
    }

    /// Takes the later of each field: what is stored is at or ahead of what happened.
    fn merge(&mut self, state: RateLimitState, now: Instant, now_seconds: i64) {
        let at = |seconds: i64| {
            now + Duration::from_secs(u64::try_from(seconds - now_seconds).unwrap_or(0))
        };
        let due = at(state.due_at);
        self.due = self.due.max(due);
        let paused_until = state
            .paused_until
            .filter(|&until| until > now_seconds)
            .map(at);
        self.paused_until = self.paused_until.max(paused_until);
        let today = now_seconds.div_euclid(DAY);
        if state.quota_day == today {
            if self.quota_day != today {
                self.quota_day = today;
                self.quota_charged = 0;
                self.quota_made = 0;
            }
            self.quota_charged = self.quota_charged.max(state.quota_used);
            self.quota_made = self.quota_made.max(state.quota_made);
        }
        self.kept = Some(Kept {
            due,
            paused_until,
            quota_day: state.quota_day,
            quota_charged: state.quota_used,
        });
    }
}

/// `at` in Unix seconds, rounded up.
fn unix_seconds(at: Instant, now: Instant, now_seconds: i64) -> i64 {
    let ahead = at.saturating_duration_since(now);
    now_seconds + i64::try_from(ahead.as_secs()).unwrap_or(i64::MAX / 2) + 1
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
    use std::sync::atomic::AtomicI64;

    use super::*;

    fn limiter(limit: RateLimit) -> Arc<RateLimiter> {
        Arc::new(RateLimiter::new(limit, Duration::from_secs(24 * 60 * 60)))
    }

    fn key(name: &str) -> RateLimitKey {
        RateLimitKey::Indexer(IndexerId::new(name))
    }

    fn per_minute_and_day(calls: u32, burst: u32, per_day: u32) -> RateLimit {
        RateLimit {
            daily: Some(Frequency::new(per_day, Span::days(1))),
            ..RateLimit::per_minute(calls, burst)
        }
    }

    #[test]
    fn a_rate_limit_is_written_as_calls_and_a_daily_quota() {
        let read = |value: serde_json::Value| serde_json::from_value::<RateLimit>(value);
        let limit = read(serde_json::json!({"calls": "6/m", "at_once": 1, "daily": "100/d"}));
        assert_eq!(limit.unwrap(), per_minute_and_day(6, 1, 100));
        let hourly = read(serde_json::json!({"calls": "6/m", "at_once": 1, "daily": "100/h"}));
        assert!(hourly.unwrap_err().to_string().contains("a daily quota"));
        let slow = read(serde_json::json!({"calls": "1/2m", "at_once": 1})).unwrap();
        assert_eq!(slow.interval(), Duration::from_secs(120));
    }

    #[test]
    fn a_limit_of_zero_is_refused_and_one_already_saved_stays() {
        let refused = |limit, was| {
            (RateLimit::check_saved("limit", Some(limit), was).into_iter())
                .map(|error| error.field)
                .collect::<Vec<_>>()
        };
        let zeros = per_minute_and_day(0, 0, 0);
        assert_eq!(
            refused(zeros, None),
            ["limit.calls", "limit.at_once", "limit.daily"]
        );
        assert_eq!(refused(zeros, Some(zeros)), [""; 0]);
        let one_mended = per_minute_and_day(0, 5, 1);
        assert_eq!(refused(one_mended, Some(zeros)), ["limit.calls"]);
        assert_eq!(refused(per_minute_and_day(1, 1, 1), None), [""; 0]);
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
    async fn two_indexers_do_not_slow_each_other() {
        let limiter = limiter(RateLimit::per_minute(1, 1));
        let (a, b) = (key("a"), key("b"));
        let (a, b) = tokio::join!(starts(&limiter, &a, 3), starts(&limiter, &b, 3));
        assert_eq!(a, [0, 60, 120]);
        assert_eq!(b, [0, 60, 120], "b keeps its own pace beside a");
    }

    #[tokio::test(start_paused = true)]
    async fn a_pause_is_honored_until_it_ends_and_spares_other_services() {
        let limiter = limiter(RateLimit::INDEXER);
        let busy = key("busy");
        limiter.pause(&busy, Some(Duration::from_secs(1200))).await;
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
        let limiter = limiter(RateLimit::INDEXER);
        let busy = key("busy");
        let left = async || {
            let (why, until) = limiter.search_held(&busy, false).await.unwrap();
            assert_eq!(why, NotSearched::RateLimited);
            until - (limiter.now_seconds)()
        };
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
            limiter.pause(&busy, named).await;
            limiter.pause(&busy, named).await;
            let wait = left().await;
            waits.push(wait);
            tokio::time::advance(Duration::from_secs(wait.unsigned_abs())).await;
            assert_eq!(limiter.search_held(&busy, false).await, None);
        }
        assert_eq!(waits, [600, 1200, 2400, 4800, 9600, 19_200, 21_600, 21_600]);
        limiter.answered(&busy);
        limiter.pause(&busy, Some(Duration::from_secs(5))).await;
        assert_eq!(left().await, 600, "short again, never under ten minutes");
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
        assert_eq!(limiter.search_held(&slow, false).await, None);
        limiter.wait_turn(&slow).await.unwrap();
        let (why, until) = limiter.search_held(&slow, false).await.unwrap();
        assert_eq!(why, NotSearched::RateLimited);
        assert_eq!(until - (limiter.now_seconds)(), 3300);
        assert!(limiter.wait_turn(&slow).await.is_err(), "refused now");
        tokio::time::advance(Duration::from_secs(3300)).await;
        assert_eq!(limiter.search_held(&slow, false).await, None);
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
        let paused = async |key: RateLimitKey| match limiter.pause(&key, week).await {
            RateLimitError::Paused { wait, .. } => wait.as_secs(),
            other => panic!("{other:?}"),
        };
        assert_eq!(paused(a).await, 6 * 3600);
        let relay = RateLimitKey::Relay("relay".to_owned());
        assert_eq!(paused(relay).await, 3600, "no Tracker");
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

    /// Saves keep the later of each field, as the trait asks; counts the saves.
    #[derive(Default)]
    struct MemoryStore {
        states: Mutex<HashMap<IndexerId, RateLimitState>>,
        saves: Mutex<u32>,
    }

    impl RateLimitStore for MemoryStore {
        fn load<'a>(
            &'a self,
            indexer: &'a IndexerId,
        ) -> BoxFuture<'a, Result<Option<RateLimitState>, String>> {
            let state = self.states.lock().unwrap().get(indexer).copied();
            Box::pin(async move { Ok(state) })
        }

        fn save<'a>(
            &'a self,
            indexer: &'a IndexerId,
            state: RateLimitState,
        ) -> BoxFuture<'a, Result<(), String>> {
            *self.saves.lock().unwrap() += 1;
            let mut states = self.states.lock().unwrap();
            let kept = states.entry(indexer.clone()).or_insert(state);
            *kept = kept.later(state);
            Box::pin(async { Ok(()) })
        }

        fn replace<'a>(
            &'a self,
            indexer: &'a IndexerId,
            state: RateLimitState,
        ) -> BoxFuture<'a, Result<(), String>> {
            self.states.lock().unwrap().insert(indexer.clone(), state);
            Box::pin(async { Ok(()) })
        }
    }

    /// 23:59:00 UTC on some day.
    const BEFORE_MIDNIGHT: i64 = 20_000 * DAY - 60;

    /// A limiter kept in `store`, its clock at `start` Unix seconds and moving with the
    /// paused tokio clock. A second one on the same store is a restart.
    fn kept(limit: RateLimit, store: &Arc<MemoryStore>, start: i64) -> Arc<RateLimiter> {
        let base = Instant::now();
        let clock: Clock =
            Arc::new(move || start + i64::try_from((Instant::now() - base).as_secs()).unwrap());
        let limiter = RateLimiter::with_clock(limit, Duration::from_secs(24 * 60 * 60), clock);
        limiter.keep_in(Arc::clone(store) as Arc<dyn RateLimitStore>);
        Arc::new(limiter)
    }

    /// Reads its state a poll late, as a store on disk does.
    struct SlowLoad(Arc<MemoryStore>);

    impl RateLimitStore for SlowLoad {
        fn load<'a>(
            &'a self,
            indexer: &'a IndexerId,
        ) -> BoxFuture<'a, Result<Option<RateLimitState>, String>> {
            Box::pin(async move {
                tokio::task::yield_now().await;
                self.0.load(indexer).await
            })
        }

        fn save<'a>(
            &'a self,
            indexer: &'a IndexerId,
            state: RateLimitState,
        ) -> BoxFuture<'a, Result<(), String>> {
            self.0.save(indexer, state)
        }

        fn replace<'a>(
            &'a self,
            indexer: &'a IndexerId,
            state: RateLimitState,
        ) -> BoxFuture<'a, Result<(), String>> {
            self.0.replace(indexer, state)
        }
    }

    /// The second of two first calls at once must not read the first's write-ahead back as
    /// calls made.
    #[tokio::test(start_paused = true)]
    async fn two_first_calls_at_once_count_two_calls() {
        let store = Arc::new(MemoryStore::default());
        let limiter = RateLimiter::new(
            per_minute_and_day(60, 5, 100),
            Duration::from_secs(24 * 60 * 60),
        );
        limiter.keep_in(Arc::new(SlowLoad(Arc::clone(&store))));
        let a = key("a");
        let (first, second) = tokio::join!(limiter.wait_turn(&a), limiter.wait_turn(&a));
        first.unwrap();
        second.unwrap();
        let quota = limiter.quota(&a).await.unwrap();
        assert_eq!((quota.used, quota.reserved, quota.left()), (2, 0, 98));
    }

    #[tokio::test(start_paused = true)]
    async fn a_restart_mid_burst_grants_no_fresh_burst() {
        let limit = RateLimit::per_minute(10, 5);
        let store = Arc::new(MemoryStore::default());
        let first = kept(limit, &store, 1_000_000);
        assert_eq!(starts(&first, &key("a"), 3).await, [0, 0, 0]);
        assert_eq!(*store.saves.lock().unwrap(), 1, "one save a burst");
        drop(first);

        let restarted = kept(limit, &store, 1_000_000);
        let after = starts(&restarted, &key("a"), 2).await;
        assert!(
            after[0] > 0,
            "the burst was spent before the restart: {after:?}"
        );
        let other = starts(&restarted, &key("b"), 1).await;
        assert_eq!(other, [0], "another tracker keeps its burst");
    }

    #[tokio::test(start_paused = true)]
    async fn a_spent_daily_quota_waits_for_the_next_day_across_a_restart() {
        let limit = per_minute_and_day(60, 1, 3);
        let store = Arc::new(MemoryStore::default());
        let a = key("a");
        let first = kept(limit, &store, BEFORE_MIDNIGHT);
        first.wait_turn(&a).await.unwrap();
        let quota = first.quota(&a).await.unwrap();
        assert_eq!((quota.used, quota.left()), (1, 2));
        drop(first);

        // The restart charges the burst the first may have used: one call is left, not two.
        let restarted = kept(limit, &store, BEFORE_MIDNIGHT);
        let quota = restarted.quota(&a).await.unwrap();
        assert_eq!((quota.used, quota.reserved, quota.left()), (1, 1, 1));
        restarted.wait_turn(&a).await.unwrap();
        let spent = restarted.wait_turn(&a).await.unwrap_err();
        assert!(
            matches!(spent, RateLimitError::QuotaSpent { per_day: 3, resets_in, .. }
                if resets_in <= Duration::from_secs(60)),
            "{spent:?}"
        );
        assert_eq!(restarted.quota(&a).await.unwrap().left(), 0);

        tokio::time::advance(Duration::from_secs(60)).await;
        restarted.wait_turn(&a).await.unwrap();
        let quota = restarted.quota(&a).await.unwrap();
        assert_eq!(
            (quota.used, quota.resets_at),
            (1, BEFORE_MIDNIGHT + 60 + DAY)
        );
    }

    /// Four calls read as seven after a restart that sent nothing.
    #[tokio::test(start_paused = true)]
    async fn a_restart_serves_the_calls_made_apart_from_those_reserved() {
        let limit = per_minute_and_day(10, 3, 100);
        let store = Arc::new(MemoryStore::default());
        let a = key("a");
        let first = kept(limit, &store, BEFORE_MIDNIGHT - 3600);
        for _ in 0..4 {
            first.wait_turn(&a).await.unwrap();
            tokio::time::advance(Duration::from_secs(60)).await;
        }
        let quota = first.quota(&a).await.unwrap();
        assert_eq!((quota.used, quota.reserved, quota.left()), (4, 0, 96));
        drop(first);

        let restarted = kept(limit, &store, BEFORE_MIDNIGHT - 3000);
        let quota = restarted.quota(&a).await.unwrap();
        assert_eq!(
            (quota.used, quota.reserved, quota.left()),
            (4, 3, 93),
            "the burst written ahead is reserved, not used"
        );
        restarted.wait_turn(&a).await.unwrap();
        let quota = restarted.quota(&a).await.unwrap();
        assert_eq!((quota.used, quota.reserved, quota.left()), (5, 3, 92));
    }

    /// A clean stop stores the count as it is, and what an earlier crash lost stays lost.
    #[tokio::test(start_paused = true)]
    async fn a_clean_stop_loses_no_calls_and_keeps_those_a_crash_lost() {
        let limit = per_minute_and_day(10, 5, 100);
        let store = Arc::new(MemoryStore::default());
        let a = key("a");
        let first = kept(limit, &store, BEFORE_MIDNIGHT - 3600);
        starts(&first, &a, 3).await;
        first.settle().await;
        let after = tokio::time::timeout(Duration::from_secs(60), first.wait_turn(&a)).await;
        assert!(after.is_err(), "no turn once settled");
        drop(first);

        let second = kept(limit, &store, BEFORE_MIDNIGHT - 3000);
        let quota = second.quota(&a).await.unwrap();
        assert_eq!((quota.used, quota.reserved, quota.left()), (3, 0, 97));
        second.wait_turn(&a).await.unwrap();
        drop(second);

        let crashed = kept(limit, &store, BEFORE_MIDNIGHT - 2000);
        let quota = crashed.quota(&a).await.unwrap();
        assert_eq!((quota.used, quota.reserved, quota.left()), (4, 5, 91));
        crashed.settle().await;
        let last = kept(limit, &store, BEFORE_MIDNIGHT - 1000);
        assert_eq!(last.quota(&a).await.unwrap(), quota, "still lost");
    }

    #[test]
    fn the_feeds_share_is_the_days_polls_left_times_their_pages() {
        let pace = |minutes, pages| FeedPace {
            every: Span::minutes(minutes),
            pages,
        };
        let day = 20_000 * DAY;
        assert_eq!(feed_share(pace(15, 1), 600, day), 96);
        assert_eq!(feed_share(pace(15, 2), 600, day + DAY / 2), 96);
        assert_eq!(feed_share(pace(15, 1), 600, day + DAY - 901), 2);
        assert_eq!(feed_share(pace(15, 1), 600, day + DAY - 1), 1);
        assert_eq!(feed_share(pace(15, 1), 97, day), 96);
        // A day's polls alone spend it: nothing is kept, or searches would never run.
        assert_eq!(feed_share(pace(15, 1), 96, day + DAY / 2), 0);
    }

    /// A call made in a burst after the last write is reserved after a restart, never lost.
    #[tokio::test(start_paused = true)]
    async fn a_burst_after_the_last_write_reads_back_as_reserved() {
        let limit = per_minute_and_day(10, 5, 100);
        let store = Arc::new(MemoryStore::default());
        let first = kept(limit, &store, BEFORE_MIDNIGHT - 3600);
        starts(&first, &key("a"), 3).await;
        drop(first);
        let restarted = kept(limit, &store, BEFORE_MIDNIGHT - 3600);
        let quota = restarted.quota(&key("a")).await.unwrap();
        assert_eq!((quota.used, quota.reserved, quota.left()), (1, 5, 94));
    }

    #[tokio::test(start_paused = true)]
    async fn a_daily_quota_counts_every_call_and_names_its_reset() {
        let limiter = RateLimiter::with_clock(
            per_minute_and_day(6000, 100, 2),
            Duration::from_secs(60),
            Arc::new(|| BEFORE_MIDNIGHT - 3 * 3600),
        );
        let a = key("a");
        limiter.wait_turn(&a).await.unwrap();
        limiter.wait_turn(&a).await.unwrap();
        assert_eq!(
            limiter.wait_turn(&a).await.unwrap_err().to_string(),
            "The site: daily quota of 2 spent, resets in 3 hrs 1 min"
        );
        limiter.wait_turn(&key("b")).await.unwrap();
    }

    #[tokio::test(start_paused = true)]
    async fn a_waiting_call_a_pause_drops_spends_no_quota() {
        let now = Arc::new(AtomicI64::new(BEFORE_MIDNIGHT));
        let clock = Arc::clone(&now);
        let limiter = Arc::new(RateLimiter::with_clock(
            per_minute_and_day(60, 1, 10),
            Duration::from_secs(60),
            Arc::new(move || clock.load(Ordering::Relaxed)),
        ));
        // No Tracker, whose pause outlasts every queued turn.
        let a = RateLimitKey::Relay("relay".to_owned());
        let queue = || {
            let (limiter, a) = (Arc::clone(&limiter), a.clone());
            tokio::spawn(async move { limiter.wait_turn(&a).await })
        };
        let used = async || limiter.quota(&a).await.unwrap().used;
        let pause = Some(Duration::from_millis(1500));

        limiter.wait_turn(&a).await.unwrap();
        let waiting = queue();
        tokio::task::yield_now().await;
        assert_eq!(used().await, 2);
        limiter.pause(&a, pause).await;
        assert!(waiting.await.unwrap().is_err());
        assert_eq!(used().await, 1, "only the first call went");

        // One charged before midnight and dropped after it takes nothing off the new day.
        tokio::time::advance(Duration::from_secs(10)).await;
        limiter.answered(&a);
        limiter.wait_turn(&a).await.unwrap();
        let waiting = queue();
        tokio::task::yield_now().await;
        now.store(BEFORE_MIDNIGHT + 60, Ordering::Relaxed);
        let next_day = queue();
        tokio::task::yield_now().await;
        limiter.pause(&a, pause).await;
        assert!(waiting.await.unwrap().is_err());
        next_day.await.unwrap().unwrap();
        assert_eq!(used().await, 1, "the new day's own call");
    }

    #[tokio::test(start_paused = true)]
    async fn calls_are_refused_until_a_pause_ends_or_the_quota_resets() {
        let start = BEFORE_MIDNIGHT - 3600;
        let limit = per_minute_and_day(6000, 100, 1);
        let limiter = kept(limit, &Arc::new(MemoryStore::default()), start);
        let a = key("a");
        assert_eq!(limiter.refused_until(&a).await, None, "a fresh tracker");
        limiter.pause(&a, Some(Duration::from_secs(1200))).await;
        assert_eq!(limiter.refused_until(&a).await, Some(start + 1200));
        tokio::time::advance(Duration::from_secs(1200)).await;
        assert_eq!(limiter.refused_until(&a).await, None, "the pause ended");
        limiter.wait_turn(&a).await.unwrap();
        assert_eq!(
            limiter.refused_until(&a).await,
            Some(BEFORE_MIDNIGHT + 60),
            "the day's one call spent until 00:00 UTC"
        );
    }
}
