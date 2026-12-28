//! Site sessions: the cookies a form sign-in got, kept per Indexer in memory alone,
//! and its day's sign-ins and Sign-in hold, stored.

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use bowerbird_core::id::{AdapterId, IndexerId};
use bowerbird_core::store::{Store, event_log};
use bowerbird_core::{Access, Caller, ErrorKind, Event, LoggedEvent, OperationError};
use bowerbird_secrets::Secrets;
use reqwest::header::{HeaderMap, SET_COOKIE};
use serde::{Deserialize, Serialize};

use crate::capabilities::Capabilities;
use crate::days_sign_ins::{self, DaysSignIns};
use crate::link_access::LinkAccess;
use crate::sign_in_hold::{self, Hold, HoldWhy, SignInHold, SignInHoldRecord};

/// Form sign-ins an Indexer may make in a UTC day, besides the one after each start.
/// Each is a few Site requests counted against the daily quota, and sites lock
/// accounts that sign in too often.
pub const SIGN_INS_PER_DAY: u32 = 3;

/// Sign-ins the site gave no answer to that an Indexer may make in an hour: one per
/// 15-minute Feed poll, so a search adds none while the site or its proxy is down. None
/// counts against the day's, and none is held.
pub const UNANSWERED_SIGN_INS_PER_HOUR: usize = 4;

/// Requests one sign-in may take: a form token, the form, a redirect or two.
/// `login` runs once more to read the last request's answer.
pub(crate) const SIGN_IN_STEPS: usize = 4;

/// Each Indexer's Site session and Link Access, shared by every build of it so a Config
/// apply keeps them.
#[derive(Clone)]
pub struct SiteSessions {
    sessions: Arc<Mutex<HashMap<IndexerId, Arc<tokio::sync::Mutex<SiteSession>>>>>,
    /// Apart from the sessions: a sign-in holds its session's lock across Site requests,
    /// each of which learns Link Access.
    links: LinkAccess,
    capabilities: Capabilities,
    keys: Arc<Mutex<HashMap<IndexerId, (Access, KeyAnswer)>>>,
    /// Bowerbird is stopping: a sign-in cut off now is no failure.
    stopping: Arc<AtomicBool>,
    store: Store,
    secrets: Secrets,
    /// Holds and the day's sign-ins go in the Store.
    stored: bool,
}

impl SiteSessions {
    pub(crate) fn new(store: Store, secrets: Secrets) -> Self {
        Self {
            sessions: Arc::default(),
            links: LinkAccess::default(),
            capabilities: Capabilities::default(),
            keys: Arc::default(),
            stopping: Arc::default(),
            store,
            secrets,
            stored: true,
        }
    }

    /// Sessions kept apart from these, in memory alone: a test with values or hosts of its
    /// own neither uses nor ends what the saved Tracker has.
    pub(crate) fn apart(&self) -> Self {
        Self {
            stopping: Arc::clone(&self.stopping),
            stored: false,
            ..Self::new(self.store.clone(), self.secrets.clone())
        }
    }

    pub(crate) fn links(&self) -> &LinkAccess {
        &self.links
    }

    pub(crate) fn capabilities(&self) -> &Capabilities {
        &self.capabilities
    }

    pub(crate) fn stop(&self) {
        self.stopping.store(true, Ordering::Relaxed);
    }

    pub(crate) fn stopping(&self) -> bool {
        self.stopping.load(Ordering::Relaxed)
    }

    /// The Indexer's Site session as made with `access` and `adapter`. One a sign-in under
    /// way holds is none.
    pub(crate) async fn standing(
        &self,
        indexer_id: &IndexerId,
        access: &Access,
        adapter: &AdapterId,
    ) -> StandingDetail {
        let session = self.of(indexer_id);
        let Ok(mut session) = session.try_lock() else {
            return StandingDetail::None;
        };
        if let Err(error) = self.settle(indexer_id, &mut session, access, adapter).await {
            tracing::warn!(indexer_id = %indexer_id, %error, "reading a Sign-in hold failed");
            return StandingDetail::None;
        }
        if !session.cookies.is_empty() {
            return StandingDetail::SignedIn;
        }
        match &session.held {
            Some(hold) => StandingDetail::Held(hold.clone()),
            None => StandingDetail::None,
        }
    }

    /// Keeps the site's answer to a Tracker with no form sign-in.
    pub(crate) fn key_answered(&self, indexer_id: &IndexerId, access: &Access, answer: KeyAnswer) {
        let answer = (access.clone(), answer);
        (self.keys.lock().unwrap_or_else(PoisonError::into_inner))
            .insert(indexer_id.clone(), answer);
    }

    /// The site's last answer to a Tracker with no form sign-in, made with `access`.
    pub(crate) fn key_standing(&self, indexer_id: &IndexerId, access: &Access) -> StandingDetail {
        let keys = self.keys.lock().unwrap_or_else(PoisonError::into_inner);
        match keys.get(indexer_id) {
            Some((made_with, KeyAnswer::Page)) if made_with == access => StandingDetail::Working,
            Some((made_with, KeyAnswer::SignedOut)) if made_with == access => {
                StandingDetail::Refused
            }
            _ => StandingDetail::None,
        }
    }

    /// Makes `session` the one for `access`. On its first use since start, or once the
    /// Access changed, it starts with no cookies and with the stored hold and day's sign-ins
    /// made with this Access; either made with another is deleted. Once the Tracker switched
    /// Adapter, its cookies end, and its hold and day's sign-ins stay.
    pub(crate) async fn settle(
        &self,
        indexer_id: &IndexerId,
        session: &mut SiteSession,
        access: &Access,
        adapter: &AdapterId,
    ) -> Result<(), OperationError> {
        if session.access.as_ref() == Some(access) {
            if session.adapter.as_ref() != Some(adapter) {
                session.adapter = Some(adapter.clone());
                session.cookies = Jar::default();
            }
            return Ok(());
        }
        let id = indexer_id.clone();
        let keeps = self.stored;
        let (stored, days) = (self.store)
            .call(move |c| {
                if !keeps {
                    return Ok((None, None));
                }
                // One that cannot be read is dropped, not every call failing; its day's count restarts at zero.
                let days = days_sign_ins::read(c, &id).unwrap_or_else(|error| {
                    tracing::warn!(indexer_id = %id, %error, "the day's sign-ins cannot be read");
                    None
                });
                Ok((sign_in_hold::read(c, &id)?, days))
            })
            .await?;
        let held = match stored {
            // An older build held a sign-in the site never answered: no answer holds now.
            Some(stored) if stored.hold().why == HoldWhy::Unanswered => {
                let id = indexer_id.clone();
                (self.store)
                    .call(move |c| sign_in_hold::delete(c, &id))
                    .await?;
                None
            }
            Some(stored) if stored.made_with(access).await? => Some(stored.hold()),
            Some(_) => {
                let id = indexer_id.clone();
                (self.store)
                    .call(move |c| sign_in_hold::delete(c, &id))
                    .await?;
                None
            }
            None => None,
        };
        // A count made with another Access goes: a person acted.
        let sign_ins = match days {
            Some(days) if days.made_with(&self.secrets, access) => days.sign_ins(),
            Some(_) => {
                let id = indexer_id.clone();
                (self.store)
                    .call(move |c| days_sign_ins::delete(c, &id))
                    .await?;
                SignIns::default()
            }
            None => SignIns::default(),
        };
        *session = SiteSession {
            access: Some(access.clone()),
            adapter: Some(adapter.clone()),
            cookies: Jar::default(),
            sign_ins,
            held,
            start_signed_in: session.start_signed_in,
            unanswered: std::mem::take(&mut session.unanswered),
        };
        Ok(())
    }

    /// Counts a sign-in against `day` (days since the epoch, UTC), or `None` when the
    /// day's are spent. The first since start is free, unless the day's are spent.
    /// Stored before the site is asked, so a restart cannot grant more: one that cannot be
    /// stored fails, and stays spent in memory.
    pub(crate) async fn count_sign_in(
        &self,
        indexer_id: &IndexerId,
        session: &mut SiteSession,
        day: i64,
    ) -> Result<Option<SignInKind>, OperationError> {
        let kind = if !session.start_signed_in && !session.sign_ins.spent(day) {
            session.start_signed_in = true;
            SignInKind::Free
        } else if session.sign_ins.count(day) {
            SignInKind::Counted
        } else {
            return Ok(None);
        };
        self.write(indexer_id, session).await?;
        Ok(Some(kind))
    }

    /// Gives back a sign-in that never reached the site's answer.
    pub(crate) async fn uncount_sign_in(
        &self,
        indexer_id: &IndexerId,
        session: &mut SiteSession,
        kind: SignInKind,
    ) {
        match kind {
            SignInKind::Free => session.start_signed_in = false,
            SignInKind::Counted => session.sign_ins.uncount(),
        }
        if let Err(error) = self.write(indexer_id, session).await {
            tracing::warn!(indexer_id = %indexer_id, %error, "storing the day's sign-ins failed");
        }
    }

    async fn write(
        &self,
        indexer_id: &IndexerId,
        session: &SiteSession,
    ) -> Result<(), OperationError> {
        let Some(access) = session.access.as_ref().filter(|_| self.stored) else {
            return Ok(());
        };
        let days = DaysSignIns::seal(&self.secrets, indexer_id, access, session.sign_ins)
            .ok_or_else(|| {
                OperationError::new(ErrorKind::Internal, "sealing the day's sign-ins failed")
            })?;
        (self.store)
            .call(move |c| days_sign_ins::write(c, &days))
            .await?;
        Ok(())
    }

    /// Drops the Site session of every Indexer but `ids`, and its stored day's sign-ins.
    pub(crate) async fn forget_all_but(&self, ids: BTreeSet<IndexerId>) {
        (self.sessions.lock().unwrap_or_else(PoisonError::into_inner))
            .retain(|id, _| ids.contains(id));
        if !self.stored {
            return;
        }
        let deleted = (self.store)
            .call(move |c| days_sign_ins::delete_all_but(c, &ids))
            .await;
        if let Err(error) = deleted {
            tracing::warn!(%error, "deleting the Site sessions of removed Trackers failed");
        }
    }

    /// Holds the session's form sign-in, in the Store too so a restart keeps it.
    pub(crate) async fn hold(
        &self,
        indexer_id: &IndexerId,
        session: &mut SiteSession,
        hold: Hold,
        access: &Access,
    ) {
        if !self.stored {
            session.held = Some(hold);
            return;
        }
        let stored = SignInHoldRecord::new(indexer_id, &hold, access).await;
        session.held = Some(hold);
        let written = match stored {
            Ok(stored) => (self
                .store
                .call(move |c| sign_in_hold::write(c, &stored))
                .await)
                .map_err(OperationError::from),
            Err(error) => Err(error),
        };
        if let Err(error) = written {
            tracing::warn!(indexer_id = %indexer_id, %error, "storing a Sign-in hold failed: a restart releases it");
        }
    }

    /// Clears the Indexer's Sign-in hold and logs `tracker.auth_hold_cleared`. Waits for a
    /// sign-in under way.
    pub(crate) async fn clear(
        &self,
        indexer_id: &IndexerId,
        by: &Caller,
    ) -> Result<(SignInHold, LoggedEvent), OperationError> {
        let session = self.of(indexer_id);
        let mut session = session.lock().await;
        let id = indexer_id.clone();
        let event = Event::TrackerAuthHoldCleared {
            by: by.to_string(),
            indexer_id: indexer_id.clone(),
        };
        // One no call has read since start is in the Store alone.
        let in_memory = session.held.clone();
        let cleared = (self.store)
            .call(move |c| {
                let tx = c.transaction()?;
                let stored = sign_in_hold::read(&tx, &id)?;
                sign_in_hold::delete(&tx, &id)?;
                let Some(hold) = in_memory.or_else(|| stored.map(|stored| stored.hold())) else {
                    return Ok(None);
                };
                let logged = event_log::append(&tx, &event)?;
                tx.commit()?;
                Ok(Some((hold.served(), logged)))
            })
            .await?;
        session.held = None;
        cleared.ok_or_else(|| {
            OperationError::new(
                ErrorKind::NotFound,
                format!("no Sign-in hold on Tracker {indexer_id}"),
            )
        })
    }

    /// Held across a sign-in, so a poll and a search racing sign in once.
    pub(crate) fn of(&self, indexer_id: &IndexerId) -> Arc<tokio::sync::Mutex<SiteSession>> {
        // A poisoned map is reset: losing it costs each Indexer one sign-in.
        let mut sessions = match self.sessions.lock() {
            Ok(sessions) => sessions,
            Err(poisoned) => {
                let mut sessions = poisoned.into_inner();
                *sessions = HashMap::default();
                self.sessions.clear_poison();
                sessions
            }
        };
        Arc::clone(sessions.entry(indexer_id.clone()).or_default())
    }
}

/// A Standing with its hold, so `SignInHeld` cannot go without one.
#[derive(Clone)]
pub(crate) enum StandingDetail {
    None,
    SignedIn,
    Working,
    Refused,
    Held(Hold),
}

bowerbird_core::text_enum! {
    /// What Bowerbird holds of a Tracker's Access as it is now, without calling the site.
    pub enum Standing ("standing") {
        /// No Site session, hold or key answer held.
        None = "none",
        /// A form sign-in's cookies are held.
        SignedIn = "signed_in",
        /// No form sign-in, and the site's last answer was a page.
        Working = "working",
        /// No form sign-in, and the site's last answer was `signed_out`, a 401 or a 403.
        Refused = "refused",
        /// A Sign-in hold: no form sign-in is tried.
        SignInHeld = "sign_in_held",
    }
}

impl From<&StandingDetail> for Standing {
    fn from(detail: &StandingDetail) -> Self {
        match detail {
            StandingDetail::None => Self::None,
            StandingDetail::SignedIn => Self::SignedIn,
            StandingDetail::Working => Self::Working,
            StandingDetail::Refused => Self::Refused,
            StandingDetail::Held(_) => Self::SignInHeld,
        }
    }
}

/// The site's last answer to a Tracker with no form sign-in.
pub(crate) enum KeyAnswer {
    Page,
    SignedOut,
}

#[derive(Default)]
pub(crate) struct SiteSession {
    /// The Access it was made with: once that changes, a person acted.
    access: Option<Access>,
    /// The Adapter its cookies were made under. In memory alone, so a
    /// session is kept across a switch made while Bowerbird is stopped.
    adapter: Option<AdapterId>,
    pub(crate) cookies: Jar,
    sign_ins: SignIns,
    /// Trying again would only count against the account.
    pub(crate) held: Option<Hold>,
    /// The free sign-in after start is made. In memory alone, kept across an Access change.
    start_signed_in: bool,
    /// In memory alone: a start makes its free sign-in anyway.
    pub(crate) unanswered: Unanswered,
}

/// The last hour's sign-ins the site gave no answer to, at most
/// [`UNANSWERED_SIGN_INS_PER_HOUR`].
#[derive(Default)]
pub(crate) struct Unanswered {
    at: VecDeque<i64>,
    last: Option<OperationError>,
}

impl Unanswered {
    /// The error a sign-in at `now` fails with untried, while the hour's are spent.
    pub(crate) fn spent(&mut self, now: i64) -> Option<OperationError> {
        while self.at.front().is_some_and(|at| now - at >= 3600) {
            self.at.pop_front();
        }
        if self.at.len() < UNANSWERED_SIGN_INS_PER_HOUR {
            return None;
        }
        let last = self.last.as_ref()?;
        let mut error = last.clone();
        error.message = format!(
            "{UNANSWERED_SIGN_INS_PER_HOUR} sign-ins unanswered within the hour: {}",
            last.message
        );
        Some(error)
    }

    pub(crate) fn note(&mut self, now: i64, error: &OperationError) {
        self.at.push_back(now);
        self.last = Some(error.clone());
    }
}

/// A sign-in [`SiteSessions::count_sign_in`] granted.
#[derive(Clone, Copy)]
pub(crate) enum SignInKind {
    /// The first since start, outside the day's count.
    Free,
    Counted,
}

/// A UTC day's form sign-ins, at most [`SIGN_INS_PER_DAY`].
#[derive(Clone, Copy, Default, Serialize, Deserialize)]
pub(crate) struct SignIns {
    /// Days since the epoch.
    #[serde(with = "bowerbird_core::date::stored_day")]
    day: i64,
    count: u32,
}

impl SignIns {
    fn spent(&self, day: i64) -> bool {
        self.day == day && self.count >= SIGN_INS_PER_DAY
    }

    fn count(&mut self, day: i64) -> bool {
        if self.day != day {
            *self = Self { day, count: 0 };
        }
        if self.spent(day) {
            return false;
        }
        self.count += 1;
        true
    }

    fn uncount(&mut self) {
        self.count = self.count.saturating_sub(1);
    }
}

/// Cookies one session keeps: each is looked for in every page, in each spelling. A site sets
/// a handful.
const MAX_COOKIES: usize = 50;
/// Their names and values together: servers refuse a longer Cookie header.
const MAX_JAR_BYTES: usize = 8_000;

/// Cookies by name. Domain, path and expiry are left to the site: every request goes to
/// the Indexer's Hosts, and an expired session shows as the Adapter's `signed_out`.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub(crate) struct Jar(BTreeMap<String, String>);

/// Names only: a value is the Site session.
impl std::fmt::Debug for Jar {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Jar")
            .field(&self.0.keys().collect::<Vec<_>>())
            .finish()
    }
}

impl Jar {
    /// `a=1; b=2`, as a Cookie header reads.
    #[cfg(test)]
    fn from_header(text: &str) -> Self {
        Self(
            text.split(';')
                .filter_map(|pair| {
                    let (name, value) = pair.split_once('=')?;
                    let name = name.trim();
                    (!name.is_empty()).then(|| (name.to_owned(), value.trim().to_owned()))
                })
                .collect(),
        )
    }

    /// Takes each Set-Cookie; one emptied, `deleted` or with `Max-Age=0` goes. Past
    /// [`MAX_COOKIES`] or [`MAX_JAR_BYTES`] a new one is not taken, except `session`, the
    /// Adapter's `session_cookie`: others make room for it.
    pub(crate) fn take(&mut self, headers: &HeaderMap, session: Option<&str>) {
        for header in headers.get_all(SET_COOKIE) {
            let Ok(text) = header.to_str() else { continue };
            let mut parts = text.split(';');
            let Some((name, value)) = parts.next().and_then(|pair| pair.split_once('=')) else {
                continue;
            };
            let (name, value) = (name.trim(), value.trim().trim_matches('"'));
            let gone = value.is_empty()
                || value == "deleted"
                || parts.any(|part| part.trim().eq_ignore_ascii_case("max-age=0"));
            if gone {
                self.0.remove(name);
            } else if !name.is_empty() {
                self.put(name, value, session == Some(name));
            }
        }
    }

    fn put(&mut self, name: &str, value: &str, session: bool) {
        let old = self.0.remove(name);
        while session && !self.has_room(name, value) && self.0.pop_last().is_some() {}
        if self.has_room(name, value) {
            self.0.insert(name.to_owned(), value.to_owned());
        } else if let Some(old) = old {
            self.0.insert(name.to_owned(), old);
        }
    }

    fn has_room(&self, name: &str, value: &str) -> bool {
        let held: usize = self.0.iter().map(|(n, v)| n.len() + v.len()).sum();
        self.0.len() < MAX_COOKIES && held + name.len() + value.len() <= MAX_JAR_BYTES
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(crate) fn has(&self, name: &str) -> bool {
        self.0.contains_key(name)
    }

    pub(crate) fn header(&self) -> Option<String> {
        let pairs: Vec<String> = self.0.iter().map(|(n, v)| format!("{n}={v}")).collect();
        (!pairs.is_empty()).then(|| pairs.join("; "))
    }

    /// The cookies worth marking, by name: a short value (a user number) would mark every
    /// match in a page, sizes and ids included.
    pub(crate) fn cookies(&self) -> impl Iterator<Item = (&str, &str)> {
        (self.0.iter())
            .filter(|(_, value)| value.len() >= 8)
            .map(|(name, value)| (name.as_str(), value.as_str()))
    }

    /// Each cookie as the Access name its marker carries, `session.<cookie>`, so an Adapter
    /// can send one back in a form (a token the site also set as a cookie).
    pub(crate) fn access(&self, access: Access) -> Access {
        (self.cookies()).fold(access, |access, (name, value)| {
            access.with(&format!("{SESSION}.{name}"), value)
        })
    }
}

/// The marker name a Site session's values take, before `.<cookie>`.
const SESSION: &str = "session";

#[cfg(test)]
mod tests {
    use reqwest::header::HeaderValue;

    use super::*;

    #[test]
    fn a_jar_takes_set_cookies_and_drops_cleared_ones() {
        let mut jar = Jar::from_header("uid=12; pass=abcdef0123456789");
        let mut headers = HeaderMap::new();
        for cookie in [
            "sid=0123456789abcdef; Path=/; HttpOnly; Max-Age=3600",
            "uid=; Path=/",
            "pass=deleted; Max-Age=0",
            "lang=\"en\"",
        ] {
            headers.append(SET_COOKIE, HeaderValue::from_static(cookie));
        }
        jar.take(&headers, None);
        assert_eq!(jar.header().unwrap(), "lang=en; sid=0123456789abcdef");
        assert_eq!(
            jar.cookies().collect::<Vec<_>>(),
            [("sid", "0123456789abcdef")]
        );
        assert_eq!(format!("{jar:?}"), r#"Jar(["lang", "sid"])"#);
    }

    #[test]
    fn a_full_jar_takes_no_more_but_the_session_cookie() {
        let set = |cookies: Vec<String>| -> HeaderMap {
            (cookies.iter())
                .map(|cookie| (SET_COOKIE, HeaderValue::from_str(cookie).unwrap()))
                .collect()
        };
        let mut jar = Jar::default();
        jar.take(
            &set((0..200).map(|i| format!("c{i:03}=v")).collect()),
            Some("sid"),
        );
        assert_eq!(jar.0.len(), MAX_COOKIES);
        jar.take(
            &set(vec!["sid=in".into(), "c000=new".into(), "late=v".into()]),
            Some("sid"),
        );
        assert_eq!(jar.0.len(), MAX_COOKIES);
        assert_eq!(jar.0["sid"], "in");
        assert_eq!(jar.0["c000"], "new", "one it has is renewed");
        assert!(!jar.has("late"));

        let long = "v".repeat(MAX_JAR_BYTES - 10);
        let mut jar = Jar::default();
        jar.take(
            &set(vec![format!("a={long}"), format!("b={long}")]),
            Some("sid"),
        );
        assert!(jar.has("a") && !jar.has("b"));
        jar.take(&set(vec![format!("sid={long}")]), Some("sid"));
        assert!(jar.has("sid") && !jar.has("a"));
    }

    #[test]
    fn sign_ins_are_counted_per_day() {
        let mut sign_ins = SignIns::default();
        for _ in 0..SIGN_INS_PER_DAY {
            assert!(sign_ins.count(10));
        }
        assert!(!sign_ins.count(10), "spent");
        assert!(sign_ins.count(11), "a new day");
    }

    #[tokio::test]
    async fn a_new_access_starts_afresh() {
        let dir = tempfile::tempdir().unwrap();
        let sessions = SiteSessions::new(
            Store::open(dir.path().join("bowerbird.db"), &[crate::TABLES]).unwrap(),
            bowerbird_secrets::testing::secrets().1,
        );
        let id = IndexerId::new("site");
        let access = Access::default().with("password", "one");
        let adapter = AdapterId::new("form");
        let mut session = SiteSession::default();
        sessions
            .settle(&id, &mut session, &access, &adapter)
            .await
            .unwrap();
        session.cookies = Jar::from_header("sid=x");
        sessions
            .settle(&id, &mut session, &access, &adapter)
            .await
            .unwrap();
        assert!(!session.cookies.is_empty(), "the same access keeps it");
        let two = Access::default().with("password", "two");
        sessions
            .settle(&id, &mut session, &two, &adapter)
            .await
            .unwrap();
        assert!(session.cookies.is_empty());
        sessions
            .settle(&id, &mut session, &access, &adapter)
            .await
            .unwrap();
        assert!(session.cookies.is_empty(), "the row was deleted");
    }

    /// Else a start whose first sign-in never left loses its free one.
    #[tokio::test]
    async fn a_starts_sign_in_that_never_reached_the_site_is_given_back() {
        let dir = tempfile::tempdir().unwrap();
        let sessions = SiteSessions::new(
            Store::open(dir.path().join("bowerbird.db"), &[crate::TABLES]).unwrap(),
            bowerbird_secrets::testing::secrets().1,
        );
        let id = IndexerId::new("site");
        let access = Access::default().with("password", "one");
        let mut session = SiteSession::default();
        sessions
            .settle(&id, &mut session, &access, &AdapterId::new("form"))
            .await
            .unwrap();
        let start = sessions.count_sign_in(&id, &mut session, 10).await.unwrap();
        assert!(matches!(start, Some(SignInKind::Free)));
        sessions
            .uncount_sign_in(&id, &mut session, SignInKind::Free)
            .await;
        let again = sessions.count_sign_in(&id, &mut session, 10).await.unwrap();
        assert!(matches!(again, Some(SignInKind::Free)), "given back");
    }

    /// Stored records are forever: an older build held a sign-in its site never answered.
    #[tokio::test]
    async fn a_hold_stored_as_unanswered_is_lifted_at_start() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().join("bowerbird.db"), &[crate::TABLES]).unwrap();
        let sessions = SiteSessions::new(store.clone(), bowerbird_secrets::testing::secrets().1);
        let id = IndexerId::new("site");
        let access = Access::default().with("password", "one");
        let hold = |why| Hold {
            error: OperationError::new(
                ErrorKind::Unavailable,
                "tracker.example: connection closed",
            ),
            since: 1_766_276_902,
            why,
        };
        for (why, held) in [(HoldWhy::Unanswered, false), (HoldWhy::Unexpected, true)] {
            let stored = SignInHoldRecord::new(&id, &hold(why), &access)
                .await
                .unwrap();
            store
                .call(move |c| sign_in_hold::write(c, &stored))
                .await
                .unwrap();
            let mut session = SiteSession::default();
            sessions
                .settle(&id, &mut session, &access, &AdapterId::new("form"))
                .await
                .unwrap();
            assert_eq!(session.held.is_some(), held, "{why:?}");
            let read = store.call({
                let id = id.clone();
                move |c| Ok(sign_in_hold::read(c, &id)?.is_some())
            });
            assert_eq!(read.await.unwrap(), held, "{why:?}");
        }
    }

    #[test]
    fn unanswered_sign_ins_are_capped_per_hour() {
        let mut unanswered = Unanswered::default();
        let error =
            OperationError::new(ErrorKind::Unavailable, "tracker.example: connection closed");
        for minute in 0..UNANSWERED_SIGN_INS_PER_HOUR as i64 {
            assert!(unanswered.spent(minute * 60).is_none());
            unanswered.note(minute * 60, &error);
        }
        let spent = unanswered.spent(59 * 60).unwrap();
        assert_eq!(spent.kind, ErrorKind::Unavailable);
        assert_eq!(spent.indexer_failing, None);
        assert_eq!(
            spent.message,
            "4 sign-ins unanswered within the hour: tracker.example: connection closed"
        );
        assert!(unanswered.spent(3600).is_none(), "the first is an hour old");
    }

    #[test]
    fn a_sign_in_that_never_reached_the_site_is_given_back() {
        let mut sign_ins = SignIns::default();
        for _ in 0..SIGN_INS_PER_DAY {
            assert!(sign_ins.count(10));
            sign_ins.uncount();
        }
        assert!(sign_ins.count(10), "the site is back");
    }
}
