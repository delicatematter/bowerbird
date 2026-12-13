//! Site sessions: the cookies a form sign-in got, kept per Indexer in memory alone.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};

use bowerbird_core::id::IndexerId;
use bowerbird_core::{Access, OperationError};
use reqwest::header::{HeaderMap, SET_COOKIE};

use crate::link_access::LinkAccess;

/// Form sign-ins an Indexer may make in a UTC day, its first included. Each is a few
/// Site requests counted against the daily quota, and sites lock accounts that sign in
/// too often.
pub const SIGN_INS_PER_DAY: u32 = 3;

/// Requests one sign-in may take: a form token, the form, a redirect or two.
/// `login` runs once more to read the last request's answer.
pub(crate) const SIGN_IN_STEPS: usize = 4;

/// Each Indexer's Site session and Link Access, shared by every build of it so a Config
/// apply keeps them.
#[derive(Clone, Default)]
pub struct SiteSessions {
    sessions: Arc<Mutex<HashMap<IndexerId, Arc<tokio::sync::Mutex<SiteSession>>>>>,
    /// Apart from the sessions: a sign-in holds its session's lock across Site requests,
    /// each of which learns Link Access.
    links: LinkAccess,
}

impl SiteSessions {
    pub(crate) fn links(&self) -> &LinkAccess {
        &self.links
    }

    /// The Indexer's Site session as made with `access`. One made with another Access is
    /// replaced on the next call, so it is none; so is one a sign-in under way holds.
    pub(crate) fn standing(&self, indexer_id: &IndexerId, access: &Access) -> Standing {
        let session = match self.sessions.lock() {
            Ok(sessions) => sessions.get(indexer_id).cloned(),
            Err(_) => None,
        };
        let Some(session) = session else {
            return Standing::NoSession;
        };
        let Ok(session) = session.try_lock() else {
            return Standing::NoSession;
        };
        if session.access.as_ref() != Some(access) {
            return Standing::NoSession;
        }
        if !session.cookies.is_empty() {
            return Standing::SignedIn;
        }
        match &session.refused {
            Some(refused) => Standing::Refused(refused.clone()),
            None => Standing::NoSession,
        }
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

/// An Indexer's Site session as `indexer_list` reports it, read without calling the site.
pub(crate) enum Standing {
    NoSession,
    /// A form sign-in's cookies are held.
    SignedIn,
    Refused(Refused),
}

#[derive(Default)]
pub(crate) struct SiteSession {
    /// The Access it was made with: once that changes, a person acted.
    access: Option<Access>,
    pub(crate) cookies: Jar,
    day: i64,
    sign_ins: u32,
    /// A sign-in the site turned down (a wrong password, a second factor): held until
    /// the Access changes, as trying again would only count against the account.
    pub(crate) refused: Option<Refused>,
}

#[derive(Clone)]
pub(crate) struct Refused {
    pub(crate) error: OperationError,
    /// A Challenge, which a later Sign-in of the script may get past.
    pub(crate) challenge: bool,
}

impl SiteSession {
    /// Starts afresh when the Access changed since this session was made.
    pub(crate) fn for_access(&mut self, access: &Access) {
        if self.access.as_ref() != Some(access) {
            *self = Self {
                access: Some(access.clone()),
                ..Self::default()
            };
        }
    }

    /// Counts a sign-in against `day` (days since the epoch, UTC), or `false` when the
    /// day's are spent.
    pub(crate) fn count_sign_in(&mut self, day: i64) -> bool {
        if self.day != day {
            self.day = day;
            self.sign_ins = 0;
        }
        if self.sign_ins >= SIGN_INS_PER_DAY {
            return false;
        }
        self.sign_ins += 1;
        true
    }

    /// Gives back a sign-in that never reached the site's answer.
    pub(crate) fn uncount_sign_in(&mut self) {
        self.sign_ins = self.sign_ins.saturating_sub(1);
    }
}

/// Cookies by name. Domain, path and expiry are left to the site: every request goes to
/// the Indexer's Hosts, and an expired session shows as the script's `signed_out`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Jar(BTreeMap<String, String>);

impl Jar {
    /// `a=1; b=2`, as a browser's Cookie header and a pasted cookie read.
    pub(crate) fn pasted(text: &str) -> Self {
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

    /// Takes each Set-Cookie; one emptied, `deleted` or with `Max-Age=0` goes.
    pub(crate) fn take(&mut self, headers: &HeaderMap) {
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
                self.0.insert(name.to_owned(), value.to_owned());
            }
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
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

    /// Each cookie as the Access name its marker carries, `session.<cookie>`, so a script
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
        let mut jar = Jar::pasted("uid=12; pass=abcdef0123456789");
        let mut headers = HeaderMap::new();
        for cookie in [
            "sid=0123456789abcdef; Path=/; HttpOnly; Max-Age=3600",
            "uid=; Path=/",
            "pass=deleted; Max-Age=0",
            "lang=\"en\"",
        ] {
            headers.append(SET_COOKIE, HeaderValue::from_static(cookie));
        }
        jar.take(&headers);
        assert_eq!(jar.header().unwrap(), "lang=en; sid=0123456789abcdef");
        assert_eq!(
            jar.cookies().collect::<Vec<_>>(),
            [("sid", "0123456789abcdef")]
        );
    }

    #[test]
    fn sign_ins_are_counted_per_day_and_a_new_access_starts_afresh() {
        let mut session = SiteSession::default();
        let access = Access::default().with("password", "one");
        session.for_access(&access);
        for _ in 0..SIGN_INS_PER_DAY {
            assert!(session.count_sign_in(10));
        }
        assert!(!session.count_sign_in(10), "spent");
        assert!(session.count_sign_in(11), "a new day");
        session.cookies = Jar::pasted("sid=x");
        session.for_access(&access);
        assert!(!session.cookies.is_empty(), "the same access keeps it");
        session.for_access(&Access::default().with("password", "two"));
        assert!(session.cookies.is_empty());
    }

    #[test]
    fn a_sign_in_that_never_reached_the_site_is_given_back() {
        let mut session = SiteSession::default();
        for _ in 0..SIGN_INS_PER_DAY {
            assert!(session.count_sign_in(10));
            session.uncount_sign_in();
        }
        assert!(session.count_sign_in(10), "the site is back");
    }
}
