//! A person's Prowlarr as a source of Trackers: each torrent indexer enabled there is a
//! Tracker here, on the Torznab Adapter (docs/architecture/indexers.md).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use bowerbird_core::id::ConfigItemId;
use bowerbird_core::store::{Store, StoreError, record};
use bowerbird_core::words::UNAUTHORIZED;
use bowerbird_core::{
    CallContext, ConfigKind, ErrorKind, Kind, Operation, OperationError, Reached, Registry,
    RegistryError, ToolClass, ValidationError, text_enum, url_field,
};
use bowerbird_http::{
    HttpClient, HttpError, MAX_LIST_BYTES, RateLimit, RateLimitKey, read_body, refuses_the_key,
};
use bowerbird_secrets::{Plaintext, SecretName, SecretUse, Secrets};
use bowerbird_settings::config::{Change, Config};
use bowerbird_settings::{Live, Need, SettingsSection};
use reqwest::Method;
use rusqlite::Connection;
use schemars::JsonSchema;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::Tracker;

const NAME: &str = "Prowlarr";
const LIMIT_KEY: RateLimitKey = RateLimitKey::Import(NAME);
/// One call an hour is its own; the rest is a person pressing Test.
const RATE_LIMIT: RateLimit = RateLimit::per_minute(60, 20);
const ADAPTER: &str = "torznab";
const LONGEST_NAME: usize = 100;
const URL: &str = "prowlarr.url";
const API_KEY: &str = "prowlarr.api_key";

/// The Prowlarr whose indexers Bowerbird uses as trackers. Both set, or both
/// null.
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
#[schemars(extend("x-order" = ["url", "api_key"]))]
pub struct ProwlarrSettings {
    /// Its web address, with its port.
    #[schemars(example = "http://127.0.0.1:9696")]
    pub url: Option<String>,
    /// Its API key, from its Settings > General.
    pub api_key: Option<SecretName>,
}

impl ProwlarrSettings {
    /// Its address, with no `/` at its end, and its key, when both are set.
    fn given(&self) -> Option<(&str, &SecretName)> {
        Some((self.url()?, self.api_key.as_ref()?))
    }

    fn url(&self) -> Option<&str> {
        (self.url.as_deref())
            .map(|url| url.trim().trim_end_matches('/'))
            .filter(|url| !url.is_empty())
    }
}

impl SettingsSection for ProwlarrSettings {
    const KEY: &'static str = "prowlarr";

    fn validate(&self) -> Vec<ValidationError> {
        (self.url())
            .and_then(|url| url_field::check(URL, url, Some(API_KEY)))
            .into_iter()
            .collect()
    }

    fn needs(&self) -> Vec<Need> {
        let need = match (self.url(), &self.api_key) {
            (Some(_), None) => Need::new(API_KEY, "Enter the API key for this address."),
            (None, Some(_)) => Need::new(URL, "Enter the address for this API key."),
            _ => return Vec::new(),
        };
        vec![need]
    }
}

/// What a refresh did to the Trackers.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Refreshed {
    /// Those reached through Prowlarr now.
    pub trackers: usize,
    pub added: usize,
    pub changed: usize,
    pub removed: usize,
}

#[derive(Clone)]
pub struct Prowlarr {
    settings: Live<ProwlarrSettings>,
    http: HttpClient,
    secrets: Secrets,
    config: Config,
    store: Store,
    /// One refresh at a time, so the later one has the last word.
    refreshing: Arc<tokio::sync::Mutex<()>>,
}

impl Prowlarr {
    pub fn new(
        settings: Live<ProwlarrSettings>,
        http: HttpClient,
        secrets: Secrets,
        config: Config,
        store: Store,
    ) -> Self {
        http.set_rate_limit(&LIMIT_KEY, Some(RATE_LIMIT));
        Self {
            settings,
            http,
            secrets,
            config,
            store,
            refreshing: Arc::default(),
        }
    }

    pub fn connected(&self) -> bool {
        self.settings.get().given().is_some()
    }

    /// Makes the Trackers match what Prowlarr has now, or removes them once no Prowlarr is
    /// connected. A Prowlarr that gives no full list changes nothing. `by` is who the save is
    /// logged as.
    pub async fn refresh(&self, by: &str) -> Result<Refreshed, OperationError> {
        let _one = self.refreshing.lock().await;
        let settings = self.settings.get();
        let (url, key, listed) = match settings.given() {
            Some((url, name)) => {
                let key = self.key(name).ok_or_else(|| {
                    OperationError::new(ErrorKind::InvalidInput, "prowlarr.api_key: not set")
                })?;
                let listed = self.get::<Vec<Listed>>(url, &key, "/api/v1/indexer").await;
                (url, Some(key), listed.map_err(Failed::told)?)
            }
            None => {
                // Half a connection is not one a person removed: its Trackers stay.
                if let Some(need) = settings.needs().first() {
                    let message = format!("{}: not set", need.key);
                    return Err(OperationError::new(ErrorKind::InvalidInput, message));
                }
                ("", None, Vec::new())
            }
        };
        let config = self.config.clone();
        let held = bowerbird_core::blocking(move || config.list(Some(Tracker::KEY)))
            .await??
            .into_iter()
            .flat_map(|kind| kind.items)
            .map(|item| (item.id, item.item))
            .collect();
        let Plan {
            changes,
            ids,
            left_out,
            refreshed,
        } = plan(url, &listed, &held);
        let secrets = ids.iter().filter_map(|id| {
            let name = SecretName::try_new(own_secret(id)).ok()?;
            Some((name, key.clone()?))
        });
        self.config.save_own(changes, secrets.collect(), by).await?;
        (self.store)
            .call(move |connection| keep_left_out(connection, &left_out))
            .await?;
        Ok(refreshed)
    }

    /// For a Test of the stored connection; `None` with none stored.
    async fn reach_stored(&self) -> Option<Reached> {
        let settings = self.settings.get();
        let (url, name) = settings.given()?;
        // Only a hand edit leaves the Secret unset (a save refuses it): nothing to ask with.
        let key = self.key(name)?;
        Some(self.reach(url, &key).await)
    }

    async fn reach(&self, url: &str, key: &Plaintext) -> Reached {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Status {
            app_name: String,
        }
        let status = self.get::<Status>(url, key, "/api/v1/system/status").await;
        match status {
            Ok(status) if status.app_name == NAME => Reached::Ready,
            Ok(_) | Err(Failed::Unreadable) => Reached::WrongApp,
            Err(Failed::Refused) => Reached::Refused,
            Err(Failed::Http(_)) => Reached::Down,
        }
    }

    fn key(&self, name: &SecretName) -> Option<Plaintext> {
        (self.secrets).get(name, SecretUse::part(ProwlarrSettings::KEY))
    }

    async fn get<T: DeserializeOwned>(
        &self,
        url: &str,
        key: &Plaintext,
        path: &str,
    ) -> Result<T, Failed> {
        let request = (self.http)
            // A redirect could take the key to another host.
            .request_unfollowed(Method::GET, &format!("{url}{path}"))
            .header("X-Api-Key", key.expose());
        let response = self.http.send_limited(&LIMIT_KEY, request).await?;
        if refuses_the_key(response.status()) {
            return Err(Failed::Refused);
        }
        if !response.status().is_success() {
            return Err(HttpError::answered(&response).into());
        }
        let body = read_body(response, MAX_LIST_BYTES).await?;
        // Not serde's words: they may quote the answer.
        serde_json::from_slice(&body).map_err(|_| Failed::Unreadable)
    }
}

text_enum! {
    /// Why a site switched on in Prowlarr is no tracker here.
    pub enum SiteLeftOut ("reason a site is left out") {
        /// Bowerbird reads torrent sites alone.
        Usenet = "usenet",
        /// Its categories have neither films nor shows.
        Categories = "categories",
    }
}

/// A site switched on in Prowlarr that is no tracker here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SiteNotUsed {
    pub name: String,
    pub left_out: SiteLeftOut,
}

const LEFT_OUT: &str = "prowlarr_left_out";

/// `sites`, by their number in Prowlarr, in place of those of the last refresh.
fn keep_left_out(
    connection: &mut Connection,
    sites: &BTreeMap<u32, SiteNotUsed>,
) -> Result<(), StoreError> {
    let transaction = connection.transaction()?;
    transaction.execute(&format!("DELETE FROM {LEFT_OUT}"), [])?;
    for (number, site) in sites {
        record::put(&transaction, LEFT_OUT, "site", &number.to_string(), site)?;
    }
    Ok(transaction.commit()?)
}

/// Those the last refresh that got a full list left out, by name.
pub(crate) fn left_out(connection: &Connection) -> Result<Vec<SiteNotUsed>, StoreError> {
    let mut statement = connection.prepare(&format!("SELECT site, body FROM {LEFT_OUT}"))?;
    let mut rows = statement.query([])?;
    let mut sites: Vec<SiteNotUsed> = Vec::new();
    while let Some(row) = rows.next()? {
        let (site, body): (String, String) = (row.get(0)?, row.get(1)?);
        sites.extend(record::decode_listed(LEFT_OUT, &site, &body));
    }
    sites.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(sites)
}

enum Failed {
    Refused,
    Unreadable,
    Http(HttpError),
}

impl From<HttpError> for Failed {
    fn from(error: HttpError) -> Self {
        Self::Http(error)
    }
}

impl Failed {
    fn told(self) -> OperationError {
        match self {
            Self::Refused => OperationError::new(ErrorKind::InvalidInput, UNAUTHORIZED),
            Self::Unreadable => OperationError::new(
                ErrorKind::Unavailable,
                "Prowlarr sent an answer we cannot read",
            ),
            Self::Http(error) => error.into(),
        }
    }
}

/// An indexer as Prowlarr's API lists it: only the fields used.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Listed {
    id: u32,
    name: Option<String>,
    enable: bool,
    protocol: String,
    supports_rss: Option<bool>,
    capabilities: Option<Capabilities>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Capabilities {
    categories: Option<Vec<Category>>,
    movie_search_params: Option<Vec<String>>,
    tv_search_params: Option<Vec<String>>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Category {
    id: i64,
    #[serde(default)]
    sub_categories: Option<Vec<Category>>,
}

impl Category {
    /// Torznab's 2000s are films and its 5000s shows.
    fn holds(&self, kind: Kind) -> bool {
        let thousand = match kind {
            Kind::Film => 2,
            Kind::Show => 5,
        };
        let inner = self.sub_categories.iter().flatten();
        self.id / 1000 == thousand || inner.into_iter().any(|inner| inner.holds(kind))
    }
}

impl Listed {
    /// One line, as a Tracker's name has to be.
    fn name(&self) -> String {
        let name = self.name.as_deref().unwrap_or_default();
        let spaced = name.replace(char::is_control, " ");
        let words: Vec<&str> = spaced.split_whitespace().collect();
        let name: String = words.join(" ").chars().take(LONGEST_NAME).collect();
        if name.is_empty() {
            format!("{NAME} {}", self.id)
        } else {
            name.trim_end().to_owned()
        }
    }

    /// The Kinds its categories say it has; both when it lists none.
    fn kinds(&self) -> Vec<Kind> {
        let listed = (self.capabilities.as_ref())
            .and_then(|can| can.categories.as_deref())
            .unwrap_or_default();
        (Kind::ALL.iter().copied())
            .filter(|kind| listed.is_empty() || listed.iter().any(|c| c.holds(*kind)))
            .collect()
    }

    fn left_out(&self) -> Option<SiteLeftOut> {
        if self.protocol != "torrent" {
            Some(SiteLeftOut::Usenet)
        } else if self.kinds().is_empty() {
            Some(SiteLeftOut::Categories)
        } else {
            None
        }
    }

    /// The Torznab Adapter's values for it.
    fn variables(&self) -> Value {
        let can = self.capabilities.clone().unwrap_or_default();
        let mut variables = BTreeMap::from([("key_header", "X-Api-Key")]);
        if let Some(takes) = can.movie_search_params {
            let takes = |param: &str| takes.iter().any(|t| t == param);
            let by = match (takes("imdbId"), takes("tmdbId")) {
                (true, _) => "IMDb id",
                (false, true) => "TMDB id",
                (false, false) => "Name",
            };
            variables.insert("film_by", by);
        }
        if let Some(takes) = can.tv_search_params {
            let by = if takes.iter().any(|t| t == "tvdbId") {
                "TVDB id"
            } else {
                "Name"
            };
            variables.insert("show_by", by);
        }
        json!(variables)
    }
}

/// Every Tracker item by id; `None` for a file that does not read.
type Held = BTreeMap<ConfigItemId, Option<Value>>;

struct Plan {
    changes: Vec<Change>,
    /// Those reached through Prowlarr after it.
    ids: Vec<ConfigItemId>,
    /// By its number; none that is switched off there.
    left_out: BTreeMap<u32, SiteNotUsed>,
    refreshed: Refreshed,
}

/// The changes that make the Trackers follow `listed`, the indexers of the Prowlarr at `url`.
/// Its name, address, key and how it is searched are Prowlarr's; every other field stays as
/// the person left it.
fn plan(url: &str, listed: &[Listed], held: &Held) -> Plan {
    let mut changes = Vec::new();
    let mut ids = Vec::new();
    let mut refreshed = Refreshed::default();
    let mut left_out = BTreeMap::new();
    let mut usable: Vec<&Listed> = Vec::new();
    for indexer in listed.iter().filter(|indexer| indexer.enable) {
        match indexer.left_out() {
            None => usable.push(indexer),
            Some(why) => {
                let name = indexer.name();
                left_out.insert(
                    indexer.id,
                    SiteNotUsed {
                        name,
                        left_out: why,
                    },
                );
            }
        }
    }
    let mut found = matched(url, &usable, held);
    let mut taken: BTreeSet<String> = held.keys().map(ToString::to_string).collect();
    for indexer in usable {
        let was = found.remove(&indexer.id);
        let (id, before) = match was {
            Some(id) => (id.clone(), held.get(id).cloned().flatten()),
            None => (new_id(indexer, &mut taken), None),
        };
        let item = tracker(url, indexer, &id, before.as_ref());
        refreshed.trackers += 1;
        if before.is_none() {
            refreshed.added += 1;
        } else if before.as_ref() != Some(&item) {
            refreshed.changed += 1;
        }
        if before.as_ref() != Some(&item) {
            changes.push(change(id.clone(), Some(item), before));
        }
        ids.push(id);
    }
    for (id, item) in held {
        let ours = item.as_ref().is_some_and(|item| number(item).is_some());
        if ours && !ids.contains(id) {
            refreshed.removed += 1;
            changes.push(change(id.clone(), None, item.clone()));
        }
    }
    Plan {
        changes,
        ids,
        left_out,
        refreshed,
    }
}

/// Whether a Tracker's item is an indexer.
type Rule<'a> = &'a dyn Fn(&Value, &Listed) -> bool;

/// The Tracker each indexer already is, by its number. First by number, unless the address
/// changed and so did the name: that is another Prowlarr's. Then by name, for one removed
/// there and added again. One set up by hand on the same address counts too.
fn matched<'a>(url: &str, usable: &[&Listed], held: &'a Held) -> BTreeMap<u32, &'a ConfigItemId> {
    let mut found: BTreeMap<u32, &ConfigItemId> = BTreeMap::new();
    let mut used = BTreeSet::new();
    let same_name = |item: &Value, indexer: &Listed| {
        item.get("name").and_then(Value::as_str) == Some(indexer.name().as_str())
    };
    let same_address = |item: &Value, indexer: &Listed| {
        let at = item.get("url").and_then(Value::as_str).unwrap_or_default();
        at.trim_end_matches('/') == address(url, indexer).trim_end_matches('/')
    };
    let by_number = |item: &Value, indexer: &Listed| {
        let torznab = item.get("adapter").and_then(Value::as_str) == Some(ADAPTER);
        match number(item) {
            Some(number) => {
                number == u64::from(indexer.id)
                    && (same_address(item, indexer) || same_name(item, indexer))
            }
            None => torznab && same_address(item, indexer),
        }
    };
    let by_name =
        |item: &Value, indexer: &Listed| number(item).is_some() && same_name(item, indexer);
    let rules: [Rule<'_>; 2] = [&by_number, &by_name];
    for rule in rules {
        for indexer in usable {
            if found.contains_key(&indexer.id) {
                continue;
            }
            let is = held.iter().find(|(id, item)| {
                !used.contains(id) && item.as_ref().is_some_and(|item| rule(item, indexer))
            });
            if let Some((id, _)) = is {
                used.insert(id);
                found.insert(indexer.id, id);
            }
        }
    }
    found
}

/// The number Prowlarr gives the indexer a Tracker is.
fn number(item: &Value) -> Option<u64> {
    item.get("prowlarr").and_then(Value::as_u64)
}

fn address(url: &str, indexer: &Listed) -> String {
    format!("{url}/{}/", indexer.id)
}

fn own_secret(id: &ConfigItemId) -> String {
    format!("{}.{id}.api_key", Tracker::KEY)
}

fn change(id: ConfigItemId, item: Option<Value>, was: Option<Value>) -> Change {
    Change {
        kind: Tracker::KEY.to_owned(),
        id,
        item,
        was,
        renamed_from: None,
    }
}

fn tracker(url: &str, indexer: &Listed, id: &ConfigItemId, before: Option<&Value>) -> Value {
    let mut item = match before {
        Some(Value::Object(before)) => before.clone(),
        _ => first(indexer),
    };
    let owned = [
        ("adapter", json!(ADAPTER)),
        ("name", json!(indexer.name())),
        ("prowlarr", json!(indexer.id)),
        ("url", json!(address(url, indexer))),
        ("variables", indexer.variables()),
        ("api_key", json!(own_secret(id))),
    ];
    item.extend(owned.map(|(key, value)| (key.to_owned(), value)));
    Value::Object(item)
}

/// What a new one starts with beyond its defaults; from then on it is the person's.
fn first(indexer: &Listed) -> Map<String, Value> {
    let mut item = Map::new();
    if let [only] = indexer.kinds()[..] {
        item.insert("search_for".to_owned(), json!([{"kind": only}]));
    }
    if indexer.supports_rss == Some(false) {
        item.insert("check_new_releases".to_owned(), json!(false));
    }
    item
}

/// Its name in an id's charset, numbered while `taken`; the add page is at `new`.
fn new_id(indexer: &Listed, taken: &mut BTreeSet<String>) -> ConfigItemId {
    let name = indexer.name().to_lowercase();
    let words: Vec<&str> = (name.split(|c: char| !c.is_ascii_alphanumeric()))
        .filter(|word| !word.is_empty())
        .collect();
    let slug: String = words.join("-").chars().take(40).collect();
    let slug = slug.trim_end_matches('-');
    let base = if slug.is_empty() {
        format!("prowlarr-{}", indexer.id)
    } else {
        slug.to_owned()
    };
    let mut id = base.clone();
    let mut n = 2;
    while id == "new" || taken.contains(&id) {
        id = format!("{base}-{n}");
        n += 1;
    }
    taken.insert(id.clone());
    #[allow(clippy::expect_used, reason = "ASCII words joined by - are an id")]
    ConfigItemId::try_new(id).expect("lowercase letters, digits and -, starting with one of them")
}

pub fn register(registry: &mut Registry, prowlarr: &Prowlarr) -> Result<(), RegistryError> {
    registry.register(ProwlarrTest(prowlarr.clone()))?;
    Ok(())
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProwlarrTestInput {
    /// An address to test in place of the stored one, with `api_key`; never saved.
    #[serde(default)]
    #[schemars(example = "http://127.0.0.1:9696")]
    pub url: Option<String>,
    /// The key for `url`; never saved.
    #[serde(default)]
    pub api_key: Option<Plaintext>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ProwlarrTestOutput {
    /// Null for none stored, or one whose key secret is unset.
    pub prowlarr: Option<Reached>,
}

struct ProwlarrTest(Prowlarr);

impl Operation for ProwlarrTest {
    const NAME: &'static str = "prowlarr_test";
    const DESCRIPTION: &'static str = "Tests the stored Prowlarr (settings `prowlarr`), or `url` with `api_key`, saving nothing: `ready`, `down`, `refused`, `wrong_app`, or null.";
    const READ_ONLY: bool = true;
    const CLASS: ToolClass = ToolClass::LiveRead;
    type Input = ProwlarrTestInput;
    type Output = ProwlarrTestOutput;

    async fn call(
        &self,
        _: CallContext,
        given: ProwlarrTestInput,
    ) -> Result<ProwlarrTestOutput, OperationError> {
        let refuse = |message: String| OperationError::new(ErrorKind::InvalidInput, message);
        let prowlarr = match (given.url, given.api_key) {
            (None, None) => self.0.reach_stored().await,
            (Some(url), Some(key)) => {
                let url = url.trim().trim_end_matches('/');
                if let Some(error) = url_field::check("url", url, Some("api_key")) {
                    return Err(refuse(format!("url: {}", error.message)));
                }
                Some(self.0.reach(url, &key).await)
            }
            // The stored key goes to the stored address alone.
            _ => return Err(refuse("give `url` and `api_key` together".to_owned())),
        };
        Ok(ProwlarrTestOutput { prowlarr })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AT: &str = "http://127.0.0.1:9696";

    fn indexers(list: Value) -> Vec<Listed> {
        serde_json::from_value(list).unwrap()
    }

    fn indexer(id: u32, name: &str) -> Value {
        json!({"id": id, "name": name, "enable": true, "protocol": "torrent", "supportsRss": true,
            "capabilities": {
                "categories": [{"id": 2000, "subCategories": [{"id": 2040}]}, {"id": 5000}],
                "movieSearchParams": ["q", "imdbId"], "tvSearchParams": ["q", "season", "ep"]}})
    }

    fn with(mut indexer: Value, key: &str, value: Value) -> Value {
        indexer[key] = value;
        indexer
    }

    fn id(id: &str) -> ConfigItemId {
        ConfigItemId::try_new(id).unwrap()
    }

    /// `held` once `plan` was saved.
    fn saved(plan: Plan, mut held: Held) -> Held {
        for change in plan.changes {
            match change.item {
                Some(item) => held.insert(change.id, Some(item)),
                None => held.remove(&change.id),
            };
        }
        held
    }

    fn follow(at: &str, list: Value, held: Held) -> Held {
        saved(plan(at, &indexers(list), &held), held)
    }

    fn ids(held: &Held) -> Vec<&str> {
        held.keys().map(ConfigItemId::as_str).collect()
    }

    fn at<'a>(held: &'a Held, tracker: &str, key: &str) -> &'a Value {
        &held[&id(tracker)].as_ref().unwrap()[key]
    }

    /// A Tracker that would not load refuses the whole save.
    #[test]
    fn each_indexer_becomes_a_tracker_that_loads() {
        let names = ["Harbor", "Harbor", "New", "  Two\nlines ", "日本", ""];
        let list = (1..).zip(names).map(|(n, name)| indexer(n, name)).collect();
        let held = follow(AT, list, Held::new());
        assert_eq!(
            ids(&held),
            [
                "harbor",
                "harbor-2",
                "new-2",
                "prowlarr-5",
                "prowlarr-6",
                "two-lines"
            ]
        );
        for item in held.values().flatten() {
            let tracker: Tracker = serde_json::from_value(item.clone()).unwrap();
            assert_eq!(tracker.validate(), [], "{item}");
        }
        assert_eq!(at(&held, "harbor-2", "url"), &json!(format!("{AT}/2/")));
        assert_eq!(at(&held, "two-lines", "name"), "Two lines");
        assert_eq!(at(&held, "harbor-2", "api_key"), "tracker.harbor-2.api_key");
    }

    #[test]
    fn an_enabled_indexer_with_no_torrents_or_no_films_and_shows_says_why_it_is_left_out() {
        let base = || indexer(1, "Harbor");
        let categories = |list: Value| with(base(), "capabilities", json!({"categories": list}));
        let films = json!([{"kind": "film"}]);
        let shows = json!([{"kind": "show"}]);
        let usenet = with(base(), "protocol", json!("usenet"));
        for (case, indexer, search_for, why) in [
            ("both", base(), Some(Value::Null), None),
            ("disabled", with(base(), "enable", json!(false)), None, None),
            (
                "disabled usenet",
                with(usenet.clone(), "enable", json!(false)),
                None,
                None,
            ),
            ("usenet", usenet, None, Some(SiteLeftOut::Usenet)),
            (
                "films",
                categories(json!([{"id": 2000}])),
                Some(films),
                None,
            ),
            (
                "shows, by a category inside",
                categories(json!([{"id": 100_001, "subCategories": [{"id": 5070}]}])),
                Some(shows),
                None,
            ),
            (
                "music",
                categories(json!([{"id": 3000}])),
                None,
                Some(SiteLeftOut::Categories),
            ),
            ("says none", categories(json!([])), Some(Value::Null), None),
            (
                "says nothing",
                with(base(), "capabilities", Value::Null),
                Some(Value::Null),
                None,
            ),
        ] {
            let left = plan(AT, &indexers(json!([indexer])), &Held::new()).left_out;
            let left: Vec<_> = left
                .into_values()
                .map(|one| (one.name, one.left_out))
                .collect();
            let said: Vec<_> = why
                .into_iter()
                .map(|why| ("Harbor".to_owned(), why))
                .collect();
            assert_eq!(left, said, "{case}");
            let held = follow(AT, json!([indexer]), Held::new());
            let found = held.values().flatten().next();
            assert_eq!(
                found.map(|item| item["search_for"].clone()),
                search_for,
                "{case}"
            );
        }
    }

    #[test]
    fn it_is_searched_by_what_it_can_be_searched_by() {
        for (films, shows, by) in [
            (
                json!(["q", "tmdbId", "imdbId"]),
                json!(["q", "tvdbId"]),
                ["IMDb id", "TVDB id"],
            ),
            (json!(["q", "tmdbId"]), json!(["q"]), ["TMDB id", "Name"]),
            (json!(["q"]), json!([]), ["Name", "Name"]),
        ] {
            let can = json!({"movieSearchParams": films, "tvSearchParams": shows});
            let listed = indexers(json!([with(indexer(1, "Harbor"), "capabilities", can)]));
            let variables = listed[0].variables();
            assert_eq!(
                [&variables["film_by"], &variables["show_by"]],
                by,
                "{films} {shows}"
            );
        }
    }

    /// What the person set stays through every refresh, and a second one writes nothing.
    #[test]
    fn a_refresh_keeps_what_the_person_set() {
        let mut held = follow(AT, json!([indexer(1, "Harbor")]), Held::new());
        let item = held.get_mut(&id("harbor")).unwrap().as_mut().unwrap();
        for (key, value) in [
            ("enabled", json!(false)),
            ("film_points", json!(40)),
            ("remove_seeded", json!({"enabled": true, "ratio": 2})),
        ] {
            item[key] = value;
        }
        let again = plan(AT, &indexers(json!([indexer(1, "Harbor")])), &held);
        assert!(again.changes.is_empty());
        assert_eq!(again.ids, [id("harbor")]);

        let only_shows = json!({"categories": [{"id": 5000}], "tvSearchParams": ["tvdbId"]});
        let renamed = with(indexer(1, "Lantern"), "capabilities", only_shows);
        let held = follow(AT, json!([renamed]), held);
        assert_eq!(ids(&held), ["harbor"]);
        assert_eq!(at(&held, "harbor", "name"), "Lantern");
        assert_eq!(at(&held, "harbor", "variables")["show_by"], "TVDB id");
        assert_eq!(at(&held, "harbor", "enabled"), false);
        assert_eq!(at(&held, "harbor", "film_points"), 40);
        assert_eq!(at(&held, "harbor", "remove_seeded")["ratio"], 2);
        assert_eq!(at(&held, "harbor", "search_for"), &Value::Null);
    }

    #[test]
    fn one_gone_from_prowlarr_goes_and_no_other_tracker_does() {
        let own = json!({"adapter": "torznab", "url": "https://tracker.example/"});
        let broken = (id("broken"), None);
        let held = Held::from([(id("own"), Some(own)), broken]);
        let held = follow(
            AT,
            json!([indexer(1, "Harbor"), indexer(2, "Lantern")]),
            held,
        );
        assert_eq!(ids(&held), ["broken", "harbor", "lantern", "own"]);
        let off = with(indexer(1, "Harbor"), "enable", json!(false));
        let held = follow(AT, json!([off, indexer(2, "Lantern")]), held);
        assert_eq!(ids(&held), ["broken", "lantern", "own"]);
        // No Prowlarr connected any more.
        assert_eq!(ids(&follow("", json!([]), held)), ["broken", "own"]);
    }

    /// A Tracker's id holds its history, so it must stay the same site's.
    #[test]
    fn an_id_stays_with_its_site() {
        let held = || follow(AT, json!([indexer(1, "Harbor")]), Held::new());
        let moved = "http://127.0.0.2:9696";
        for (case, at, list, expected) in [
            (
                "added again under a new number",
                AT,
                json!([indexer(7, "Harbor")]),
                vec!["harbor"],
            ),
            (
                "the same Prowlarr moved",
                moved,
                json!([indexer(1, "Harbor")]),
                vec!["harbor"],
            ),
            (
                "another Prowlarr",
                moved,
                json!([indexer(1, "Lantern")]),
                vec!["lantern"],
            ),
            (
                "another Prowlarr, its numbers swapped",
                moved,
                json!([indexer(1, "Lantern"), indexer(2, "Harbor")]),
                vec!["harbor", "lantern"],
            ),
        ] {
            let after = follow(at, list, held());
            assert_eq!(ids(&after), expected, "{case}");
            assert_eq!(
                after
                    .get(&id("harbor"))
                    .is_some_and(|item| { item.as_ref().unwrap()["name"] == "Harbor" }),
                expected.contains(&"harbor"),
                "{case}"
            );
        }
    }

    /// Set up by hand before the connection, it would be searched twice.
    #[test]
    fn a_tracker_already_on_the_indexers_address_becomes_it() {
        let by_hand = json!({"adapter": "torznab", "url": format!("{AT}/1"), "film_points": 5});
        let held = Held::from([(id("mine"), Some(by_hand))]);
        let held = follow(AT, json!([indexer(1, "Harbor")]), held);
        assert_eq!(ids(&held), ["mine"]);
        assert_eq!(at(&held, "mine", "prowlarr"), 1);
        assert_eq!(at(&held, "mine", "film_points"), 5);
    }
}
