//! Stub sites that sign in. `/sites/form` signs in with a user name and password on an
//! HTML form and lists in HTML pages, as older private trackers do; `/sites/cookie` takes
//! a cookie pasted from a browser and answers JSON. Both redirect to their sign-in page
//! when they do not know the caller, as such sites do, rather than answering 401.

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::sync::{Arc, Mutex};

use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Form, Router};
use serde_json::{Value, json};

use crate::sites::{
    Ask, Found, SiteFault, Sites, category, is_feed, leechers, page_offset, published,
    search_params,
};
use crate::torznab::{StubRelease, escape};

/// The only user name `/sites/form` takes.
pub const SITE_USER: &str = "stub-user";
/// The only password `/sites/form` takes: a fixed test value.
pub const SITE_PASSWORD: &str = "stub-password-0123456789abcdef";
/// The cookie `/sites/cookie` takes, as a browser would show it to paste: a fixed test
/// value.
pub const SITE_COOKIE: &str = "uid=4242; pass=stub-cookie-0123456789abcdef";

/// How long a form session lasts, on the Stubs' clock.
const SESSION_SECONDS: i64 = 3600;
const FORM_PAGE: usize = 50;
const COOKIE_MAX: usize = 50;

/// What the form site keeps: the form tokens it gave and the sessions it opened.
#[derive(Clone, Default)]
pub(crate) struct SiteSessions(Arc<Mutex<Kept>>);

#[derive(Default)]
struct Kept {
    tokens: HashSet<String>,
    sessions: HashMap<String, Session>,
    given: Vec<String>,
    /// The session the `expired` fault ends: the first opened under it.
    expiring: Option<String>,
    sign_ins: usize,
}

struct Session {
    until: i64,
    pages: u32,
}

impl SiteSessions {
    fn kept(&self) -> std::sync::MutexGuard<'_, Kept> {
        match self.0.lock() {
            Ok(kept) => kept,
            Err(poisoned) => poisoned.into_inner(),
        }
    }

    pub(crate) fn given(&self) -> Vec<String> {
        self.kept().given.clone()
    }

    pub(crate) fn sign_ins(&self) -> usize {
        self.kept().sign_ins
    }

    fn token(&self) -> String {
        // Digits only, so a recorded sign-in page is never taken for one holding a key.
        let token = getrandom::u64().unwrap_or_default().to_string();
        self.kept().tokens.insert(token.clone());
        token
    }

    fn open(&self, ask: &Ask) -> String {
        let session = format!(
            "{:016x}{:016x}",
            getrandom::u64().unwrap_or_default(),
            getrandom::u64().unwrap_or_default()
        );
        let mut kept = self.kept();
        let until = crate::stubs::now().as_second() + SESSION_SECONDS;
        kept.sessions
            .insert(session.clone(), Session { until, pages: 0 });
        kept.given.push(session.clone());
        if ask.is(SiteFault::Expired) && kept.expiring.is_none() {
            kept.expiring = Some(session.clone());
        }
        session
    }

    /// Whether the session in `headers` is open, counting this page against it.
    fn admits(&self, headers: &HeaderMap) -> bool {
        let Some(session) = cookie(headers, "sid") else {
            return false;
        };
        let mut kept = self.kept();
        let expiring = kept.expiring.as_ref() == Some(&session);
        let now = crate::stubs::now().as_second();
        let Some(open) = kept.sessions.get_mut(&session) else {
            return false;
        };
        let ended = open.until <= now || (expiring && open.pages >= 1);
        if ended {
            kept.sessions.remove(&session);
            return false;
        }
        open.pages += 1;
        true
    }
}

/// The value of cookie `name` in the request's Cookie headers.
fn cookie(headers: &HeaderMap, name: &str) -> Option<String> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(';'))
        .find_map(|pair| {
            let (key, value) = pair.split_once('=')?;
            (key.trim() == name).then(|| value.trim().to_owned())
        })
}

pub(crate) fn routes() -> Router<Arc<Sites>> {
    Router::new()
        .route("/sites/form/login.php", get(form_page).post(form_sign_in))
        .route("/sites/form/torrents.php", get(form_torrents))
        .route("/sites/form/download.php", get(form_download))
        .route("/sites/cookie/t.json", get(cookie_torrents))
        .route(
            "/sites/cookie/download.php/{id}/{file}",
            get(cookie_download),
        )
}

/// To the sign-in page, as both sites answer a caller they do not know.
fn to_sign_in(ask: &Ask, site: &str) -> Response {
    let location = format!("{}/sites/{site}/login.php?returnto=%2F", ask.base);
    (StatusCode::FOUND, [(header::LOCATION, location)]).into_response()
}

fn html(body: String) -> Response {
    ([(header::CONTENT_TYPE, "text/html; charset=utf-8")], body).into_response()
}

// The form site.

/// The sign-in page; `error` above the form after a failed try. Reshaped, the token's
/// field is renamed, as after a site update.
fn sign_in_page(sites: &Sites, ask: &Ask, error: Option<&str>) -> Response {
    let token_field = if ask.is(SiteFault::Reshaped) {
        "csrf"
    } else {
        "token"
    };
    let error = error
        .map(|error| format!("<div class=\"error\">{}</div>\n", escape(error)))
        .unwrap_or_default();
    html(format!(
        "<!DOCTYPE html>\n<html><head><title>Sign in</title></head><body>\n{error}\
         <form id=\"login\" method=\"post\" action=\"login.php\">\n\
         <input type=\"hidden\" name=\"{token_field}\" value=\"{token}\">\n\
         <label>User name <input type=\"text\" name=\"username\"></label>\n\
         <label>Password <input type=\"password\" name=\"password\"></label>\n\
         <input type=\"submit\" value=\"Sign in\">\n</form>\n</body></html>\n",
        token = sites.sessions.token(),
    ))
}

async fn form_page(
    State(sites): State<Arc<Sites>>,
    Path(path): Path<HashMap<String, String>>,
    headers: HeaderMap,
) -> Response {
    match Ask::new(&path, &headers).await {
        Ok(ask) => sign_in_page(&sites, &ask, None),
        Err(answer) => answer,
    }
}

async fn form_sign_in(
    State(sites): State<Arc<Sites>>,
    Path(path): Path<HashMap<String, String>>,
    headers: HeaderMap,
    Form(form): Form<HashMap<String, String>>,
) -> Response {
    let ask = match Ask::new(&path, &headers).await {
        Ok(ask) => ask,
        Err(answer) => return answer,
    };
    let token_known = {
        let mut kept = sites.sessions.kept();
        kept.sign_ins += 1;
        form.get("token")
            .is_some_and(|token| kept.tokens.remove(token))
    };
    if !token_known {
        return sign_in_page(&sites, &ask, Some("The form expired. Please try again."));
    }
    let right = form.get("username").map(String::as_str) == Some(SITE_USER)
        && form.get("password").map(String::as_str) == Some(SITE_PASSWORD)
        && !ask.is(SiteFault::SignedOut);
    if !right {
        return sign_in_page(&sites, &ask, Some("Wrong user name or password."));
    }
    if ask.is(SiteFault::SecondFactor) {
        return html(
            "<!DOCTYPE html>\n<html><head><title>Two-step sign-in</title></head><body>\n\
             <form id=\"two-factor\" method=\"post\" action=\"login.php\">\n\
             <p>Enter the 6-digit code from your authenticator app.</p>\n\
             <input type=\"text\" name=\"code\" autocomplete=\"one-time-code\">\n\
             <input type=\"submit\" value=\"Verify\">\n</form>\n</body></html>\n"
                .to_owned(),
        );
    }
    let session = sites.sessions.open(&ask);
    let cookie = format!("sid={session}; Path=/; HttpOnly; Max-Age={SESSION_SECONDS}");
    let location = format!("{}/sites/form/index.php", ask.base);
    (
        StatusCode::FOUND,
        [(header::SET_COOKIE, cookie), (header::LOCATION, location)],
    )
        .into_response()
}

/// `?search=&imdb=&cat=movies|tv&page=`: HTML rows, 50 a page, a Next link while there
/// are more; no search is the Feed, newest first.
async fn form_torrents(
    State(sites): State<Arc<Sites>>,
    Path(path): Path<HashMap<String, String>>,
    headers: HeaderMap,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let ask = match Ask::new(&path, &headers).await {
        Ok(ask) => ask,
        Err(answer) => return answer,
    };
    if !sites.sessions.admits(&headers) {
        return to_sign_in(&ask, "form");
    }
    let offset = page_offset(query.get("page"), FORM_PAGE);
    let params = search_params(
        query.get("search").cloned().unwrap_or_default(),
        [
            ("imdbid", query.get("imdb").cloned()),
            ("tmdbid", None),
            ("tvdbid", None),
        ],
    );
    let found = if is_feed(&params) {
        sites.feed(&ask, offset, FORM_PAGE)
    } else {
        let mode = match query.get("cat").map(String::as_str) {
            Some("movies") => "movie",
            Some("tv") => "tvsearch",
            _ => "search",
        };
        sites.search(&ask, mode, &params, offset, FORM_PAGE)
    };
    let next = (offset + found.releases.len() < found.total).then(|| {
        let mut next: Vec<String> = (query.iter())
            .filter(|(key, _)| *key != "page")
            .map(|(key, value)| format!("{key}={}", encode(value)))
            .collect();
        next.sort();
        next.push(format!("page={}", offset / FORM_PAGE + 2));
        format!("torrents.php?{}", next.join("&amp;"))
    });
    html(form_listing(&sites, &ask, &found, next.as_deref()))
}

fn encode(text: &str) -> String {
    url::form_urlencoded::byte_serialize(text.as_bytes()).collect()
}

/// The site's own clock: Central European, written with no zone.
fn site_time(release: &StubRelease) -> String {
    jiff::tz::offset(1)
        .to_datetime(published(release))
        .strftime("%Y-%m-%d %H:%M:%S")
        .to_string()
}

fn form_listing(sites: &Sites, ask: &Ask, found: &Found, next: Option<&str>) -> String {
    let reshaped = ask.is(SiteFault::Reshaped);
    let mut body = String::from(
        "<!DOCTYPE html>\n<html><head><title>Torrents</title></head><body>\n\
         <div id=\"user\">Signed in as stub-user · <a href=\"logout.php\">Sign out</a></div>\n",
    );
    body.push_str(if reshaped {
        "<table class=\"list\">\n"
    } else {
        "<div class=\"torrents\">\n"
    });
    for release in &found.releases {
        let (id, _) = sites.list(release);
        let name = escape(&release.name);
        let gib = release.bytes as f64 / (1024.0 * 1024.0 * 1024.0);
        let (kind, word) = if category(release) == "Movies" {
            ("movies", "Movies")
        } else {
            ("tv", "TV")
        };
        if reshaped {
            let _ = writeln!(
                body,
                "<tr class=\"row\"><td><a href=\"details.php?id={id}\">{name}</a></td>\
                 <td>{gib:.2} GiB</td><td>{}</td></tr>",
                release.seeders
            );
            continue;
        }
        let imdb = release
            .ids
            .imdb
            .map(|imdb| {
                format!("<a class=\"imdb\" href=\"https://www.imdb.com/title/{imdb}/\">IMDb</a>\n")
            })
            .unwrap_or_default();
        let _ = write!(
            body,
            "<div class=\"torrent\">\n\
             <a class=\"category\" href=\"torrents.php?cat={kind}\">{word}</a>\n\
             <a class=\"name\" href=\"details.php?id={id}\" title=\"{name}\">{name}</a>\n\
             {imdb}<span class=\"size\">{gib:.2} GiB</span>\n\
             <span class=\"seeders\">{seeders}</span> <span class=\"leechers\">{leechers}</span>\n\
             <span class=\"added\">{added}</span>\n\
             <a class=\"download\" href=\"download.php?id={id}\">Download</a>\n</div>\n",
            seeders = release.seeders,
            leechers = leechers(release),
            added = site_time(release),
        );
    }
    body.push_str(if reshaped { "</table>\n" } else { "</div>\n" });
    if let Some(next) = next {
        let _ = writeln!(
            body,
            "<div class=\"pager\"><a class=\"next\" href=\"{next}\">Next</a></div>"
        );
    }
    body.push_str("</body></html>\n");
    body
}

async fn form_download(
    State(sites): State<Arc<Sites>>,
    Path(path): Path<HashMap<String, String>>,
    headers: HeaderMap,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let ask = match Ask::new(&path, &headers).await {
        Ok(ask) => ask,
        Err(answer) => return answer,
    };
    if !sites.sessions.admits(&headers) {
        return to_sign_in(&ask, "form");
    }
    sites.download(&ask, query.get("id").map_or("", String::as_str), None)
}

// The cookie site.

fn cookie_takes(ask: &Ask, headers: &HeaderMap) -> bool {
    let wanted = |name: &str| {
        let pair = SITE_COOKIE
            .split("; ")
            .find_map(|pair| pair.strip_prefix(&format!("{name}=")).map(str::to_owned));
        pair.is_some() && cookie(headers, name) == pair
    };
    wanted("uid") && wanted("pass") && !ask.is(SiteFault::SignedOut)
}

/// The site's category ids: 11 films, 7 episodes, 14 season packs.
fn cookie_category(release: &StubRelease) -> u32 {
    match (category(release), release.files.is_empty()) {
        ("Movies", _) => 11,
        (_, true) => 7,
        (_, false) => 14,
    }
}

/// `?q=&cats=11,7`: a bare array of the newest 50 that match, no paging; `q` an IMDb id
/// searches by it.
async fn cookie_torrents(
    State(sites): State<Arc<Sites>>,
    Path(path): Path<HashMap<String, String>>,
    headers: HeaderMap,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let ask = match Ask::new(&path, &headers).await {
        Ok(ask) => ask,
        Err(answer) => return answer,
    };
    if !cookie_takes(&ask, &headers) {
        return to_sign_in(&ask, "cookie");
    }
    let q = query.get("q").cloned().unwrap_or_default();
    let imdb = q.starts_with("tt").then(|| q.clone());
    let text = if imdb.is_some() { String::new() } else { q };
    let params = search_params(text, [("imdbid", imdb), ("tmdbid", None), ("tvdbid", None)]);
    let found = if is_feed(&params) {
        sites.feed(&ask, 0, COOKIE_MAX)
    } else {
        let cats = query.get("cats").map(String::as_str).unwrap_or_default();
        let mode = if cats.split(',').any(|cat| cat == "11") {
            "movie"
        } else if cats.is_empty() {
            "search"
        } else {
            "tvsearch"
        };
        sites.search(&ask, mode, &params, 0, COOKIE_MAX)
    };
    let torrents: Vec<Value> = (found.releases.iter())
        .map(|release| {
            let (id, _) = sites.list(release);
            json!({
                "t": id,
                "name": release.name,
                "c": cookie_category(release),
                "size": release.bytes,
                "seeders": release.seeders,
                "leechers": leechers(release),
                "ctime": published(release).as_second(),
                "imdb-id": release.ids.imdb.unwrap_or_default(),
                "files": release.files.len().max(1),
            })
        })
        .collect();
    if ask.is(SiteFault::Reshaped) {
        return axum::Json(json!({"torrents": torrents})).into_response();
    }
    axum::Json(Value::Array(torrents)).into_response()
}

async fn cookie_download(
    State(sites): State<Arc<Sites>>,
    Path(path): Path<HashMap<String, String>>,
    headers: HeaderMap,
) -> Response {
    let ask = match Ask::new(&path, &headers).await {
        Ok(ask) => ask,
        Err(answer) => return answer,
    };
    if !cookie_takes(&ask, &headers) {
        return to_sign_in(&ask, "cookie");
    }
    sites.download(&ask, path.get("id").map_or("", String::as_str), None)
}
