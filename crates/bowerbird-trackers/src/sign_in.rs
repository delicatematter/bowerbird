//! Site sessions: the cookies a form sign-in got and its Sign-in hold, kept per Tracker in
//! memory and in the Store.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use bowerbird_core::id::TrackerId;
use bowerbird_core::store::{Store, event_log};
use bowerbird_core::{Access, Caller, ErrorKind, Event, LoggedEvent, OperationError};
use bowerbird_secrets::Secrets;
use reqwest::header::{HeaderMap, SET_COOKIE};
use serde::{Deserialize, Serialize};

use crate::capabilities::Capabilities;
use crate::link_access::LinkAccess;
use crate::sign_in_hold::{self, Hold, SignInHold, SignInHoldRecord};
use crate::stored_session::{self, StoredSession};
use crate::trackers::CalledWith;

/// Seconds until a failed form sign-in is tried again; each further failure in a row doubles
/// them, up to [`LONGEST_WAIT`].
const FIRST_WAIT: i64 = 5 * 60;
const LONGEST_WAIT: i64 = 24 * 60 * 60;

/// Requests one sign-in may take: a form token, the form, a redirect or two.
/// `login` runs once more to read the last request's answer.
pub(crate) const SIGN_IN_STEPS: usize = 4;

/// Each Tracker's Site session and Link Access, shared by every build of it so a Config
/// apply keeps them.
#[derive(Clone)]
pub struct SiteSessions {
    sessions: Arc<Mutex<HashMap<TrackerId, Arc<tokio::sync::Mutex<SiteSession>>>>>,
    /// Apart from the sessions: a sign-in holds its session's lock across Site requests,
    /// each of which learns Link Access.
    links: LinkAccess,
    capabilities: Capabilities,
    keys: Arc<Mutex<HashMap<TrackerId, (Access, KeyAnswer)>>>,
    /// Bowerbird is stopping: a sign-in cut off now is no failure.
    stopping: Arc<AtomicBool>,
    store: Store,
    secrets: Secrets,
    /// Sessions and holds go in the Store.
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

    /// The Tracker's Site session as made `with` what it calls its site with now. One a sign-in
    /// under way holds is none.
    pub(crate) async fn standing(
        &self,
        tracker_id: &TrackerId,
        with: &CalledWith,
    ) -> StandingDetail {
        let session = self.of(tracker_id);
        let Ok(mut session) = session.try_lock() else {
            return StandingDetail::None;
        };
        if let Err(error) = self.settle(tracker_id, &mut session, with).await {
            tracing::warn!(tracker_id = %tracker_id, %error, "reading a site session failed");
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
    pub(crate) fn key_answered(&self, tracker_id: &TrackerId, access: &Access, answer: KeyAnswer) {
        let answer = (access.clone(), answer);
        (self.keys.lock().unwrap_or_else(PoisonError::into_inner))
            .insert(tracker_id.clone(), answer);
    }

    /// The site's last answer to a Tracker with no form sign-in, made with `access`.
    pub(crate) fn key_standing(&self, tracker_id: &TrackerId, access: &Access) -> StandingDetail {
        let keys = self.keys.lock().unwrap_or_else(PoisonError::into_inner);
        match keys.get(tracker_id) {
            Some((made_with, KeyAnswer::Page)) if made_with == access => StandingDetail::Working,
            Some((made_with, KeyAnswer::SignedOut)) if made_with == access => {
                StandingDetail::Refused
            }
            _ => StandingDetail::None,
        }
    }

    /// Makes `session` the one for `with`. On its first use since start, or once any of that
    /// changed, it is the stored one: its cookies if they were got with this Access and Adapter,
    /// its hold if it was made with this Access. One made with others is deleted. A person who
    /// changed anything ends the wait for the next sign-in too.
    pub(crate) async fn settle(
        &self,
        tracker_id: &TrackerId,
        session: &mut SiteSession,
        with: &CalledWith,
    ) -> Result<(), OperationError> {
        if session.with.as_ref() == Some(with) {
            return Ok(());
        }
        let mut settled = SiteSession {
            with: Some(with.clone()),
            ..SiteSession::default()
        };
        if self.stored {
            let id = tracker_id.clone();
            let (hold, stored) = (self.store)
                .call(move |c| {
                    // One that cannot be read costs a sign-in, not every call.
                    let stored = stored_session::read(c, &id).unwrap_or_else(|error| {
                        tracing::warn!(tracker_id = %id, %error, "a site session cannot be read");
                        None
                    });
                    Ok((sign_in_hold::read(c, &id)?, stored))
                })
                .await?;
            match hold {
                Some(hold) if hold.made_with(&with.access).await? => {
                    settled.held = Some(hold.hold());
                }
                Some(_) => {
                    let id = tracker_id.clone();
                    (self.store)
                        .call(move |c| sign_in_hold::delete(c, &id))
                        .await?;
                }
                None => {}
            }
            match stored.map(|stored| stored.open(&self.secrets, with)) {
                Some(Some(cookies)) => {
                    settled.cookies = cookies;
                    settled.worked = true;
                }
                Some(None) => self.delete(tracker_id).await,
                None => {}
            }
        }
        *session = settled;
        Ok(())
    }

    /// Takes the cookies a sign-in got, or those the site renewed since.
    pub(crate) async fn keep(
        &self,
        tracker_id: &TrackerId,
        session: &mut SiteSession,
        cookies: Jar,
    ) {
        session.cookies = cookies;
        let Some(with) = session.with.as_ref().filter(|_| self.stored) else {
            return;
        };
        let Some(stored) = StoredSession::seal(&self.secrets, tracker_id, with, &session.cookies)
        else {
            tracing::warn!(tracker_id = %tracker_id, "sealing a site session failed: a restart signs in again");
            return;
        };
        let written = (self.store)
            .call(move |c| stored_session::write(c, &stored))
            .await;
        if let Err(error) = written {
            tracing::warn!(tracker_id = %tracker_id, %error, "storing a site session failed: a restart signs in again");
        }
    }

    /// The site refused the session, so it goes.
    pub(crate) async fn end(&self, tracker_id: &TrackerId, session: &mut SiteSession) {
        session.cookies = Jar::default();
        if self.stored {
            self.delete(tracker_id).await;
        }
    }

    async fn delete(&self, tracker_id: &TrackerId) {
        let id = tracker_id.clone();
        let deleted = self.store.call(move |c| stored_session::delete(c, &id));
        if let Err(error) = deleted.await {
            tracing::warn!(tracker_id = %tracker_id, %error, "deleting a site session failed");
        }
    }

    /// Ends the wait for the Tracker's next sign-in: a person asks for one now.
    pub(crate) async fn sign_in_now(&self, tracker_id: &TrackerId) {
        let session = self.of(tracker_id);
        session.lock().await.failed = FailedSignIns::default();
    }

    /// Drops the Site session of every Tracker but `ids`, the stored one too.
    pub(crate) async fn forget_all_but(&self, ids: BTreeSet<TrackerId>) {
        (self.sessions.lock().unwrap_or_else(PoisonError::into_inner))
            .retain(|id, _| ids.contains(id));
        if !self.stored {
            return;
        }
        let deleted = (self.store)
            .call(move |c| stored_session::delete_all_but(c, &ids))
            .await;
        if let Err(error) = deleted {
            tracing::warn!(%error, "deleting the site sessions of removed trackers failed");
        }
    }

    /// Holds the session's form sign-in, in the Store too so a restart keeps it.
    pub(crate) async fn hold(
        &self,
        tracker_id: &TrackerId,
        session: &mut SiteSession,
        hold: Hold,
        access: &Access,
    ) {
        if !self.stored {
            session.held = Some(hold);
            return;
        }
        let stored = SignInHoldRecord::new(tracker_id, &hold, access).await;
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
            tracing::warn!(tracker_id = %tracker_id, %error, "storing a sign-in hold failed: a restart releases it");
        }
    }

    /// Clears the Tracker's Sign-in hold and logs `tracker.auth_hold_cleared`. Waits for a
    /// sign-in under way.
    pub(crate) async fn clear(
        &self,
        tracker_id: &TrackerId,
        by: &Caller,
    ) -> Result<(SignInHold, LoggedEvent), OperationError> {
        let session = self.of(tracker_id);
        let mut session = session.lock().await;
        let id = tracker_id.clone();
        let event = Event::TrackerAuthHoldCleared {
            by: by.to_string(),
            tracker_id: tracker_id.clone(),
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
                format!("no sign-in hold on tracker {tracker_id}"),
            )
        })
    }

    /// Held across a sign-in, so a poll and a search racing sign in once.
    pub(crate) fn of(&self, tracker_id: &TrackerId) -> Arc<tokio::sync::Mutex<SiteSession>> {
        // A poisoned map is reset: losing it costs each Tracker one sign-in.
        let mut sessions = match self.sessions.lock() {
            Ok(sessions) => sessions,
            Err(poisoned) => {
                let mut sessions = poisoned.into_inner();
                *sessions = HashMap::default();
                self.sessions.clear_poison();
                sessions
            }
        };
        Arc::clone(sessions.entry(tracker_id.clone()).or_default())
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
    /// What Bowerbird holds of a tracker's access as it is now, without calling the site.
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
    /// What it was made with: once that changes, a person acted.
    with: Option<CalledWith>,
    pub(crate) cookies: Jar,
    /// A page came with its cookies, or a start found it stored. One the site refuses before
    /// that is a failed sign-in.
    pub(crate) worked: bool,
    /// Trying again would only count against the account.
    pub(crate) held: Option<Hold>,
    /// In memory alone: a start tries at once.
    pub(crate) failed: FailedSignIns,
}

/// Sign-ins that failed in a row with no refusal of the password.
#[derive(Default)]
pub(crate) struct FailedSignIns {
    in_a_row: u32,
    /// When the next may be tried, Unix seconds, and the last one's error.
    next: Option<(i64, OperationError)>,
}

impl FailedSignIns {
    /// The error a sign-in at `now` fails with untried.
    pub(crate) fn waiting(&self, now: i64) -> Option<OperationError> {
        let (at, error) = self.next.as_ref()?;
        (now < *at).then(|| error.clone())
    }

    pub(crate) fn note(&mut self, now: i64, error: &OperationError) {
        let wait = (0..self.in_a_row).fold(FIRST_WAIT, |wait, _| (wait * 2).min(LONGEST_WAIT));
        self.in_a_row = self.in_a_row.saturating_add(1);
        self.next = Some((now.saturating_add(wait), error.clone()));
    }
}

/// Cookies one session keeps: each is looked for in every page, in each spelling. A site sets
/// a handful.
const MAX_COOKIES: usize = 50;
/// Their names and values together: servers refuse a longer Cookie header.
const MAX_JAR_BYTES: usize = 8_000;

/// Cookies by name. Domain, path and expiry are left to the site: every request goes to
/// the Tracker's Hosts, and an expired session shows as the Adapter's `signed_out`.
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
    fn a_failed_sign_in_waits_twice_as_long_each_time_up_to_a_day() {
        let mut failed = FailedSignIns::default();
        let error = OperationError::new(ErrorKind::Unavailable, "timed_out · tracker.example");
        let mut now = 0;
        let waits = [5, 10, 20, 40, 80, 160, 320, 640, 1280, 1440, 1440];
        for minutes in waits {
            assert!(failed.waiting(now).is_none(), "{minutes}");
            failed.note(now, &error);
            now += minutes * 60;
            let waiting = failed.waiting(now - 1).unwrap();
            assert_eq!(waiting.message, error.message, "{minutes}");
        }
    }
}
