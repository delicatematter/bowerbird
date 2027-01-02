//! One relay address: what it serves of itself, and what Bowerbird learned of it since start.

use std::sync::{Arc, Mutex, PoisonError, RwLock};
use std::time::Duration;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{Clock, HttpClient, RateLimit, lock_or_reset};

/// What a relay's too-old refusal asks of the person; `Watched` tells it from other
/// refusals by it.
pub const TOO_OLD_HINT: &str = "update Bowerbird, or set tmdb.api_key and tvdb.api_key";

/// A relay's until its `/settings` served one.
pub const RELAY_RATE_LIMIT: RateLimit = RateLimit::per_minute(120, 20);

/// The stop after an edge page or a 426, and what each further one in a row adds.
const STOP_STEP: i64 = 5 * 60;
const MAX_STOP: i64 = 60 * 60;

/// The longest a relay's 503 Retry-After pauses a kind of call.
const MAX_BUSY: i64 = 5 * 60;

/// What a relay budgets apart: it refuses searches (`search_budget`) while lookups go on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RelayCall {
    Search,
    Lookup,
}

impl RelayCall {
    pub(crate) fn of(path: &str) -> Self {
        if under(path, "/search") {
            Self::Search
        } else {
            Self::Lookup
        }
    }

    pub(crate) fn plural(self) -> &'static str {
        match self {
            Self::Search => "searches",
            Self::Lookup => "lookups",
        }
    }
}

/// The part of a relay's `/settings` Bowerbird reads.
#[derive(Debug, Deserialize)]
pub(crate) struct ServedSettings {
    pub(crate) rate_limit: RateLimit,
}

/// The part of a relay's `/about` Bowerbird reads.
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct RelayCredits {
    pub upstreams: Vec<ServedUpstream>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ServedUpstream {
    /// `tmdb` or `tvdb`.
    pub name: String,
    /// The text to show.
    pub attribution: String,
    pub terms: String,
    pub link: String,
}

/// The header that carries this Bowerbird's version on every call to a relay.
pub const VERSION_HEADER: &str = "bowerbird-version";
/// The header that carries the [`InstallId`] on every call to a relay, and to nothing else.
pub const INSTALL_HEADER: &str = "bowerbird-install";

/// An install's random id, tied to nothing about the machine, the person or the Library. A
/// relay counts installs by it. Clones share one id, so a [`replace`](Self::replace) reaches
/// every relay address at once.
#[derive(Debug, Clone)]
pub struct InstallId(Arc<RwLock<String>>);

impl InstallId {
    /// 1 to 64 letters, digits, `-` and `_`: what goes in a header as it is.
    pub fn parse(text: &str) -> Option<Self> {
        let fits = (1..=64).contains(&text.len())
            && text
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
        fits.then(|| Self(Arc::new(RwLock::new(text.to_owned()))))
    }

    /// 16 random bytes in hex.
    pub fn random() -> Result<Self, getrandom::Error> {
        let mut bytes = [0u8; 16];
        getrandom::fill(&mut bytes)?;
        let hex = bytes.iter().map(|b| format!("{b:02x}")).collect();
        Ok(Self(Arc::new(RwLock::new(hex))))
    }

    pub fn get(&self) -> String {
        self.0
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Every clone reads `new`'s id from now on.
    pub fn replace(&self, new: &Self) {
        let id = new.get();
        *self.0.write().unwrap_or_else(PoisonError::into_inner) = id;
    }
}

/// One relay address, shared by its clients, and whether it is asked now.
pub struct RelayAddress {
    address: String,
    pub(crate) http: HttpClient,
    version: String,
    install: InstallId,
    clock: Clock,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    /// Until the relay serves this Bowerbird again.
    stop: Option<Stop>,
    /// After a 503 with Retry-After: until then that kind of call is not asked.
    searches_busy_until: Option<i64>,
    lookups_busy_until: Option<i64>,
}

impl State {
    fn busy_until(&mut self, call: RelayCall) -> &mut Option<i64> {
        match call {
            RelayCall::Search => &mut self.searches_busy_until,
            RelayCall::Lookup => &mut self.lookups_busy_until,
        }
    }
}

/// Why nothing is asked at an address.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StopCause {
    /// A page from in front of the relay.
    Edge,
    /// The relay's 426.
    TooOld,
}

/// The address is not asked for `wait`, seconds, which ends at `until`, Unix seconds.
#[derive(Clone, Copy)]
struct Stop {
    cause: StopCause,
    wait: i64,
    until: i64,
}

impl RelayAddress {
    /// Calls to `address` through `http`'s Rate limits, each naming `install`.
    pub fn new(address: &str, http: &HttpClient, clock: Clock, install: InstallId) -> Self {
        Self {
            address: address.trim_end_matches('/').to_owned(),
            http: http.clone(),
            version: bowerbird_core::build::version().to_owned(),
            install,
            clock,
            state: Mutex::default(),
        }
    }

    /// `request` with this Bowerbird's version and install id.
    pub(crate) fn marked(&self, request: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        request
            .header(VERSION_HEADER, &self.version)
            .header(INSTALL_HEADER, self.install.get())
    }

    pub fn address(&self) -> &str {
        &self.address
    }

    /// `host:port`, for messages.
    pub(crate) fn host(&self) -> &str {
        let address = self
            .address
            .split_once("://")
            .map_or(&*self.address, |(_, rest)| rest);
        address.split('/').next().unwrap_or(address)
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        lock_or_reset(&self.state)
    }

    /// Why the address is not asked now, and for how long still.
    pub(crate) fn stopped(&self) -> Option<(StopCause, Duration)> {
        let now = (self.clock)();
        let Stop { cause, until, .. } = self.state().stop?;
        (until > now).then(|| (cause, Duration::from_secs((until - now).unsigned_abs())))
    }

    /// Stops calls to the address; the time they wait. An answer that comes during a stop is to
    /// a call sent before it, and adds nothing.
    pub(crate) fn stop(&self, cause: StopCause) -> Duration {
        let now = (self.clock)();
        let mut state = self.state();
        let last = state.stop.map_or(0, |stop| stop.wait);
        if state.stop.is_none_or(|stop| stop.until <= now) {
            let wait = (last + STOP_STEP).min(MAX_STOP);
            let until = now.saturating_add(wait);
            state.stop = Some(Stop { cause, wait, until });
        }
        drop(state);
        self.stopped().map_or(Duration::ZERO, |(_, wait)| wait)
    }

    /// The relay served this Bowerbird: the next stop is a first one.
    pub(crate) fn answered_itself(&self) {
        self.state().stop = None;
    }

    /// How long `call`s wait still after the relay's 503.
    pub(crate) fn busy(&self, call: RelayCall) -> Option<Duration> {
        let now = (self.clock)();
        let until = (*self.state().busy_until(call))?;
        (until > now).then(|| Duration::from_secs((until - now).unsigned_abs()))
    }

    /// Pauses `call`s for the relay's `wait`, at most [`MAX_BUSY`]; the pause they wait.
    pub(crate) fn busy_for(&self, call: RelayCall, wait: Duration) -> Duration {
        let now = (self.clock)();
        let wait = i64::try_from(wait.as_secs()).map_or(MAX_BUSY, |wait| wait.min(MAX_BUSY));
        let until = now.saturating_add(wait.max(1));
        let mut state = self.state();
        let busy = state.busy_until(call);
        *busy = Some(busy.map_or(until, |earlier| earlier.max(until)));
        drop(state);
        self.busy(call).unwrap_or_default()
    }

    /// The relay's last word on this Bowerbird was a 426.
    pub fn too_old(&self) -> bool {
        (self.state().stop).is_some_and(|stop| stop.cause == StopCause::TooOld)
    }
}

/// `prefix` itself, or a path under it, as the relay's router reads it.
fn under(path: &str, prefix: &str) -> bool {
    path.strip_prefix(prefix)
        .is_some_and(|rest| rest.is_empty() || prefix.ends_with('/') || rest.starts_with('/'))
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicI64, Ordering};

    use super::*;

    #[test]
    fn each_stop_in_a_row_adds_five_minutes_up_to_an_hour() {
        let now = Arc::new(AtomicI64::new(1_800_000_000));
        let clock = Arc::clone(&now);
        let address = RelayAddress::new(
            "http://relay.example",
            &HttpClient::new().unwrap(),
            Arc::new(move || clock.load(Ordering::SeqCst)),
            InstallId::parse("made-up-install").unwrap(),
        );
        let minutes = |count: u64| Duration::from_secs(count * 60);
        let causes = [StopCause::Edge, StopCause::TooOld].into_iter().cycle();
        for ((stop, wait), cause) in (1..=14)
            .zip((5..=60).step_by(5).chain([60, 60]))
            .zip(causes)
        {
            assert_eq!(address.stop(cause), minutes(wait), "stop {stop}");
            now.fetch_add(60, Ordering::SeqCst);
            let left = minutes(wait - 1);
            assert_eq!(address.stop(cause), left, "{stop}: one during it adds none");
            now.fetch_add(i64::try_from(left.as_secs()).unwrap() - 1, Ordering::SeqCst);
            let last = Some((cause, Duration::from_secs(1)));
            assert_eq!(address.stopped(), last, "stop {stop}: to the end");
            now.fetch_add(1, Ordering::SeqCst);
            assert_eq!(address.stopped(), None, "stop {stop}: over");
        }
        address.answered_itself();
        assert_eq!(address.stop(StopCause::Edge), minutes(5), "a first one");
    }
}
