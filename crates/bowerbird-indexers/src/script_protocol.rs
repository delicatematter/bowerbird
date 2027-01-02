//! The Adapter protocol: Bowerbird owns the loop, the network, the Secrets and the Rate
//! limit; the Adapter only describes a request and reads a response.

use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

use crate::script::{Script, ScriptError, ScriptHost};
use bowerbird_core::id::IndexerId;
use bowerbird_core::plugin::{
    Dropped, FailingCause, FeedPage, FetchedLink, IndexerProtocol, PageToken, SearchQuery,
};
use bowerbird_core::want::SearchWait;
use bowerbird_core::words::UNAUTHORIZED;
use bowerbird_core::{
    Access, ErrorKind, Kind, OperationError, Release, SecretMarker, Title, percent_encode_marked,
};
use bowerbird_http::{
    CHALLENGE_HINT, CallPurpose, HttpClient, HttpError, MITIGATED, RateLimitKey, is_challenge,
    read_body, refused_for_good, refuses_the_key,
};
use bowerbird_secrets::Plaintext;
use futures::FutureExt as _;
use futures::future::BoxFuture;
use reqwest::header::{CONTENT_TYPE, COOKIE, HeaderMap, HeaderName, HeaderValue, SET_COOKIE};
use reqwest::{Method, StatusCode};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use url::Url;

use crate::adapter_config::Adapter;
use crate::host_functions;
use crate::listing::{Checked, Contract, Hosts, Listing, ListingIds, ListingPage};
use crate::protocol_input::{FeedInput, LoginInput, ParseInput, SearchInput};
use crate::recent_responses::{BLANKED_COOKIE, RecentResponses};
use crate::sign_in::{Jar, KeyAnswer, SIGN_IN_STEPS, SIGN_INS_PER_DAY, SiteSessions, Unanswered};
use crate::sign_in_hold::{Hold, HoldWhy};
use crate::site_request::{SiteMethod, SiteRequest, SiteResponse};
use crate::tracker_config::Tracker;
use crate::variable::{self, Variables};

/// The longest message or hint of a failed call: it is stored and logged at each poll, and a
/// site's own words can be as long as its page.
const MAX_ERROR_CHARS: usize = 300;

/// Headers the connection sets: another `Host` would ask another site at the same address, and
/// the rest say where the body ends.
const OWN_HEADERS: [&str; 4] = ["host", "content-length", "transfer-encoding", "connection"];

const REPAIR: &str = "the adapter is out of step with its site: read the site's answer with \
     indexer_response, and try a fix with adapter_check";

/// What an Adapter call is for: a search leaves the Feed its share of the daily quota,
/// sign-in included.
#[derive(Clone, Copy, PartialEq, Eq)]
enum For {
    Search,
    Feed,
    Link,
}

impl For {
    fn call(self) -> CallPurpose {
        match self {
            Self::Search => CallPurpose::Search,
            Self::Feed => CallPurpose::Feed,
            Self::Link => CallPurpose::TorrentFile,
        }
    }
}

/// One configured Indexer, built with its Adapter.
pub struct AdapterIndexer {
    indexer_id: IndexerId,
    indexer: Tracker,
    adapter: Adapter,
    compiled: Arc<Script>,
    host: Arc<ScriptHost>,
    http: HttpClient,
    rate_limit_key: RateLimitKey,
    access: Access,
    variables: Variables,
    hosts: Hosts,
    responses: RecentResponses,
    sessions: SiteSessions,
    /// It signs in with the site's form.
    signs_in: bool,
}

/// An Indexer with the values of the Secrets its `access` names.
pub struct WithAccess {
    pub id: IndexerId,
    pub indexer: Tracker,
    /// By Access name.
    pub values: BTreeMap<String, Plaintext>,
}

/// The Access an Indexer's Secrets give its Adapter: what a Site session is made with.
pub(crate) fn config_access(values: &BTreeMap<String, Plaintext>) -> Access {
    (values.iter()).fold(Access::default(), |access, (name, value)| {
        access.with(name, value.expose())
    })
}

impl AdapterIndexer {
    pub fn new(
        WithAccess {
            id: indexer_id,
            indexer,
            values,
        }: WithAccess,
        adapter: Adapter,
        host: Arc<ScriptHost>,
        http: HttpClient,
        responses: RecentResponses,
        sessions: SiteSessions,
    ) -> Result<Self, OperationError> {
        let compiled = host.compile(&adapter.source).map_err(|error| {
            OperationError::new(ErrorKind::InvalidInput, format!("its adapter: {error}"))
        })?;
        let url = Url::parse(&indexer.url)
            .map_err(|error| OperationError::new(ErrorKind::InvalidInput, error.to_string()))?;
        let hosts = Hosts::new(adapter.hosts.iter().cloned())
            .with_own(url)
            .keeping_links(indexer.proxy.is_some());
        let access = config_access(&values);
        Ok(Self {
            signs_in: adapter.signs_in(),
            variables: variable::of_tracker(&adapter.variables, &indexer),
            rate_limit_key: RateLimitKey::Indexer(indexer_id.clone()),
            indexer_id,
            indexer,
            adapter,
            compiled: Arc::new(compiled),
            host,
            http,
            access,
            hosts,
            responses,
            sessions,
        })
    }

    /// Pages until the Adapter gives no `next` or the Tracker's `pages_per_search` is reached. A
    /// Kind the header does not list is not searched. With `every_category` the Adapter is
    /// handed no categories in `query.categories`.
    pub async fn search_releases(
        &self,
        query: &SearchQuery,
        every_category: bool,
    ) -> Result<Checked, OperationError> {
        self.search_pages(query, every_category)
            .await
            .map_err(|e| self.redacted(e))
    }

    /// A page not newest first fails the poll: the Cursor stops at the first older
    /// Release, so sorting quietly would hide a broken Adapter. Each page is checked
    /// alone: a site paged by number repeats the last Listings of one page at the top of
    /// the next when Releases arrive in between. One dated ahead of now says nothing of the
    /// order.
    pub(crate) async fn feed_checked(
        &self,
        next: Option<&PageToken>,
    ) -> Result<(Checked, Option<PageToken>), OperationError> {
        let (checked, next) = self
            .page("feed_request", self.feed_input(next)?, For::Feed)
            .await
            .map_err(|e| self.redacted(e))?;
        let mut newer: Option<String> = None;
        let dated = (checked.releases.iter()).filter(|one| !checked.ahead.contains(&one.id));
        for release in dated {
            let at = release.published_at.as_deref().and_then(timestamp);
            if let (Some(at), Some(before)) = (at, newer.as_deref().and_then(timestamp))
                && at > before
            {
                return Err(self.redacted(
                    OperationError::new(
                        ErrorKind::Unavailable,
                        format!(
                            "Feed not newest first: {} is newer than the listing above it",
                            release.name
                        ),
                    )
                    .with_hint(REPAIR)
                    .indexer_failing(FailingCause::Changed),
                ));
            }
            newer.clone_from(&release.published_at);
        }
        Ok((checked, next.map(PageToken)))
    }

    fn feed_input(&self, next: Option<&PageToken>) -> Result<Value, OperationError> {
        to_input(&FeedInput {
            url: self.indexer.url.clone(),
            next: next.map(|token| token.0.clone()),
            categories: self.adapter.site_categories(),
            variables: self.variables.clone(),
        })
    }

    async fn search_pages(
        &self,
        query: &SearchQuery,
        every_category: bool,
    ) -> Result<Checked, OperationError> {
        let mut searched = Checked::default();
        if !self.adapter.search.contains(&query.kind) {
            return Ok(searched);
        }
        let mut input = self.search_input(query, every_category);
        input.variables = self.variables_found().await?;
        let mut seen = HashSet::new();
        for _ in 0..self.indexer.pages_per_search {
            let (checked, page_next) = self
                .page("search_request", to_input(&input)?, For::Search)
                .await?;
            add(&mut searched.dropped, checked.dropped);
            searched.listings.extend(checked.listings);
            for release in checked.releases {
                if seen.insert(release.id.clone()) {
                    searched.releases.push(release);
                }
            }
            match page_next {
                Some(token) => input.next = Some(token),
                None => break,
            }
        }
        Ok(searched)
    }

    /// Its variables with what the site tells of the `found` ones, asked before the first search of
    /// a day. A refused key, a busy site or a site error is no answer: the search says it better,
    /// and the next one asks again.
    async fn variables_found(&self) -> Result<Variables, OperationError> {
        let own = self.variables.clone();
        if !self.adapter.finds_variables() {
            return Ok(own);
        }
        let with = |found| variable::with_found(&self.adapter.variables, own.clone(), found);
        let sites = self.sessions.capabilities();
        if let Some(found) = sites.of(&self.indexer_id, &self.indexer.url, &own, &self.adapter) {
            return Ok(with(&found));
        }
        const FUNCTION: &str = "capabilities_request";
        let request: SiteRequest = self.call(FUNCTION, self.feed_input(None)?).await?;
        let (response, _) = self.ask(FUNCTION, &request, For::Search).await?;
        let status = response.status;
        let challenge = challenged_page(&response);
        let input = ParseInput {
            response,
            variables: own.clone(),
        };
        let parsed = self.call_raw::<Value>("parse", to_input(&input)?).await?;
        if status == 429
            || status >= 500
            || challenge
            || signed_out(status, challenge, &parsed)
            || over_the_limit(&parsed)
        {
            return Ok(own);
        }
        let found = match parsed {
            Ok(page) => self.listing_page(page)?.found,
            Err(error) => {
                tracing::info!(indexer_id = %self.indexer_id, %error,
                    "the site does not say what it can be searched by");
                BTreeMap::new()
            }
        };
        let values = with(&found);
        sites.keep(
            &self.indexer_id,
            &self.indexer.url,
            own,
            &self.adapter,
            found,
        );
        Ok(values)
    }

    fn search_input(&self, query: &SearchQuery, every_category: bool) -> SearchInput {
        SearchInput {
            query: query.clone(),
            url: self.indexer.url.clone(),
            categories: if every_category {
                Vec::new()
            } else {
                self.adapter.kind_categories(query.kind)
            },
            site_categories: self.adapter.site_categories(),
            next: None,
            variables: self.variables.clone(),
        }
    }

    /// One GET of `path` below the Tracker's `url`, sent as an Adapter's request is and kept as
    /// a Feed page: an Adapter's `parse` can then be checked on it. Nothing reads it here.
    pub(crate) async fn look(&self, path: &str) -> Result<(), OperationError> {
        let request = SiteRequest {
            url: host_functions::url(&self.indexer.url, path, &rhai::Map::new()),
            ..SiteRequest::default()
        };
        (self.ask("feed_request", &request, For::Feed).await)
            .map(|_| ())
            .map_err(|e| self.redacted(e))
    }

    /// Sends `request` with the Site session, and keeps the answer. The session is as it was
    /// before.
    async fn ask(
        &self,
        function: &'static str,
        request: &SiteRequest,
        purpose: For,
    ) -> Result<(SiteResponse, Option<Jar>), OperationError> {
        let used = self.cookies(purpose).await?;
        let mut jar = used.clone();
        let whose = (purpose, purpose.call());
        let response = self.send(request, jar.as_mut(), whose).await?;
        self.renew(used.as_ref(), jar.as_ref()).await;
        (self.responses).keep(&self.indexer_id, function, request, &response, &self.access);
        Ok((response, used))
    }

    /// One request and its page: asked of `function`, sent, parsed and checked. A page
    /// that fails the check fails whole, so nothing from it is judged.
    async fn page(
        &self,
        function: &'static str,
        input: Value,
        purpose: For,
    ) -> Result<(Checked, Option<Value>), OperationError> {
        let started = std::time::Instant::now();
        let request: SiteRequest = self.call(function, input).await?;
        // A form session the site ended is signed in again once, here, so the call that
        // found it ended still gets its page.
        let mut sign_in_again = true;
        let (status, parsed, signed_in, challenge) = loop {
            let (response, used) = self.ask(function, &request, purpose).await?;
            let challenge = challenged_page(&response);
            let status = response.status;
            let input = ParseInput {
                response,
                variables: self.variables.clone(),
            };
            let parsed = self.call_raw::<Value>("parse", to_input(&input)?).await?;
            if let (true, Some(used)) = (sign_in_again, &used)
                && signed_out(status, challenge, &parsed)
            {
                tracing::debug!(indexer_id = %self.indexer_id, function,
                    "the site ended the session; signing in again");
                sign_in_again = false;
                self.session_ended(used).await;
                continue;
            }
            break (status, parsed, used.is_some(), challenge);
        };
        if over_the_limit(&parsed) {
            let paused = self.http.pause(&self.rate_limit_key, None).await;
            return Err(HttpError::RateLimited(paused).into());
        }
        let ok = (200..300).contains(&status);
        let refused = signed_out(status, challenge, &parsed);
        if !self.signs_in {
            // Anything else (a 503, an Adapter fault) says nothing of the key.
            let answer = match &parsed {
                _ if refused => Some(KeyAnswer::SignedOut),
                Ok(_) if ok => Some(KeyAnswer::Page),
                _ => None,
            };
            if let Some(answer) = answer {
                (self.sessions).key_answered(&self.indexer_id, &self.access, answer);
            }
        }
        // Never the request: its URL, query and headers may hold the Access.
        tracing::debug!(
            indexer_id = %self.indexer_id,
            function,
            status,
            signed_in,
            parsed = parsed.is_ok(),
            took_ms = started.elapsed().as_millis(),
            "called a tracker"
        );
        // `site_said` is how Adapters pass on any non-200, so on an error page it defers to
        // the status, as an untyped host function's error (`json` on a 503's page) does.
        let page = match parsed {
            _ if refused => {
                let message = parsed.as_ref().err().and_then(thrown_message);
                return Err(self.unauthorized(&said(status, message), signed_in));
            }
            Ok(page) if ok => self.listing_page(page)?,
            Err(error) if ok || !matches!(thrown(&error), None | Some("site_said")) => {
                return Err(self.script_failure("parse", error, signed_in));
            }
            _ if challenge => return Err(browser_checked()),
            Err(error) => return Err(error_page(status, thrown_message(&error))),
            Ok(_) => return Err(error_page(status, None)),
        };
        let (indexer_id, access) = (self.indexer_id.clone(), self.access_now());
        let (hosts, plain_params) = (self.hosts.clone(), self.adapter.plain_params.clone());
        let added_dub = self.adapter.added_dub;
        // CPU work: a page can hold thousands.
        let checked = bowerbird_core::blocking(move || {
            let contract = Contract {
                indexer_id: &indexer_id,
                access: &access,
                hosts: &hosts,
                plain_params: &plain_params,
                added_dub,
                feed: purpose == For::Feed,
                counted: true,
            };
            contract.check(page.listings)
        })
        .await?;
        if checked.mostly_dropped() {
            let reasons: Vec<String> = checked
                .dropped
                .iter()
                .map(|(reason, count)| format!("{count} {reason}"))
                .collect();
            let first = checked
                .first_drop()
                .map(|drop| format!("; first: {drop}"))
                .unwrap_or_default();
            return Err(OperationError::new(
                ErrorKind::Unavailable,
                format!(
                    "{}: parse: more than half its listings dropped ({}){first}",
                    self.adapter_name(),
                    reasons.join(", ")
                ),
            )
            .with_hint(REPAIR)
            .indexer_failing(FailingCause::MostlyDropped));
        }
        Ok((checked, page.next))
    }

    /// `function(input)` under the Adapter limits, off the async threads.
    async fn call<O: DeserializeOwned + Send + 'static>(
        &self,
        function: &'static str,
        input: Value,
    ) -> Result<O, OperationError> {
        self.call_raw(function, input)
            .await?
            .map_err(|error| self.script_failure(function, error, false))
    }

    /// `Adapter <id>`, as error messages name it.
    fn adapter_name(&self) -> String {
        format!("Adapter {}", self.indexer.adapter)
    }

    /// A misspelled or mistyped field fails the page, named with its value.
    fn listing_page(&self, page: Value) -> Result<ListingPage, OperationError> {
        serde_json::from_value::<ListingPage>(page.clone()).map_err(|error| {
            let why = wrong_field(&page).unwrap_or_else(|| error.to_string());
            OperationError::new(
                ErrorKind::Unavailable,
                format!(
                    "{}: parse: {}",
                    self.adapter_name(),
                    self.access_now().mark(&why)
                ),
            )
            .with_hint(REPAIR)
            .indexer_failing(FailingCause::Changed)
        })
    }

    /// A typed failure the Adapter threw, or any other Adapter error; `signed_in` when the
    /// failed request went with a Site session.
    fn script_failure(
        &self,
        function: &str,
        error: ScriptError,
        signed_in: bool,
    ) -> OperationError {
        let typed = error.thrown.as_ref().and_then(|thrown| {
            let failure = thrown.get("failure")?.as_str()?;
            let message = thrown.get("message").and_then(Value::as_str).unwrap_or("");
            Some((failure, message))
        });
        match typed {
            Some(("signed_out", message)) => self.unauthorized(message, signed_in),
            Some(("challenge", message)) => challenged(message),
            Some(("site_said" | "call_limit", message)) => {
                OperationError::new(ErrorKind::Unavailable, format!("the site said: {message}"))
            }
            Some(("changed", message)) => OperationError::new(
                ErrorKind::Unavailable,
                format!("the site changed: {message}"),
            )
            .with_hint(REPAIR)
            .indexer_failing(FailingCause::Changed),
            // The Adapter's own error.
            _ => {
                let hint = error.hint.clone().unwrap_or_else(|| REPAIR.to_owned());
                OperationError::new(
                    ErrorKind::Unavailable,
                    format!("{}: {function}: {error}", self.adapter_name()),
                )
                .with_hint(hint)
                .indexer_failing(FailingCause::Changed)
            }
        }
    }

    async fn call_raw<O: DeserializeOwned + Send + 'static>(
        &self,
        function: &'static str,
        input: Value,
    ) -> Result<Result<O, ScriptError>, OperationError> {
        let host = Arc::clone(&self.host);
        let compiled = Arc::clone(&self.compiled);
        bowerbird_core::blocking(move || host.call::<Value, O>(&compiled, function, &input)).await
    }

    /// Sends one Site request: only to the hosts, under the Rate limit, following no
    /// redirect, with markers filled on the wire alone. The answer comes back with every
    /// value but the user name swapped back to its marker, the URL as the Adapter wrote it:
    /// sent, a value may be spelled another way. A marker the site wrote is no marker, and what a cookie holds is
    /// left out.
    ///
    /// `jar`, the Site session, goes as the Cookie header and takes what the site sets;
    /// its values are marked like the Access, as are those the site just replaced. `purpose`
    /// is whose turn it takes and what the request itself is for.
    async fn send(
        &self,
        request: &SiteRequest,
        jar: Option<&mut Jar>,
        purpose: (For, CallPurpose),
    ) -> Result<SiteResponse, SendFailed> {
        let response = self.send_raw(request, jar.as_deref(), purpose).await?;
        let received_at = bowerbird_core::date::timestamp(bowerbird_core::date::now_seconds());
        let status = response.status().as_u16();
        let url = response.url().to_string();
        let headers: Vec<(String, String)> = (response.headers().iter())
            .filter_map(|(name, value)| {
                Some((name.as_str().to_owned(), value.to_str().ok()?.to_owned()))
            })
            .collect();
        // Both the jar as it was and as it is: a value the site just replaced is marked too.
        let mut jars = Vec::new();
        if let Some(jar) = jar {
            jars.push(jar.clone());
            jar.take(response.headers(), self.adapter.session_cookie.as_deref());
            jars.push(jar.clone());
        }
        // A redirect's status and headers decide; its body is often close-delimited, and a
        // peer that closes it without TLS close_notify fails the read.
        let body = if (300..400).contains(&status) {
            Vec::new()
        } else {
            read_body(response, self.host.limits().string_bytes())
                .await
                .map_err(|error| SendFailed {
                    left: true,
                    unanswered: unanswered(&error),
                    error: error.into(),
                })?
        };
        let (links, access) = (self.sessions.links().clone(), self.access.clone());
        let (indexer_id, adapter) = (self.indexer_id.clone(), self.indexer.adapter.clone());
        let names = self.adapter.link_access.clone();
        let (asked, state) = (asked_url(request), request.state.clone());
        // CPU work: a page can be many MB.
        let marked = bowerbird_core::blocking(move || {
            let body = String::from_utf8_lossy(&body);
            let texts = [url.as_str(), &body]
                .into_iter()
                .chain(headers.iter().map(|(_, value)| value.as_str()));
            let learned = links.learn(&indexer_id, &adapter, &access, &names, texts);
            let marking = (jars.iter())
                .fold(learned.without(variable::USERNAME), |marking, jar| {
                    jar.access(marking)
                });
            SiteResponse {
                status,
                url: marking.mark(&asked),
                headers: headers
                    .into_iter()
                    .map(|(name, value)| {
                        let value = if name == SET_COOKIE.as_str() {
                            BLANKED_COOKIE.to_owned()
                        } else {
                            marking.mark(&value)
                        };
                        (name, value)
                    })
                    .collect(),
                body: marking.mark(&no_markers(&body)),
                state,
                received_at: Some(received_at),
            }
        });
        marked.await.map_err(|error| SendFailed {
            left: true,
            unanswered: false,
            error,
        })
    }

    async fn send_raw(
        &self,
        request: &SiteRequest,
        jar: Option<&Jar>,
        (purpose, call): (For, CallPurpose),
    ) -> Result<reqwest::Response, SendFailed> {
        let builder = self
            .site_request(request, jar)
            .map_err(SendFailed::unsent)?;
        let turn = if purpose == For::Search && self.has_feed() {
            self.http.search_turn(&self.rate_limit_key).await
        } else {
            self.http.turn(&self.rate_limit_key).await
        };
        let turn = turn
            .map_err(|error| SendFailed::unsent(error.into()))?
            .used_for(call);
        (self
            .http
            .send_in_turn(turn, &self.rate_limit_key, builder)
            .await)
            .map_err(|error| {
                let left = match &error {
                    HttpError::Build(_) => false,
                    HttpError::Request { error, .. } => !error.is_connect() && !error.is_builder(),
                    _ => true,
                };
                SendFailed {
                    unanswered: unanswered(&error),
                    error: error.into(),
                    left,
                }
            })
    }

    fn site_request(
        &self,
        request: &SiteRequest,
        jar: Option<&Jar>,
    ) -> Result<reqwest::RequestBuilder, OperationError> {
        // A request takes its session's values back only to the Hosts, checked below
        // before anything but the URL is filled.
        let access = match jar {
            Some(jar) => jar.access(self.access_now()),
            None => self.access_now(),
        };
        let fill = |text: &str| access.fill_text(text);
        let mut url = request_url(&request.url, &access, &self.hosts)
            .map_err(|error| error.indexer_failing(FailingCause::Changed))?;
        if !request.query.is_empty() {
            let mut pairs = url.query_pairs_mut();
            for (key, value) in &request.query {
                pairs.append_pair(key, &fill(value)?);
            }
        }
        let method = match request.method {
            SiteMethod::Get => Method::GET,
            SiteMethod::Post => Method::POST,
        };
        well_formed(request).map_err(|error| error.indexer_failing(FailingCause::Changed))?;
        let session = jar.and_then(Jar::header);
        keys_at_own_address(request, session.is_some(), &url, &self.hosts)
            .map_err(|error| error.indexer_failing(FailingCause::Changed))?;
        let mut builder = self.http.request_unfollowed(method, url.as_str());
        for (name, value) in &request.headers {
            builder = builder.header(name.as_str(), fill(value)?);
        }
        if let Some(cookie) = session {
            builder = builder.header(COOKIE, cookie);
        }
        if let Some(body) = &request.body {
            builder = builder.body(fill(body)?);
        }
        if let Some(value) = &request.json {
            builder = builder.json(&fill_json(value, &access)?);
        }
        if let Some(form) = &request.form {
            let mut encoded = url::form_urlencoded::Serializer::new(String::new());
            for (key, value) in form {
                encoded.append_pair(key, &fill(value)?);
            }
            builder = builder
                .header(CONTENT_TYPE, "application/x-www-form-urlencoded")
                .body(encoded.finish());
        }
        Ok(builder)
    }

    /// The Site session a Site request carries, signed in first when there is none.
    async fn cookies(&self, purpose: For) -> Result<Option<Jar>, OperationError> {
        if !self.signs_in {
            return Ok(None);
        }
        self.session(purpose).await.map(Some)
    }

    /// The headers a link fetch carries: the Site session's Cookie, or, without a form, the
    /// one the Adapter gives its Feed request, such as a cookie a person pasted. A link with
    /// no marker also gets that request's headers that hold one: its key travels there.
    async fn link_headers(&self, link: &str, access: &Access) -> Result<HeaderMap, OperationError> {
        let mut headers = HeaderMap::new();
        if self.signs_in
            && let Some(cookie) = self.session(For::Link).await?.header()
        {
            insert_secret(&mut headers, COOKIE, &cookie);
        }
        let keyless = SecretMarker::names_in(link).next().is_none();
        if self.signs_in && !keyless {
            return Ok(headers);
        }
        let request: SiteRequest = self.call("feed_request", self.feed_input(None)?).await?;
        well_formed(&request)?;
        for (name, value) in &request.headers {
            let sent = if name.eq_ignore_ascii_case(COOKIE.as_str()) {
                !self.signs_in
            } else {
                keyless && SecretMarker::names_in(value).next().is_some()
            };
            if sent && let Ok(name) = HeaderName::from_bytes(name.as_bytes()) {
                insert_secret(&mut headers, name, &access.fill_text(value)?);
            }
        }
        Ok(headers)
    }

    async fn session(&self, purpose: For) -> Result<Jar, OperationError> {
        let session = self.sessions.of(&self.indexer_id);
        let mut session = session.lock().await;
        (self.sessions)
            .settle(
                &self.indexer_id,
                &mut session,
                &self.access,
                &self.indexer.adapter,
            )
            .await?;
        if !session.cookies.is_empty() {
            return Ok(session.cookies.clone());
        }
        if let Some(hold) = &session.held {
            return Err(hold.error.clone());
        }
        let now = bowerbird_core::date::now_seconds();
        if let Some(spent) = session.unanswered.spent(now) {
            return Err(spent);
        }
        let day = now.div_euclid(86_400);
        let counted = (self.sessions)
            .count_sign_in(&self.indexer_id, &mut session, day)
            .await?;
        let Some(kind) = counted else {
            return Err(OperationError::new(
                ErrorKind::Forbidden,
                format!("signed out: today's {SIGN_INS_PER_DAY} sign-ins are spent"),
            )
            .with_hint(
                "sign in to the site in a browser to check the account; Bowerbird signs in again at 00:00 UTC, or once the tracker's access changes",
            ));
        };
        // Cut and redacted here, as a hold stores it.
        let signed_in = (self.sign_in(purpose).await).map_err(|failed| SignInFailed {
            error: self.redacted(failed.error),
            ..failed
        });
        tracing::debug!(
            indexer_id = %self.indexer_id,
            signed_in = signed_in.is_ok(),
            access_sent = signed_in.as_ref().err().map(|failed| failed.access_sent),
            refused = signed_in.as_ref().err().map(|failed| failed.refused),
            "signed in to a tracker"
        );
        match signed_in {
            Ok(jar) => {
                session.cookies = jar.clone();
                session.unanswered = Unanswered::default();
                Ok(jar)
            }
            // No answer is no refusal: given back and held by nothing but the hour's cap,
            // so the Tracker reads Not answering and the next poll signs in.
            Err(SignInFailed {
                error,
                unanswered: true,
                ..
            }) => {
                (self.sessions)
                    .uncount_sign_in(&self.indexer_id, &mut session, kind)
                    .await;
                if self.sessions.stopping() {
                    return Err(stopped(error));
                }
                session.unanswered.note(now, &error);
                Err(error)
            }
            Err(SignInFailed {
                error,
                access_sent,
                refused,
                unanswered: false,
            }) => {
                let error = if access_sent && !refused && error.indexer_failing.is_none() {
                    error.indexer_failing(FailingCause::Refused).with_hint(
                        "sign in to the site in a browser to check the account, then sign_in_hold_clear",
                    )
                } else {
                    error
                };
                if !access_sent {
                    (self.sessions)
                        .uncount_sign_in(&self.indexer_id, &mut session, kind)
                        .await;
                }
                if refused || access_sent {
                    let hold = Hold {
                        error: error.clone(),
                        since: now,
                        why: if refused {
                            HoldWhy::Refused
                        } else {
                            HoldWhy::Unexpected
                        },
                    };
                    (self.sessions)
                        .hold(&self.indexer_id, &mut session, hold, &self.access)
                        .await;
                }
                Err(error)
            }
        }
    }

    /// The Adapter's `login` run to its end: each request it returns is sent, under the
    /// Rate limit and to the Hosts alone, and the cookies set are kept.
    async fn sign_in(&self, purpose: For) -> Result<Jar, SignInFailed> {
        let mut jar = Jar::default();
        let mut response = None;
        let mut status = None;
        let mut access_sent = false;
        // One more `login` than requests: it reads the last request's answer.
        for step in 0..=SIGN_IN_STEPS {
            let input = LoginInput {
                url: self.indexer.url.clone(),
                response: response.take(),
                variables: self.variables.clone(),
            };
            let input = to_input(&input).map_err(|error| SignInFailed::new(error, access_sent))?;
            let called = self.call_raw::<Option<SiteRequest>>("login", input).await;
            let next = match called.map_err(|error| SignInFailed::new(error, access_sent))? {
                Ok(next) => next,
                Err(error) => return Err(self.sign_in_failure(error, access_sent, status)),
            };
            if step == SIGN_IN_STEPS && next.is_some() {
                break;
            }
            let Some(request) = next else {
                if jar.is_empty() {
                    return Err(SignInFailed::new(
                        OperationError::new(
                            ErrorKind::Unavailable,
                            "the site changed: the sign-in set no cookie",
                        )
                        .with_hint(REPAIR)
                        .indexer_failing(FailingCause::Changed),
                        access_sent,
                    ));
                }
                if let Some(name) = &self.adapter.session_cookie
                    && !jar.has(name)
                {
                    return Err(SignInFailed {
                        error: OperationError::new(
                            ErrorKind::Forbidden,
                            format!("signed out: the site set no {name} cookie"),
                        )
                        .with_hint(
                            "sign in to the site in a browser to see why, then sign_in_hold_clear",
                        ),
                        access_sent,
                        refused: true,
                        unanswered: false,
                    });
                }
                return Ok(jar);
            };
            let sent = (self.send(&request, Some(&mut jar), (purpose, CallPurpose::SignIn))).await;
            let left = !matches!(sent, Err(SendFailed { left: false, .. }));
            access_sent |= left && self.carries_access(&request);
            let sent = sent.map_err(|failed| SignInFailed {
                unanswered: failed.unanswered,
                ..SignInFailed::new(failed.error, access_sent)
            })?;
            self.responses
                .keep(&self.indexer_id, "login", &request, &sent, &self.access);
            // No `login` gets past a browser check, so the sign-in stops here. It is held
            // only once the Access went out, as for a site down.
            if challenged_page(&sent) {
                return Err(SignInFailed::new(browser_checked(), access_sent));
            }
            status = Some(sent.status);
            response = Some(sent);
        }
        Err(SignInFailed::new(
            OperationError::new(
                ErrorKind::Unavailable,
                format!("the site changed: the sign-in took more than {SIGN_IN_STEPS} requests"),
            )
            .with_hint(REPAIR)
            .indexer_failing(FailingCause::Changed),
            access_sent,
        ))
    }

    /// Whether `request` holds a value of the Indexer's Access.
    fn carries_access(&self, request: &SiteRequest) -> bool {
        serde_json::to_string(request).map_or(true, |text| {
            SecretMarker::names_in(&text).any(|name| self.indexer.access.contains_key(&name))
        })
    }

    /// A refused sign-in or a challenge is held: trying again would only count against
    /// the account. `status` is that of the page `login` threw on, read as a Feed page's
    /// is.
    fn sign_in_failure(
        &self,
        error: ScriptError,
        access_sent: bool,
        status: Option<u16>,
    ) -> SignInFailed {
        let refused = |message: &str| SignInFailed {
            error: self
                .unauthorized(message, false)
                .with_hint("check the user name and password in the tracker's access"),
            access_sent,
            refused: true,
            unanswered: false,
        };
        let message = thrown_message(&error);
        let page = status.filter(|status| !(200..300).contains(status));
        match (thrown(&error), page) {
            (None | Some("site_said"), Some(status))
                if StatusCode::from_u16(status).is_ok_and(refuses_the_key) =>
            {
                refused(&said(status, message))
            }
            // A 404 is `changed`; a 503 is no answer, which `session` holds once the
            // password was sent.
            (None | Some("site_said"), Some(status)) => {
                SignInFailed::new(error_page(status, message), access_sent)
            }
            (Some("signed_out"), _) => refused(message.unwrap_or("")),
            (Some("challenge"), _) => SignInFailed {
                error: challenged(message.unwrap_or("")),
                access_sent,
                refused: true,
                unanswered: false,
            },
            _ => SignInFailed::new(self.script_failure("login", error, true), access_sent),
        }
    }

    /// Keeps what a site set on a Site request in the session, unless another call
    /// replaced the session meanwhile.
    async fn renew(&self, used: Option<&Jar>, now: Option<&Jar>) {
        let (Some(used), Some(now)) = (used, now) else {
            return;
        };
        if used == now {
            return;
        }
        let session = self.sessions.of(&self.indexer_id);
        let mut session = session.lock().await;
        if session.cookies == *used {
            session.cookies = now.clone();
        } else {
            tracing::debug!(indexer_id = %self.indexer_id,
                "another call replaced the session meanwhile; its cookies stay");
        }
    }

    async fn session_ended(&self, used: &Jar) {
        let session = self.sessions.of(&self.indexer_id);
        let mut session = session.lock().await;
        if session.cookies == *used {
            session.cookies = Jar::default();
        }
    }

    /// The site refused who is asking; what it `said` goes to the log alone. `signed_in` when the
    /// refused request went with a Site session.
    fn unauthorized(&self, said: &str, signed_in: bool) -> OperationError {
        let logged = self.redacted(OperationError::new(ErrorKind::Forbidden, said));
        tracing::info!(indexer_id = %self.indexer_id, signed_in, said = logged.message,
            "a tracker refused who is asking");
        OperationError::new(ErrorKind::Forbidden, UNAUTHORIZED).with_hint(if signed_in {
            "sign in to the site in a browser to see why"
        } else {
            "check the tracker's access"
        })
    }

    /// `error` with no value in it, cut to [`MAX_ERROR_CHARS`].
    fn redacted(&self, error: OperationError) -> OperationError {
        let error = bowerbird_http::redact_error(error, &self.access_now());
        OperationError {
            message: cut(error.message),
            hint: error.hint.map(cut),
            ..error
        }
    }

    /// Refuses a search that would send nothing.
    pub(crate) fn searches(&self, kind: Kind) -> Result<(), OperationError> {
        self.adapter.searches(kind)
    }

    /// Marks its Recent Site responses against every value it has now.
    pub(crate) fn mark_recent(&self) {
        (self.responses).mark(
            &self.indexer_id,
            &self.access_now(),
            &self.adapter.link_access,
        );
    }

    /// The Config's Access and the Link Access learned so far.
    fn access_now(&self) -> Access {
        (self.sessions.links()).access(&self.indexer_id, &self.indexer.adapter, &self.access)
    }

    /// A link needing Link Access no Site response has given since start waits for the
    /// next one, as a site down does: the next Feed poll or search brings it.
    fn link_access_known(&self, link: &str, access: &Access) -> Result<(), OperationError> {
        let missing = SecretMarker::names_in(link)
            .find(|name| self.adapter.link_access.contains(name) && !access.gives(name));
        match missing {
            Some(name) => Err(OperationError::new(
                ErrorKind::Unavailable,
                format!("link access {name}: none since start"),
            )),
            None => Ok(()),
        }
    }
}

/// A sign-in our own stop cut off. Its `retry_after` keeps it from reading as the site not
/// answering, so nothing records it.
fn stopped(error: OperationError) -> OperationError {
    let mut error = OperationError::new(
        ErrorKind::Unavailable,
        format!("stopping: the sign-in was cut off: {}", error.message),
    );
    error.retry_after = Some(std::time::Duration::ZERO);
    error
}

struct SignInFailed {
    error: OperationError,
    /// A request carrying the Indexer's Access left: the site may have counted the
    /// attempt whatever came back, so it is spent and held.
    access_sent: bool,
    /// The site turned it down (`signed_out`, a challenge): held even with the Access
    /// unsent.
    refused: bool,
    /// It stopped on a request the site gave no answer to: never held, even with the
    /// Access sent.
    unanswered: bool,
}

impl SignInFailed {
    fn new(error: OperationError, access_sent: bool) -> Self {
        Self {
            error,
            access_sent,
            refused: false,
            unanswered: false,
        }
    }
}

/// A Site request that failed, whether it left Bowerbird first, and whether the site gave
/// no answer at all.
struct SendFailed {
    error: OperationError,
    left: bool,
    unanswered: bool,
}

impl SendFailed {
    fn unsent(error: OperationError) -> Self {
        Self {
            error,
            left: false,
            unanswered: false,
        }
    }
}

/// No whole HTTP answer came back: a connection, TLS, proxy or timeout failure, before the
/// answer or in its body.
fn unanswered(error: &HttpError) -> bool {
    matches!(error, HttpError::Request { .. })
}

impl From<SendFailed> for OperationError {
    fn from(failed: SendFailed) -> Self {
        failed.error
    }
}

/// An Adapter's request URL with its markers filled, refused unless it is on the Hosts. A
/// Secret may not be part of the host: a host is looked up by name, and named in errors.
pub(crate) fn request_url(
    url: &str,
    access: &Access,
    hosts: &Hosts,
) -> Result<Url, OperationError> {
    let marked = url;
    let url = Url::parse(&access.fill_text(marked)?).map_err(|_| {
        OperationError::new(
            ErrorKind::InvalidInput,
            "the adapter's request URL is not a URL",
        )
        .with_hint(REPAIR)
    })?;
    // An unfilled marker is no part of a host or port, so such a URL does not parse.
    let place = |url: &Url| {
        let host = url.host_str().map(str::to_owned);
        (url.scheme().to_owned(), host, url.port())
    };
    if !Url::parse(marked).is_ok_and(|marked| place(&marked) == place(&url)) {
        return Err(OperationError::new(
            ErrorKind::InvalidInput,
            "the adapter put a secret in its request's host",
        )
        .with_hint("send it in the path, the query, a header or the body"));
    }
    if !hosts.allow(&url) {
        return Err(OperationError::new(
            ErrorKind::InvalidInput,
            format!(
                "the adapter asked for {}, which is not one of its hosts",
                access.mark(&url.origin().ascii_serialization())
            ),
        )
        .with_hint(
            "add the host to the adapter's hosts, if it belongs to the site; plain http or \
             another port needs the tracker's url to have it",
        ));
    }
    Ok(url)
}

fn cut(mut text: String) -> String {
    if let Some((end, _)) = text.char_indices().nth(MAX_ERROR_CHARS) {
        text.truncate(end);
    }
    text
}

/// `text` from a site with no marker in it: one would be filled in a link or a next request.
fn no_markers(text: &str) -> String {
    text.replace(SecretMarker::PREFIX, "⟦ access:")
}

/// The URL `request` asks, its `query` included, as the Adapter wrote it.
fn asked_url(request: &SiteRequest) -> String {
    let mut url = request.url.clone();
    if request.query.is_empty() {
        return url;
    }
    url.truncate(url.find('#').unwrap_or(url.len()));
    for (key, value) in &request.query {
        url.push(if url.contains('?') { '&' } else { '?' });
        url.push_str(&percent_encode_marked(key));
        url.push('=');
        url.push_str(&percent_encode_marked(value));
    }
    url
}

/// What an Adapter's request may not hold, whatever it asks: two bodies, or a header the
/// connection sets.
pub(crate) fn well_formed(request: &SiteRequest) -> Result<(), OperationError> {
    let own = (request.headers.keys())
        .any(|name| OWN_HEADERS.iter().any(|own| name.eq_ignore_ascii_case(own)));
    if own {
        return Err(OperationError::new(
            ErrorKind::InvalidInput,
            "the adapter's request sets a header Bowerbird sets itself",
        )
        .with_hint("leave out host, content-length, transfer-encoding and connection"));
    }
    let bodies = [
        request.body.is_some(),
        request.json.is_some(),
        request.form.is_some(),
    ];
    if bodies.iter().filter(|&&given| given).count() > 1 {
        return Err(OperationError::new(
            ErrorKind::InvalidInput,
            "the adapter's request has more than one of body, json and form",
        )
        .with_hint(REPAIR));
    }
    Ok(())
}

/// Refuses `request` if it carries a Secret, or the Site session, to another scheme or port of
/// the Tracker's own host.
fn keys_at_own_address(
    request: &SiteRequest,
    session: bool,
    url: &Url,
    hosts: &Hosts,
) -> Result<(), OperationError> {
    if !hosts.off_own_address(url) {
        return Ok(());
    }
    // Neither is sent.
    let sent = SiteRequest {
        state: None,
        terms: None,
        ..request.clone()
    };
    let keyed = serde_json::to_string(&sent)
        .map_or(true, |text| SecretMarker::names_in(&text).next().is_some());
    if session || keyed {
        return Err(off_own_address("the adapter's request", url));
    }
    Ok(())
}

fn off_own_address(what: &str, url: &Url) -> OperationError {
    OperationError::new(
        ErrorKind::InvalidInput,
        format!(
            "{what} takes a secret to {}, which is not the tracker's address",
            url.origin().ascii_serialization()
        ),
    )
    .with_hint(
        "a secret goes only to the scheme, host and port of the tracker's url: if the site \
         moved, change the url and give the secrets again",
    )
}

/// What sending `request` would refuse it for: its URL, its form, a Secret off the Tracker's
/// address, or a marker `access` has no value for.
pub(crate) fn check_request(
    request: &SiteRequest,
    access: &Access,
    hosts: &Hosts,
) -> Result<(), OperationError> {
    let url = request_url(&request.url, access, hosts)?;
    well_formed(request)?;
    keys_at_own_address(request, false, &url, hosts)?;
    let texts = (request.query.values())
        .chain(request.headers.values())
        .chain(request.form.iter().flat_map(BTreeMap::values))
        .chain(&request.body);
    for text in texts {
        access.fill_text(text)?;
    }
    if let Some(value) = &request.json {
        fill_json(value, access)?;
    }
    Ok(())
}

/// A second factor, a CAPTCHA or a browser check: Bowerbird never answers one.
fn challenged(message: &str) -> OperationError {
    OperationError::new(
        ErrorKind::Forbidden,
        format!("signed out: the site asks for {message}"),
    )
    .with_hint("turn off the second factor or CAPTCHA for this account, then clear the hold")
}

/// A challenge page: no second factor or CAPTCHA to turn off, so its own hint. A held
/// sign-in shows the hold's hint instead.
fn browser_checked() -> OperationError {
    challenged("a browser check").with_hint(CHALLENGE_HINT)
}

/// Whether a page [`is_challenge`], by its last [`MITIGATED`] header.
pub(crate) fn challenged_page(response: &SiteResponse) -> bool {
    is_challenge(response.headers.get(MITIGATED).map(String::as_str))
}

/// Whether the Adapter read a call limit in a page whose status does not say so.
fn over_the_limit(parsed: &Result<Value, ScriptError>) -> bool {
    (parsed.as_ref().err()).is_some_and(|error| thrown(error) == Some("call_limit"))
}

/// Whether a page refused who is asking: the Adapter's `signed_out`, or a 401 or 403 that
/// is no challenge and the Adapter threw nothing of its own on but `site_said`.
pub(crate) fn signed_out(
    status: u16,
    challenge: bool,
    parsed: &Result<Value, ScriptError>,
) -> bool {
    let by_status = !challenge && StatusCode::from_u16(status).is_ok_and(refuses_the_key);
    match parsed {
        Err(error) => match thrown(error) {
            Some("signed_out") => true,
            None | Some("site_said") => by_status,
            Some(_) => false,
        },
        Ok(_) => by_status,
    }
}

/// The Adapter's message on an error page, or its status.
fn said(status: u16, message: Option<&str>) -> String {
    message.map_or_else(|| format!("HTTP {status}"), str::to_owned)
}

/// A page that is no listing and refused no one, by its status. A 4xx `refused_for_good`
/// is the site answering a request it does not take, such as a moved path: the Adapter is
/// out of step until a person fixes it.
fn error_page(status: u16, message: Option<&str>) -> OperationError {
    let said = said(status, message);
    let error = OperationError::new(ErrorKind::Unavailable, format!("the site said: {said}"));
    if StatusCode::from_u16(status).is_ok_and(refused_for_good) {
        return error
            .with_hint(REPAIR)
            .indexer_failing(FailingCause::Changed);
    }
    error
}

fn to_input(input: &impl serde::Serialize) -> Result<Value, OperationError> {
    serde_json::to_value(input)
        .map_err(|error| OperationError::new(ErrorKind::Internal, error.to_string()))
}

/// The typed failure an Adapter threw, by name.
pub(crate) fn thrown(error: &ScriptError) -> Option<&str> {
    error.thrown.as_ref()?.get("failure")?.as_str()
}

pub(crate) fn thrown_message(error: &ScriptError) -> Option<&str> {
    error.thrown.as_ref()?.get("message")?.as_str()
}

/// Every string in `value` with its markers filled.
fn fill_json(value: &Value, access: &Access) -> Result<Value, OperationError> {
    Ok(match value {
        Value::String(text) => Value::String(access.fill_text(text)?),
        Value::Array(items) => Value::Array(
            items
                .iter()
                .map(|item| fill_json(item, access))
                .collect::<Result<_, _>>()?,
        ),
        Value::Object(fields) => Value::Object(
            fields
                .iter()
                .map(|(key, item)| Ok((key.clone(), fill_json(item, access)?)))
                .collect::<Result<_, OperationError>>()?,
        ),
        other => other.clone(),
    })
}

fn add(total: &mut Dropped, more: Dropped) {
    for (reason, count) in more {
        *total.entry(reason).or_default() += count;
    }
}

/// The first Listing field serde refuses, as `listing 2, seeder: 5: unknown field ...`.
pub(crate) fn wrong_field(page: &Value) -> Option<String> {
    let listings = page.get("listings")?.as_array()?;
    listings.iter().enumerate().find_map(|(index, listing)| {
        let fields = listing.as_object()?;
        fields.iter().find_map(|(field, value)| {
            let error = field_error(field, value)?;
            Some(format!("listing {index}, {field}: {value}: {error}"))
        })
    })
}

/// Why `field` alone does not read; `ids` by its own fields.
fn field_error(field: &str, value: &Value) -> Option<String> {
    fn first<T: DeserializeOwned>(prefix: &str, value: &Value) -> Option<String> {
        value.as_object()?.iter().find_map(|(key, item)| {
            serde_json::from_value::<T>(json!({ key: item }))
                .err()
                .map(|error| format!("{prefix}.{key}: {error}"))
        })
    }
    let nested = match field {
        "ids" => first::<ListingIds>("ids", value),
        _ => None,
    };
    nested.or_else(|| {
        serde_json::from_value::<Listing>(json!({ field: value }))
            .err()
            .map(|error| error.to_string())
    })
}

impl IndexerProtocol for AdapterIndexer {
    fn search<'a>(
        &'a self,
        query: &'a SearchQuery,
    ) -> BoxFuture<'a, Result<Vec<Release>, OperationError>> {
        async move {
            self.search_releases(query, false)
                .await
                .map(|searched| searched.releases)
        }
        .boxed()
    }

    /// `search_request` asked again for its first page, with what the site was last found to
    /// find by: it is pure, so after a `search` the terms are the ones it sent.
    fn search_terms<'a>(&'a self, query: &'a SearchQuery) -> BoxFuture<'a, Option<String>> {
        async move {
            if !self.adapter.search.contains(&query.kind) {
                return None;
            }
            let mut input = self.search_input(query, false);
            let sites = self.sessions.capabilities();
            let (own, url) = (&self.variables, &self.indexer.url);
            if let Some(found) = sites.of(&self.indexer_id, url, own, &self.adapter) {
                input.variables =
                    variable::with_found(&self.adapter.variables, own.clone(), &found);
            }
            let input = to_input(&input).ok()?;
            let request: SiteRequest = self.call("search_request", input).await.ok()?;
            request.terms
        }
        .boxed()
    }

    fn has_feed(&self) -> bool {
        self.indexer.check_new_releases
    }

    fn used_for(&self, title: &Title) -> bool {
        self.indexer.used_for(title, &self.adapter.search)
    }

    fn searched_for(&self, title: &Title) -> bool {
        self.indexer.searched_for(title, &self.adapter.search)
    }

    fn points(&self, kind: Kind) -> i64 {
        self.indexer.points(kind)
    }

    fn quota_resets_at(&self) -> BoxFuture<'_, Option<i64>> {
        async move {
            let quota = self.http.quota(&self.rate_limit_key).await?;
            (quota.left() == 0).then_some(quota.resets_at)
        }
        .boxed()
    }

    fn search_wait(&self) -> BoxFuture<'_, Option<SearchWait>> {
        async move {
            let (why, until) =
                (self.http.search_held(&self.rate_limit_key, self.has_feed())).await?;
            Some(SearchWait { why, until })
        }
        .boxed()
    }

    fn feed_page<'a>(
        &'a self,
        next: Option<&'a PageToken>,
    ) -> BoxFuture<'a, Result<FeedPage, OperationError>> {
        async move {
            let (checked, next) = self.feed_checked(next).await?;
            Ok(FeedPage {
                next,
                releases: checked.releases,
                ahead: checked.ahead,
                dropped: checked.dropped,
            })
        }
        .boxed()
    }

    fn fetch_link<'a>(
        &'a self,
        release: &'a Release,
    ) -> BoxFuture<'a, Result<FetchedLink, OperationError>> {
        async move {
            let access = self.access_now();
            self.link_access_known(release.link.as_str(), &access)?;
            let on_hosts = |url: &Url| self.hosts.allow(url);
            let headers = (self.link_headers(release.link.as_str(), &access).await)
                .map_err(|e| self.redacted(e))?;
            let link = release.link.as_str();
            let keyed = !headers.is_empty() || SecretMarker::names_in(link).next().is_some();
            // A magnet has no host. A link off the Hosts is judged below, and gets no header.
            if keyed
                && let Ok(url) = Url::parse(access.fill(&release.link)?.expose())
                && on_hosts(&url)
                && self.hosts.off_own_address(&url)
            {
                return Err(self.redacted(off_own_address("the release link", &url)));
            }
            let fetched = self
                .http
                .fetch_link(
                    &self.rate_limit_key,
                    &access,
                    &release.link,
                    &headers,
                    &on_hosts,
                )
                .await?;
            if let FetchedLink::Magnet(magnet) = &fetched
                && crate::client_download_id::names_two(magnet.expose())
            {
                let reason = "the magnet link names more than one torrent";
                return Err(OperationError::new(ErrorKind::InvalidInput, reason));
            }
            Ok(fetched)
        }
        .boxed()
    }
}

fn insert_secret(headers: &mut HeaderMap, name: HeaderName, value: &str) {
    if let Ok(mut value) = HeaderValue::from_str(value) {
        value.set_sensitive(true);
        headers.insert(name, value);
    }
}

fn timestamp(text: &str) -> Option<jiff::Timestamp> {
    text.parse().ok()
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn a_request_url_keeps_its_secrets_off_the_host() {
        let access = Access::default()
            .with("key", "made-up")
            .with("at", "x@y.example/");
        let site = Url::parse("https://tracker.example/").unwrap();
        let hosts = Hosts::new(["made-up.tracker.example".to_owned()]).with_own(site);
        let key = SecretMarker::new("key");
        let at = SecretMarker::new("at");
        for (url, refused) in [
            (format!("https://tracker.example/{key}?k={key}"), None),
            (format!("https://ada:{key}@tracker.example/"), None),
            (
                format!("https://{key}.tracker.example/"),
                Some("a secret in its request's host"),
            ),
            (
                format!("https://{at}@tracker.example/"),
                Some("a secret in its request's host"),
            ),
            (
                "http://tracker.example/".to_owned(),
                Some("not one of its hosts"),
            ),
            (
                "ftp://tracker.example/".to_owned(),
                Some("not one of its hosts"),
            ),
        ] {
            let error = request_url(&url, &access, &hosts).err();
            match (&error, refused) {
                (None, None) => {}
                (Some(error), Some(why)) => {
                    assert!(error.message.contains(why), "{url}: {error:?}");
                    assert!(!error.message.contains("made-up"), "{url}: {error:?}");
                }
                _ => panic!("{url}: {error:?}"),
            }
        }
    }

    /// A sign-in that times out or meets nothing listening got no answer, so it holds
    /// nothing.
    #[tokio::test]
    async fn a_timeout_and_a_refused_connection_are_no_answer() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let silent = format!("http://{}/do-login.php", listener.local_addr().unwrap());
        // Reads the request and never answers.
        tokio::spawn(async move {
            let _held = listener.accept().await;
            std::future::pending::<()>().await;
        });
        let client = reqwest::Client::builder()
            .timeout(Duration::from_millis(200))
            .build()
            .unwrap();
        let timed_out = client.post(&silent).send().await.unwrap_err();
        assert!(timed_out.is_timeout(), "{timed_out:?}");
        assert!(unanswered(&timed_out.into()));

        let refused = format!("http://{}/", bowerbird_http::testing::REFUSING);
        let refused = client.get(&refused).send().await.unwrap_err();
        assert!(unanswered(&refused.into()));
    }
}
