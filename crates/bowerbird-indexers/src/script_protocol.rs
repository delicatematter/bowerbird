//! The script protocol: Bowerbird owns the loop, the network, the Secrets and the Rate
//! limit; the script only describes a request and reads a response.

use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

use bowerbird_core::id::IndexerId;
use bowerbird_core::plugin::{
    Dropped, FailingCause, FeedPage, FetchedLink, IndexerProtocol, PageToken, SearchQuery,
};
use bowerbird_core::{Access, ErrorKind, FilledLink, Kind, OperationError, Release, SecretMarker};
use bowerbird_http::{HttpClient, HttpError, RateLimitKey, link_refused, read_torrent};
use bowerbird_script::{Script, ScriptError, ScriptHost};
use bowerbird_secrets::Plaintext;
use futures::FutureExt as _;
use futures::future::BoxFuture;
use reqwest::Method;
use reqwest::header::{CONTENT_TYPE, COOKIE, HeaderMap, HeaderValue, LOCATION};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use url::Url;

use crate::indexer::Indexer;
use crate::indexer_script::{self, IndexerScript, SignIn};
use crate::listing::{Checked, Contract, Hosts, Listing, ListingIds, ListingPage, SeedRule};
use crate::recent_responses::RecentResponses;
use crate::sign_in::{Jar, Refused, SIGN_IN_STEPS, SIGN_INS_PER_DAY, SiteSessions};
use crate::sign_in_hold::{Hold, HoldWhy};
use crate::site_request::{SiteMethod, SiteRequest, SiteResponse};

const REPAIR: &str = "the Indexer script is out of step with its site: check it with indexer_test";

/// One configured Indexer, built with its script.
pub struct ScriptIndexer {
    indexer_id: IndexerId,
    indexer: Indexer,
    script: IndexerScript,
    compiled: Arc<Script>,
    host: Arc<ScriptHost>,
    http: HttpClient,
    rate_limit_key: RateLimitKey,
    access: Access,
    /// A pasted cookie, sent as it is.
    cookie: Option<Plaintext>,
    hosts: Hosts,
    responses: RecentResponses,
    sessions: SiteSessions,
    /// The script's Sign-ins this Indexer gives the Access for, in order.
    sign_ins: Vec<SignIn>,
}

/// The cookies a Site request carries, and the Sign-in they came from.
type Signed = Option<(SignIn, Jar)>;

/// An Indexer with the values of the Secrets its `access` names.
pub struct WithAccess {
    pub id: IndexerId,
    pub indexer: Indexer,
    /// By Access name.
    pub values: BTreeMap<String, Plaintext>,
}

/// The Access an Indexer's Secrets give its script: what a Site session is made with.
pub(crate) fn config_access(
    script: &IndexerScript,
    values: &BTreeMap<String, Plaintext>,
) -> Access {
    let mut access = Access::default();
    for (name, value) in values {
        access = access.with(name, value.expose());
    }
    let sign_ins = script.usable_sign_ins(|name| values.contains_key(name));
    // Each value of a pasted cookie is marked too, should the site echo one alone;
    // filling one of those markers gives the whole cookie, which nothing asks for.
    if sign_ins.contains(&SignIn::Cookie)
        && let Some(cookie) = values.get(indexer_script::COOKIE)
    {
        for (_, value) in Jar::pasted(cookie.expose()).cookies() {
            access = access.with(indexer_script::COOKIE, value);
        }
    }
    access
}

impl ScriptIndexer {
    pub fn new(
        WithAccess {
            id: indexer_id,
            indexer,
            values,
        }: WithAccess,
        script: IndexerScript,
        host: Arc<ScriptHost>,
        http: HttpClient,
        responses: RecentResponses,
        sessions: SiteSessions,
    ) -> Result<Self, OperationError> {
        let compiled = host.compile(&script.source).map_err(|error| {
            OperationError::new(ErrorKind::InvalidInput, format!("its script: {error}"))
        })?;
        let url = Url::parse(&indexer.url)
            .map_err(|error| OperationError::new(ErrorKind::InvalidInput, error.to_string()))?;
        let hosts = Hosts::new(
            script
                .hosts
                .iter()
                .cloned()
                .chain(url.host_str().map(str::to_owned)),
        );
        let access = config_access(&script, &values);
        let sign_ins = script.usable_sign_ins(|name| values.contains_key(name));
        Ok(Self {
            sign_ins,
            rate_limit_key: RateLimitKey::Indexer(indexer_id.clone()),
            indexer_id,
            indexer,
            script,
            compiled: Arc::new(compiled),
            host,
            http,
            access,
            cookie: values.get(indexer_script::COOKIE).cloned(),
            hosts,
            responses,
            sessions,
        })
    }

    /// Pages until the script gives no `next` or the Indexer's `max_pages` is reached. A
    /// Kind the header does not list is not searched. With `every_category` the script is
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

    async fn search_pages(
        &self,
        query: &SearchQuery,
        every_category: bool,
    ) -> Result<Checked, OperationError> {
        let mut searched = Checked::default();
        if !self.script.search.contains(&query.kind) {
            return Ok(searched);
        }
        let mut input = serde_json::to_value(query)
            .map_err(|error| OperationError::new(ErrorKind::Internal, error.to_string()))?;
        let categories = if every_category {
            Vec::new()
        } else {
            self.kind_categories(query.kind)
        };
        if let Value::Object(fields) = &mut input {
            fields.insert("url".to_owned(), self.indexer.url.clone().into());
            fields.insert("categories".to_owned(), json!(categories));
            fields.insert("site_categories".to_owned(), json!(self.site_categories()));
        }
        let mut seen = HashSet::new();
        let mut next = Value::Null;
        for _ in 0..self.indexer.max_pages {
            if let Value::Object(fields) = &mut input {
                fields.insert("next".to_owned(), next.clone());
            }
            let (checked, page_next) = self.page("search_request", input.clone(), false).await?;
            add(&mut searched.dropped, checked.dropped);
            for release in checked.releases {
                if seen.insert(release.id.clone()) {
                    searched.releases.push(release);
                }
            }
            match page_next {
                Some(token) => next = token,
                None => break,
            }
        }
        Ok(searched)
    }

    /// Every category in the header: what the Feed names.
    fn site_categories(&self) -> Vec<&str> {
        self.script.categories.keys().map(String::as_str).collect()
    }

    /// The categories the header maps to `kind`.
    fn kind_categories(&self, kind: Kind) -> Vec<&str> {
        self.script
            .categories
            .iter()
            .filter(|(_, mapped)| **mapped == kind)
            .map(|(category, _)| category.as_str())
            .collect()
    }

    /// One request and its page: asked of `function`, sent, parsed and checked. A page
    /// that fails the check fails whole, so nothing from it is judged.
    async fn page(
        &self,
        function: &'static str,
        input: Value,
        feed: bool,
    ) -> Result<(Checked, Option<Value>), OperationError> {
        let request: SiteRequest = self.call(function, input).await?;
        // A form session the site ended is signed in again once, here, so the call that
        // found it ended still gets its page.
        let mut sign_in_again = true;
        let (status, parsed, kind) = loop {
            let used = self.cookies().await?;
            let kind = used.as_ref().map(|(kind, _)| *kind);
            let mut jar = used.as_ref().map(|(_, jar)| jar.clone());
            let response = self.send(&request, kind, jar.as_mut()).await?;
            self.renew(used.as_ref(), jar.as_ref()).await;
            self.responses
                .keep(&self.indexer_id, function, &request, &response);
            let parsed = self.call_raw::<Value>("parse", json!(response)).await?;
            if let (true, Some((SignIn::Form, used)), Err(error)) = (sign_in_again, &used, &parsed)
                && thrown(error) == Some("signed_out")
            {
                sign_in_again = false;
                self.session_ended(used).await;
                continue;
            }
            break (response.status, parsed, kind);
        };
        let ok = (200..300).contains(&status);
        // On an error page a typed failure the script threw (`signed_out`) still wins, but
        // any other parse failure is the site's outage, not the script's fault.
        let page = match parsed {
            Ok(page) if ok => self.listing_page(page)?,
            Err(error) if ok || error.thrown.is_some() => {
                return Err(self.script_failure("parse", error, kind));
            }
            _ => {
                return Err(OperationError::new(
                    ErrorKind::Unavailable,
                    format!("the site said: HTTP {status}"),
                ));
            }
        };
        let access = self.access_now();
        let contract = Contract {
            indexer_id: &self.indexer_id,
            access: &access,
            hosts: &self.hosts,
            feed,
        };
        let checked = contract.check(page.listings);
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
                    "{}: parse: more than half its Listings dropped ({}){first}",
                    self.script_name(),
                    reasons.join(", ")
                ),
            )
            .with_hint(REPAIR)
            .indexer_failing(FailingCause::MostlyDropped));
        }
        Ok((checked, page.next))
    }

    /// `function(input)` under the script limits, off the async threads.
    async fn call<O: DeserializeOwned + Send + 'static>(
        &self,
        function: &'static str,
        input: Value,
    ) -> Result<O, OperationError> {
        self.call_raw(function, input)
            .await?
            .map_err(|error| self.script_failure(function, error, None))
    }

    /// `script <id>`, as error messages name it.
    fn script_name(&self) -> String {
        format!("script {}", self.indexer.script)
    }

    /// A misspelt or mistyped field fails the page, named with its value.
    fn listing_page(&self, page: Value) -> Result<ListingPage, OperationError> {
        serde_json::from_value::<ListingPage>(page.clone()).map_err(|error| {
            let why = wrong_field(&page).unwrap_or_else(|| error.to_string());
            OperationError::new(
                ErrorKind::Unavailable,
                format!(
                    "{}: parse: {}",
                    self.script_name(),
                    self.access_now().mark(&why)
                ),
            )
            .with_hint(REPAIR)
        })
    }

    /// A typed failure the script threw, or any other script error; `signed_in` is the
    /// Sign-in the failed request went with.
    fn script_failure(
        &self,
        function: &str,
        error: ScriptError,
        signed_in: Option<SignIn>,
    ) -> OperationError {
        let typed = error.thrown.as_ref().and_then(|thrown| {
            let failure = thrown.get("failure")?.as_str()?;
            let message = thrown.get("message").and_then(Value::as_str).unwrap_or("");
            Some((failure, message))
        });
        match typed {
            Some(("signed_out", message)) => match signed_in {
                // Nothing renews a pasted cookie but the person who pasted it.
                Some(SignIn::Cookie) => OperationError::new(
                    ErrorKind::Forbidden,
                    format!("signed out: the cookie is no longer accepted: {message}"),
                )
                .with_hint(
                    "sign in to the site in a browser and paste its cookie into access.cookie",
                ),
                Some(SignIn::Form) => OperationError::new(
                    ErrorKind::Forbidden,
                    format!("signed out: the site ended a fresh session: {message}"),
                )
                .with_hint("sign in to the site in a browser to see why"),
                None => OperationError::new(ErrorKind::Forbidden, format!("signed out: {message}"))
                    .with_hint("check the Indexer's access: a key or cookie may have expired"),
            },
            Some(("challenge", message)) => challenged(message),
            Some(("site_said", message)) => {
                OperationError::new(ErrorKind::Unavailable, format!("the site said: {message}"))
            }
            Some(("changed", message)) => OperationError::new(
                ErrorKind::Unavailable,
                format!("the site changed: {message}"),
            )
            .with_hint(REPAIR)
            .indexer_failing(FailingCause::Changed),
            _ => {
                let hint = error.hint.clone().unwrap_or_else(|| REPAIR.to_owned());
                OperationError::new(
                    ErrorKind::Unavailable,
                    format!("{}: {function}: {error}", self.script_name()),
                )
                .with_hint(hint)
            }
        }
    }

    async fn call_raw<O: DeserializeOwned + Send + 'static>(
        &self,
        function: &'static str,
        input: Value,
    ) -> Result<Result<O, ScriptError>, OperationError> {
        let host = Arc::clone(&self.host);
        let script = Arc::clone(&self.compiled);
        tokio::task::spawn_blocking(move || host.call::<Value, O>(&script, function, &input))
            .await
            .map_err(|error| OperationError::new(ErrorKind::Internal, error.to_string()))
    }

    /// Sends one Site request: only to the hosts, under the Rate limit, following no
    /// redirect, with markers filled on the wire alone. The answer comes back with every
    /// value swapped back to its marker.
    ///
    /// `jar`, from the Sign-in `signed_in`, goes as the Cookie header and takes what the
    /// site sets; its values are marked like the Access, as are those the site just
    /// replaced.
    async fn send(
        &self,
        request: &SiteRequest,
        signed_in: Option<SignIn>,
        jar: Option<&mut Jar>,
    ) -> Result<SiteResponse, SendFailed> {
        let response = self.send_raw(request, jar.as_deref()).await?;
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
            jar.take(response.headers());
            jars.push(jar.clone());
        }
        let body = read_body(response, self.host.limits().max_string_size)
            .await
            .map_err(SendFailed::sent)?;
        let body = String::from_utf8_lossy(&body);
        let texts = [url.as_str(), &body]
            .into_iter()
            .chain(headers.iter().map(|(_, value)| value.as_str()));
        let learned = self.sessions.links().learn(
            &self.indexer_id,
            &self.access,
            &self.script.link_access,
            texts,
        );
        let marking = (jars.iter()).fold(learned, |marking, jar| match signed_in {
            Some(SignIn::Cookie) => (jar.cookies()).fold(marking, |marking, (_, value)| {
                marking.with(indexer_script::COOKIE, value)
            }),
            _ => jar.access(marking),
        });
        Ok(SiteResponse {
            status,
            url: marking.mark(&url),
            headers: headers
                .into_iter()
                .map(|(name, value)| (name, marking.mark(&value)))
                .collect(),
            body: marking.mark(&body),
            state: request.state.clone(),
        })
    }

    async fn send_raw(
        &self,
        request: &SiteRequest,
        jar: Option<&Jar>,
    ) -> Result<reqwest::Response, SendFailed> {
        let builder = self
            .site_request(request, jar)
            .map_err(SendFailed::unsent)?;
        let turn = (self.http.turn(&self.rate_limit_key).await)
            .map_err(|error| SendFailed::unsent(error.into()))?;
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
        let mut url = Url::parse(&fill(&request.url)?).map_err(|_| {
            OperationError::new(
                ErrorKind::InvalidInput,
                "the script's request URL is not a URL",
            )
            .with_hint(REPAIR)
        })?;
        if !self.hosts.allow(&url) {
            return Err(OperationError::new(
                ErrorKind::InvalidInput,
                format!(
                    "the script asked for {}, which is not one of its hosts",
                    access.mark(url.host_str().unwrap_or("no host"))
                ),
            )
            .with_hint("add the host to the script's hosts, if it belongs to the site"));
        }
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
        let mut builder = self.http.request_unfollowed(method, url.as_str());
        for (name, value) in &request.headers {
            builder = builder.header(name.as_str(), fill(value)?);
        }
        if let Some(cookie) = jar.and_then(Jar::header) {
            builder = builder.header(COOKIE, cookie);
        }
        let bodies = [
            request.body.is_some(),
            request.json.is_some(),
            request.form.is_some(),
        ];
        if bodies.iter().filter(|&&given| given).count() > 1 {
            return Err(OperationError::new(
                ErrorKind::InvalidInput,
                "the script's request has more than one of body, json and form",
            )
            .with_hint(REPAIR));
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

    /// The link fetched through the script's `link_request`: one request, its 3xx to a
    /// magnet taken, anything else not followed.
    async fn fetch_by_script(&self, release: &Release) -> Result<FetchedLink, OperationError> {
        let input = json!({
            "name": release.name,
            "link": release.link.as_str(),
            "info_url": release.info_url,
            "url": self.indexer.url,
        });
        let request: SiteRequest = self.call("link_request", input).await?;
        let signed = self.cookies().await?;
        let response = self
            .send_raw(&request, signed.as_ref().map(|(_, jar)| jar))
            .await?;
        let status = response.status();
        if status.is_redirection() {
            let location = response
                .headers()
                .get(LOCATION)
                .and_then(|location| location.to_str().ok())
                .map(FilledLink::received);
            return match location {
                Some(magnet) if magnet.is_magnet() => Ok(FetchedLink::Magnet(magnet)),
                _ => Err(OperationError::new(
                    ErrorKind::InvalidInput,
                    "the Release link redirected somewhere other than a magnet",
                )),
            };
        }
        if !status.is_success() {
            return Err(link_refused(response.url(), status));
        }
        read_torrent(response).await
    }

    /// The cookies a Site request carries, from the first of the Indexer's Sign-ins that
    /// gives some: the pasted cookie, or the Site session, signed in first when there is
    /// none. A form sign-in held on a Challenge falls to the next Sign-in.
    async fn cookies(&self) -> Result<Signed, OperationError> {
        let mut challenged = None;
        for &kind in &self.sign_ins {
            match kind {
                SignIn::Cookie => {
                    if let Some(cookie) = &self.cookie {
                        return Ok(Some((kind, Jar::pasted(cookie.expose()))));
                    }
                }
                SignIn::Form => match self.session().await {
                    Ok(jar) => return Ok(Some((kind, jar))),
                    Err(Refused {
                        error,
                        challenge: true,
                    }) => challenged = Some(error),
                    Err(refused) => return Err(refused.error),
                },
            }
        }
        challenged.map_or(Ok(None), Err)
    }

    async fn session(&self) -> Result<Jar, Refused> {
        let session = self.sessions.of(&self.indexer_id);
        let mut session = session.lock().await;
        (self.sessions)
            .settle(&self.indexer_id, &mut session, &self.access)
            .await?;
        if !session.cookies.is_empty() {
            return Ok(session.cookies.clone());
        }
        if let Some(hold) = &session.held {
            return Err(hold.into());
        }
        let day = bowerbird_core::date::now_seconds().div_euclid(86_400);
        if !session.count_sign_in(day) {
            return Err(OperationError::new(
                ErrorKind::Forbidden,
                format!("signed out: {SIGN_INS_PER_DAY} sign-ins today, each ended by the site"),
            )
            .with_hint(
                "sign in to the site in a browser to see why; Bowerbird signs in again tomorrow, or once the Indexer's access changes",
            )
            .into());
        }
        match self.sign_in().await {
            Ok(jar) => {
                session.cookies = jar.clone();
                Ok(jar)
            }
            Err(SignInFailed {
                error,
                access_sent,
                refused,
                challenge,
            }) => {
                let error = if access_sent && !refused && error.indexer_failing.is_none() {
                    error.indexer_failing(FailingCause::Refused).with_hint(
                        "sign in to the site in a browser to check the account, then sign_in_hold_clear",
                    )
                } else {
                    error
                };
                if !access_sent {
                    session.uncount_sign_in();
                }
                if refused || access_sent {
                    let hold = Hold {
                        error: error.clone(),
                        challenge,
                        since: bowerbird_core::date::now_seconds(),
                        why: if refused {
                            HoldWhy::Refused
                        } else {
                            HoldWhy::Unanswered
                        },
                    };
                    (self.sessions)
                        .hold(&self.indexer_id, &mut session, hold, &self.access)
                        .await;
                }
                Err(Refused { error, challenge })
            }
        }
    }

    /// The script's `login` run to its end: each request it returns is sent, under the
    /// Rate limit and to the Hosts alone, and the cookies set are kept.
    async fn sign_in(&self) -> Result<Jar, SignInFailed> {
        let mut jar = Jar::default();
        let mut response = Value::Null;
        let mut access_sent = false;
        // One more `login` than requests: it reads the last request's answer.
        for step in 0..=SIGN_IN_STEPS {
            let input = json!({ "url": self.indexer.url, "response": response });
            let called = self.call_raw::<Option<SiteRequest>>("login", input).await;
            let next = match called.map_err(|error| SignInFailed::new(error, access_sent))? {
                Ok(next) => next,
                Err(error) => return Err(self.sign_in_failure(error, access_sent)),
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
                return Ok(jar);
            };
            let sent = (self.send(&request, Some(SignIn::Form), Some(&mut jar))).await;
            let left = !matches!(sent, Err(SendFailed { left: false, .. }));
            access_sent |= left && self.carries_access(&request);
            let sent = sent.map_err(|failed| SignInFailed::new(failed.error, access_sent))?;
            self.responses
                .keep(&self.indexer_id, "login", &request, &sent);
            response = json!(sent);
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
    /// the account.
    fn sign_in_failure(&self, error: ScriptError, access_sent: bool) -> SignInFailed {
        let message = error
            .thrown
            .as_ref()
            .and_then(|thrown| thrown.get("message")?.as_str())
            .unwrap_or("")
            .to_owned();
        match thrown(&error) {
            Some("signed_out") => SignInFailed {
                error: OperationError::new(
                    ErrorKind::Forbidden,
                    format!("signed out: sign-in refused: {message}"),
                )
                .with_hint("check the user name and password in the Indexer's access"),
                access_sent,
                refused: true,
                challenge: false,
            },
            Some("challenge") => SignInFailed {
                error: challenged(&message),
                access_sent,
                refused: true,
                challenge: true,
            },
            _ => SignInFailed::new(
                self.script_failure("login", error, Some(SignIn::Form)),
                access_sent,
            ),
        }
    }

    /// Keeps what a site set on a Site request in the session, unless another call
    /// replaced the session meanwhile.
    async fn renew(&self, used: Option<&(SignIn, Jar)>, now: Option<&Jar>) {
        let (Some((SignIn::Form, used)), Some(now)) = (used, now) else {
            return;
        };
        if used == now {
            return;
        }
        let session = self.sessions.of(&self.indexer_id);
        let mut session = session.lock().await;
        if session.cookies == *used {
            session.cookies = now.clone();
        }
    }

    async fn session_ended(&self, used: &Jar) {
        let session = self.sessions.of(&self.indexer_id);
        let mut session = session.lock().await;
        if session.cookies == *used {
            session.cookies = Jar::default();
        }
    }

    fn redacted(&self, error: OperationError) -> OperationError {
        bowerbird_http::redact_error(error, &self.access_now())
    }

    /// The Config's Access and the Link Access learned so far.
    fn access_now(&self) -> Access {
        self.sessions.links().access(&self.indexer_id, &self.access)
    }

    /// A link needing Link Access no Site response has given since start waits for the
    /// next one, as a site down does: the next Feed poll or search brings it.
    fn link_access_known(&self, link: &str, access: &Access) -> Result<(), OperationError> {
        let missing = SecretMarker::names_in(link)
            .find(|name| self.script.link_access.contains(name) && !access.gives(name));
        match missing {
            Some(name) => Err(OperationError::new(
                ErrorKind::Unavailable,
                format!("link access {name}: none since start"),
            )),
            None => Ok(()),
        }
    }
}

struct SignInFailed {
    error: OperationError,
    /// A request carrying the Indexer's Access left: the site may have counted the
    /// attempt whatever came back, so it is spent and held.
    access_sent: bool,
    /// The site turned it down (`signed_out`, a challenge): held even with the Access
    /// unsent.
    refused: bool,
    challenge: bool,
}

impl SignInFailed {
    fn new(error: OperationError, access_sent: bool) -> Self {
        Self {
            error,
            access_sent,
            refused: false,
            challenge: false,
        }
    }
}

/// A Site request that failed, and whether it left Bowerbird first.
struct SendFailed {
    error: OperationError,
    left: bool,
}

impl SendFailed {
    fn unsent(error: OperationError) -> Self {
        Self { error, left: false }
    }

    fn sent(error: OperationError) -> Self {
        Self { error, left: true }
    }
}

impl From<SendFailed> for OperationError {
    fn from(failed: SendFailed) -> Self {
        failed.error
    }
}

impl From<OperationError> for Refused {
    fn from(error: OperationError) -> Self {
        Self {
            error,
            challenge: false,
        }
    }
}

/// A second factor, a CAPTCHA or a browser check: Bowerbird never answers one.
fn challenged(message: &str) -> OperationError {
    OperationError::new(
        ErrorKind::Forbidden,
        format!("signed out: the site asks for {message}"),
    )
    .with_hint(
        "Bowerbird never answers a second factor, CAPTCHA or browser check: turn it off for this account, or paste a cookie instead",
    )
}

/// The typed failure a script threw, by name.
fn thrown(error: &ScriptError) -> Option<&str> {
    error.thrown.as_ref()?.get("failure")?.as_str()
}

/// The body, refused past `limit` bytes so a site cannot fill memory.
async fn read_body(
    mut response: reqwest::Response,
    limit: usize,
) -> Result<Vec<u8>, OperationError> {
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(HttpError::from)? {
        if bytes.len() + chunk.len() > limit {
            return Err(OperationError::new(
                ErrorKind::Unavailable,
                format!("the site's answer is larger than {} KiB", limit / 1024),
            ));
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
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
fn wrong_field(page: &Value) -> Option<String> {
    let listings = page.get("listings")?.as_array()?;
    listings.iter().enumerate().find_map(|(index, listing)| {
        let fields = listing.as_object()?;
        fields.iter().find_map(|(field, value)| {
            let error = field_error(field, value)?;
            Some(format!("listing {index}, {field}: {value}: {error}"))
        })
    })
}

/// Why `field` alone does not read; `ids` and `seed_rule` by their own fields.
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
        "seed_rule" => first::<SeedRule>("seed_rule", value),
        _ => None,
    };
    nested.or_else(|| {
        serde_json::from_value::<Listing>(json!({ field: value }))
            .err()
            .map(|error| error.to_string())
    })
}

impl IndexerProtocol for ScriptIndexer {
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

    fn has_feed(&self) -> bool {
        self.indexer.feed && self.script.feed
    }

    fn feed_interval_minutes(&self) -> Option<f64> {
        self.indexer.feed_interval_minutes
    }

    fn priority(&self) -> Option<u32> {
        self.indexer.priority
    }

    /// A page not newest first fails the poll: the Cursor stops at the first older
    /// Release, so sorting quietly would hide a broken script. Each page is checked
    /// alone: a site paged by number repeats the last Listings of one page at the top of
    /// the next when Releases arrive in between.
    fn feed_page<'a>(
        &'a self,
        next: Option<&'a PageToken>,
    ) -> BoxFuture<'a, Result<FeedPage, OperationError>> {
        async move {
            let script_next = next.map_or(Value::Null, |token| token.0.clone());
            let input = json!({
                "url": self.indexer.url,
                "next": script_next,
                "categories": self.site_categories(),
            });
            let (checked, next) = self
                .page("feed_request", input, true)
                .await
                .map_err(|e| self.redacted(e))?;
            let mut newer: Option<String> = None;
            for release in &checked.releases {
                let at = release.published_at.as_deref().and_then(timestamp);
                if let (Some(at), Some(before)) = (at, newer.as_deref().and_then(timestamp))
                    && at > before
                {
                    return Err(OperationError::new(
                        ErrorKind::Unavailable,
                        format!(
                            "Feed not newest first: {} is newer than the Listing above it",
                            release.name
                        ),
                    )
                    .with_hint(REPAIR));
                }
                newer.clone_from(&release.published_at);
            }
            Ok(FeedPage {
                next: next.map(PageToken),
                releases: checked.releases,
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
            let by_script = !release.link.is_magnet()
                && self
                    .compiled
                    .functions()
                    .iter()
                    .any(|function| function.name == "link_request");
            if by_script {
                return self
                    .fetch_by_script(release)
                    .await
                    .map_err(|e| self.redacted(e));
            }
            let within = |url: &Url| self.hosts.allow(url);
            let mut headers = HeaderMap::new();
            let signed = self.cookies().await.map_err(|e| self.redacted(e))?;
            if let Some(cookie) = signed.as_ref().and_then(|(_, jar)| jar.header())
                && let Ok(mut value) = HeaderValue::from_str(&cookie)
            {
                value.set_sensitive(true);
                headers.insert(COOKIE, value);
            }
            self.http
                .fetch_link(
                    &self.rate_limit_key,
                    &access,
                    &release.link,
                    &headers,
                    &within,
                )
                .await
        }
        .boxed()
    }
}

fn timestamp(text: &str) -> Option<jiff::Timestamp> {
    text.parse().ok()
}
