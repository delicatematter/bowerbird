//! A person's Prowlarr as a source of Trackers: each torrent indexer enabled there is a
//! Tracker here, on the Torznab Adapter (docs/architecture/indexers.md).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use bowerbird_core::id::{ConfigItemId, IndexerId};
use bowerbird_core::store::{Store, StoreError, record};
use bowerbird_core::words::UNAUTHORIZED;
use bowerbird_core::{
    CallContext, Caller, ConfigKind, ErrorKind, Kind, Operation, OperationError, PlacementRule,
    Reached, Registry, RegistryError, ToolClass, ValidationError, text_enum, url_field,
};
use bowerbird_http::{
    HttpClient, HttpError, MAX_LIST_BYTES, RateLimit, RateLimitKey, read_body, refuses_the_key,
};
use bowerbird_secrets::{Plaintext, SecretName, SecretUse, Secrets};
use bowerbird_settings::config::{Change, Config, InProwlarr, SecretSource, SiteKeys};
use bowerbird_settings::{Live, Need, SettingsSection};
use reqwest::Method;
use rusqlite::Connection;
use schemars::JsonSchema;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::Tracker;
use crate::direct_site::{self, DirectSite, KeptSite, NamedDirectSite, OtherSite, Reported};
use crate::same_site::{FEED_NAME, Site, read_by};

const NAME: &str = "Prowlarr";
const LIMIT_KEY: RateLimitKey = RateLimitKey::Import(NAME);
/// One call an hour is its own; the rest is a person pressing Test.
const RATE_LIMIT: RateLimit = RateLimit::per_minute(60, 20);
const ADAPTER: &str = "torznab";
/// Added to the number a site gives a category of its own.
const OWN_CATEGORIES: i64 = 100_000;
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
        let held = held(&self.config).await?;
        let own = self.own(&held, &BTreeMap::new()).await?;
        let Plan {
            changes,
            ids,
            left_out,
            direct,
            refreshed,
            ..
        } = plan(url, &listed, &held, &own);
        let secrets = ids.iter().filter_map(|id| {
            let name = SecretName::try_new(own_secret(id)).ok()?;
            Some((name, key.clone()?))
        });
        let secrets = secrets.collect();
        // First: a page reads both again once the Trackers are saved.
        (self.store)
            .call(move |connection| {
                keep_left_out(connection, &left_out)?;
                direct_site::keep(connection, &direct)
            })
            .await?;
        self.config.save_own(changes, secrets, by).await?;
        Ok(refreshed)
    }

    /// `typed`: secrets not saved yet.
    async fn own(
        &self,
        held: &Held,
        typed: &BTreeMap<SecretName, Plaintext>,
    ) -> Result<Vec<Own>, StoreError> {
        let kept = direct_site::kept(&self.store).await?;
        let secret = |name: &SecretName| typed.get(name).cloned();
        Ok(own(held, &kept, |name| {
            secret(name).or_else(|| self.secrets.peek(name))
        }))
    }

    /// For the `secrets` of settings_save and indexer_test.
    pub fn secret_source(&self) -> SecretSource {
        let prowlarr = self.clone();
        Arc::new(move |caller, site| {
            let prowlarr = prowlarr.clone();
            Box::pin(async move { prowlarr.keys_of(&caller, site).await })
        })
    }

    async fn keys_of(&self, caller: &Caller, site: InProwlarr) -> Result<SiteKeys, OperationError> {
        let refuse = |why: &str| OperationError::new(ErrorKind::InvalidInput, why);
        let settings = self.settings.get();
        let (url, key) = match (site.url, site.api_key) {
            (Some(url), Some(key)) => (given_url(&url).map_err(|why| refuse(&why))?, key),
            // Else a Token could have a key it never saw sent to an address of its choice.
            (None, None) if matches!(caller, Caller::Token { .. }) => {
                let why = "only a person takes a key from Prowlarr: give its value";
                return Err(refuse(why));
            }
            (None, None) => {
                let stored = settings.given();
                let read = stored.and_then(|(url, name)| Some((url.to_owned(), self.key(name)?)));
                read.ok_or_else(|| refuse("no Prowlarr is connected: type the key"))?
            }
            _ => return Err(refuse(TOGETHER)),
        };
        let listed = self.get::<Vec<Listed>>(&url, &key, "/api/v1/indexer").await;
        // By itself it would read as the site's.
        let listed = listed.map_err(|failed| {
            let mut told = failed.told();
            if !told.message.starts_with(NAME) {
                told.message = format!("{NAME}: {}", told.message);
            }
            told
        })?;
        let site = listed.iter().find(|listed| listed.id == site.prowlarr);
        Ok(site.map(|site| site.reported.keys()).unwrap_or_default())
    }

    /// For a Test of the stored connection; `None` with none stored.
    async fn test_stored(
        &self,
        unsaved: &Unsaved,
    ) -> Result<Option<ProwlarrTestOutput>, OperationError> {
        let settings = self.settings.get();
        // Only a hand edit leaves the Secret unset (a save refuses it): nothing to ask with.
        let stored = settings.given();
        let Some((url, key)) = stored.and_then(|(url, name)| Some((url, self.key(name)?))) else {
            return Ok(None);
        };
        Ok(Some(self.test(url, &key, unsaved).await?))
    }

    /// Whether it answers, and each site a reading with `unsaved` saved would add.
    async fn test(
        &self,
        url: &str,
        key: &Plaintext,
        unsaved: &Unsaved,
    ) -> Result<ProwlarrTestOutput, OperationError> {
        let reached = self.reach(url, key).await;
        let mut output = ProwlarrTestOutput {
            prowlarr: Some(reached),
            direct: Vec::new(),
            others: Vec::new(),
        };
        if reached != Reached::Ready {
            return Ok(output);
        }
        let listed = self.get::<Vec<Listed>>(url, key, "/api/v1/indexer").await;
        let listed = match listed {
            Ok(listed) => listed,
            // The sync says what is wrong with it.
            Err(failed) => {
                output.prowlarr = Some(match failed {
                    Failed::Refused => Reached::Refused,
                    Failed::Unreadable | Failed::Http(_) => Reached::Down,
                });
                return Ok(output);
            }
        };
        let mut held = held(&self.config).await?;
        for (item, n) in unsaved.trackers.iter().zip(1..) {
            let mut id = format!("unsaved-{n}");
            while held.keys().any(|held| held.as_str() == id) {
                id.push('-');
            }
            held.extend(
                ConfigItemId::try_new(id)
                    .ok()
                    .map(|id| (id, Some(item.clone()))),
            );
        }
        let own = self.own(&held, &unsaved.secrets).await?;
        let mut plan = plan(url, &listed, &held, &own);
        for site in &listed {
            let left_out = plan.left_out.get(&site.id).map(|site| site.left_out);
            let added = plan.added.contains(&site.id);
            match site.direct().filter(|_| added) {
                Some(direct) => output.direct.push(NamedDirectSite {
                    prowlarr: site.id,
                    name: site.name(),
                    search_for: site.search_for(),
                    direct,
                }),
                None if added || left_out.is_some() => output.others.push(OtherSite {
                    name: site.name(),
                    url: site.reported.root(),
                    left_out,
                    tracker: plan.left_out.remove(&site.id).and_then(|site| site.tracker),
                }),
                None => {}
            }
        }
        Ok(output)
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
        /// A tracker on a host above or below its own reads it.
        Tracker = "tracker",
    }
}

/// A site switched on in Prowlarr that is no tracker here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct SiteNotUsed {
    pub name: String,
    pub left_out: SiteLeftOut,
    /// The name of the tracker that reads it, for `tracker`. Absent where no adapter is known for
    /// the site: which one it is cannot be told until the next reading of Prowlarr.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tracker: Option<String>,
}

/// It as stored. Which tracker reads it is worked out when it is listed.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct KeptLeftOut {
    name: String,
    left_out: SiteLeftOut,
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
        let kept = KeptLeftOut {
            name: site.name.clone(),
            left_out: site.left_out,
        };
        record::put(&transaction, LEFT_OUT, "site", &number.to_string(), &kept)?;
    }
    Ok(transaction.commit()?)
}

/// Those the last refresh that got a full list left out, by their number.
type LeftOut = BTreeMap<u32, KeptLeftOut>;

fn kept_left_out(connection: &Connection) -> Result<LeftOut, StoreError> {
    let mut statement = connection.prepare(&format!("SELECT site, body FROM {LEFT_OUT}"))?;
    let mut rows = statement.query([])?;
    let mut sites = LeftOut::new();
    while let Some(row) = rows.next()? {
        let (site, body): (String, String) = (row.get(0)?, row.get(1)?);
        let read = record::decode_listed(LEFT_OUT, &site, &body);
        sites.extend(site.parse().ok().zip(read));
    }
    Ok(sites)
}

/// Those left out, by name, each with the one of `trackers` that reads it now.
pub(crate) async fn left_out(
    store: &Store,
    kept: &BTreeMap<u32, KeptSite>,
    trackers: &BTreeMap<IndexerId, Tracker>,
    name: impl Fn(&IndexerId, &Tracker) -> String,
) -> Result<Vec<SiteNotUsed>, StoreError> {
    let sites = store.call(|connection| kept_left_out(connection)).await?;
    let held = |(id, tracker): (&IndexerId, &Tracker)| {
        let mut item = serde_json::to_value(tracker).ok()?;
        item["name"] = json!(name(id, tracker));
        Some((ConfigItemId::try_new(id.as_str()).ok()?, Some(item)))
    };
    let held = trackers.iter().filter_map(held).collect();
    Ok(still_left_out(sites, kept, &held))
}

fn still_left_out(
    left_out: LeftOut,
    kept: &BTreeMap<u32, KeptSite>,
    held: &Held,
) -> Vec<SiteNotUsed> {
    let own = own(held, kept, |_| None);
    let of = |(number, site): (&u32, &KeptSite)| {
        let name = left_out.get(number).map(|site| site.name.as_str());
        let mut site = site.site(name.unwrap_or_default());
        site.number = Some(*number);
        site
    };
    let sites: Vec<Site> = kept.iter().map(of).collect();
    let trackers: Vec<&Site> = own.iter().map(|(_, site)| site).collect();
    let read = read_by(&sites, &trackers);
    let read: BTreeMap<u32, _> = (kept.keys().copied()).zip(sites.iter().zip(read)).collect();
    let mut left: Vec<SiteNotUsed> = (left_out.into_iter())
        .filter_map(|(number, KeptLeftOut { name, left_out })| {
            let mut tracker = None;
            if left_out == SiteLeftOut::Tracker
                && let Some((site, by)) = read.get(&number)
            {
                match by.and_then(|at| own.get(at)) {
                    // One at its own host stands in the same list.
                    Some((_, by)) if !site.is_beside(by) => return None,
                    Some((id, _)) => tracker = name_of(held, id),
                    // Only one of its addresses is kept, and its tracker may be at another.
                    None if held.contains_key(&kept.get(&number)?.tracker) => {}
                    None => return None,
                }
            }
            Some(SiteNotUsed {
                name,
                left_out,
                tracker,
            })
        })
        .collect();
    left.sort_by(|a, b| a.name.cmp(&b.name));
    left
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
    #[serde(flatten)]
    reported: Reported,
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
    name: Option<String>,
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

    /// Empty for both.
    fn search_for(&self) -> Vec<PlacementRule> {
        match self.kinds()[..] {
            [kind] => vec![PlacementRule {
                kind,
                tags: Vec::new(),
            }],
            _ => Vec::new(),
        }
    }

    /// How it is read without Prowlarr; `None` where no shipped Adapter is known to do it.
    fn direct(&self) -> Option<DirectSite> {
        let can = self.capabilities.as_ref();
        let own: Vec<(i64, &str)> = (can.and_then(|can| can.categories.as_ref()))
            .into_iter()
            .flatten()
            .filter(|category| category.id > OWN_CATEGORIES)
            .filter_map(|category| Some((category.id - OWN_CATEGORIES, category.name.as_deref()?)))
            .collect();
        self.reported.direct(&own)
    }

    fn site(&self) -> Site {
        let on = self.enable && self.left_out().is_none();
        self.reported.site(self.name(), self.id, on)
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

/// The name of the Tracker `id`; `None` for one saved without.
fn name_of(held: &Held, id: &ConfigItemId) -> Option<String> {
    let name = held.get(id)?.as_ref()?.get("name")?.as_str()?;
    (!name.is_empty()).then(|| name.to_owned())
}

async fn held(config: &Config) -> Result<Held, OperationError> {
    let config = config.clone();
    let kinds = bowerbird_core::blocking(move || config.list(Some(Tracker::KEY))).await??;
    let items = kinds.into_iter().flat_map(|kind| kind.items);
    Ok(items.map(|item| (item.id, item.item)).collect())
}

/// Trackers about to be saved.
#[derive(Default)]
struct Unsaved {
    trackers: Vec<Value>,
    secrets: BTreeMap<SecretName, Plaintext>,
}

/// A Tracker that reads its site without Prowlarr, and that site.
type Own = (ConfigItemId, Site);

/// Those of `held`. `kept`: what each site was at the last refresh, by its number.
fn own(
    held: &Held,
    kept: &BTreeMap<u32, KeptSite>,
    secret: impl Fn(&SecretName) -> Option<Plaintext>,
) -> Vec<Own> {
    let of = |(id, item): (&ConfigItemId, &Option<Value>)| {
        let item = item.as_ref().filter(|item| number(item).is_none())?;
        let was = kept.iter().find(|(_, site)| site.tracker == *id);
        let mut site = Site::of_tracker(item, &secret);
        site.number = was.map(|(number, _)| *number);
        Some((id.clone(), site))
    };
    held.iter().filter_map(of).collect()
}

/// What each Tracker here reads. One that comes through Prowlarr also reads the site itself.
pub async fn read_here(store: &Store, config: &Config) -> Result<Vec<Site>, OperationError> {
    let held = held(config).await?;
    let kept = direct_site::kept(store).await?;
    let through = kept.values().filter_map(|site| {
        let item = held.get(&site.tracker)?.as_ref()?;
        number(item)?;
        let name = item.get("name").and_then(Value::as_str);
        Some(site.site(name.unwrap_or_default()))
    });
    let items = held.values().flatten();
    Ok(items
        .map(|item| Site::of_tracker(item, |_| None))
        .chain(through)
        .collect())
}

struct Plan {
    changes: Vec<Change>,
    /// Those reached through Prowlarr after it.
    ids: Vec<ConfigItemId>,
    /// The sites that become new Trackers, by number.
    added: BTreeSet<u32>,
    /// By its number; none that is switched off there.
    left_out: BTreeMap<u32, SiteNotUsed>,
    /// By its number, each that can be read without Prowlarr and has a Tracker.
    direct: BTreeMap<u32, KeptSite>,
    refreshed: Refreshed,
}

/// The changes that make the Trackers follow `listed`, the indexers of the Prowlarr at `url`.
/// Its name, address, key and how it is searched are Prowlarr's; every other field stays as
/// the person left it.
fn plan(url: &str, listed: &[Listed], held: &Held, own: &[Own]) -> Plan {
    let mut changes = Vec::new();
    let mut ids = Vec::new();
    let mut added = BTreeSet::new();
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
                        tracker: None,
                    },
                );
            }
        }
    }
    let mut found = matched(url, &usable, held);
    let sites: Vec<Site> = listed.iter().map(Listed::site).collect();
    let trackers: Vec<&Site> = own.iter().map(|(_, site)| site).collect();
    let read = read_by(&sites, &trackers);
    for ((indexer, site), at) in listed.iter().zip(&sites).zip(&read) {
        let Some((id, tracker)) = at.and_then(|at| own.get(at)) else {
            continue;
        };
        // One at its own host stands in the same list.
        if site.on && site.is_beside(tracker) && !found.contains_key(&indexer.id) {
            let site = SiteNotUsed {
                name: indexer.name(),
                left_out: SiteLeftOut::Tracker,
                tracker: name_of(held, id),
            };
            left_out.insert(indexer.id, site);
        }
    }
    let own: BTreeMap<u32, &ConfigItemId> = (listed.iter().zip(read))
        .filter_map(|(indexer, at)| Some((indexer.id, &own.get(at?)?.0)))
        .collect();
    for indexer in listed.iter().filter(|indexer| indexer.reported.is_feed()) {
        let id = own.get(&indexer.id);
        let Some((id, Some(was))) = id.and_then(|id| held.get_key_value(*id)) else {
            continue;
        };
        // It outlasts the connection, and a new name on either side.
        let name = json!(indexer.name());
        if was.get(FEED_NAME) != Some(&name) {
            let mut item = was.clone();
            item[FEED_NAME] = name;
            changes.push(change(id.clone(), Some(item), Some(was.clone())));
        }
    }
    // One a person imported, or set up by hand, would be searched twice.
    usable.retain(|indexer| found.contains_key(&indexer.id) || !own.contains_key(&indexer.id));
    let mut trackers: BTreeMap<u32, ConfigItemId> = (own.into_iter())
        .map(|(number, id)| (number, id.clone()))
        .collect();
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
            added.insert(indexer.id);
        } else if before.as_ref() != Some(&item) {
            refreshed.changed += 1;
        }
        if before.as_ref() != Some(&item) {
            changes.push(change(id.clone(), Some(item), before));
        }
        trackers.entry(indexer.id).or_insert_with(|| id.clone());
        ids.push(id);
    }
    let direct = (listed.iter())
        .filter_map(|indexer| {
            let tracker = trackers.remove(&indexer.id)?;
            let direct = indexer.direct()?;
            Some((indexer.id, KeptSite { tracker, direct }))
        })
        .collect();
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
        added,
        left_out,
        direct,
        refreshed,
    }
}

/// Whether a Tracker's item is an indexer.
type Rule<'a> = &'a dyn Fn(&ConfigItemId, &Value, &Listed) -> bool;

/// The Tracker each of `indexers` is by the first rule that finds it one, by its number. A
/// Tracker is one indexer at most.
fn paired<'a>(
    indexers: &[&Listed],
    held: &'a Held,
    rules: &[Rule<'_>],
) -> BTreeMap<u32, &'a ConfigItemId> {
    let mut found: BTreeMap<u32, &ConfigItemId> = BTreeMap::new();
    let mut used = BTreeSet::new();
    for rule in rules {
        for indexer in indexers {
            if found.contains_key(&indexer.id) {
                continue;
            }
            let is = held.iter().find(|(id, item)| {
                !used.contains(id) && item.as_ref().is_some_and(|item| rule(id, item, indexer))
            });
            if let Some((id, _)) = is {
                used.insert(id);
                found.insert(indexer.id, id);
            }
        }
    }
    found
}

fn same_name(item: &Value, indexer: &Listed) -> bool {
    item.get("name").and_then(Value::as_str) == Some(indexer.name().as_str())
}

/// The Tracker each indexer already is, by its number. First by number, unless the address
/// changed and so did the name: that is another Prowlarr's. Then by name, for one removed
/// there and added again. One set up by hand on the same address counts too.
fn matched<'a>(url: &str, usable: &[&Listed], held: &'a Held) -> BTreeMap<u32, &'a ConfigItemId> {
    let same_address = |item: &Value, indexer: &Listed| {
        let at = item.get("url").and_then(Value::as_str).unwrap_or_default();
        at.trim_end_matches('/') == address(url, indexer).trim_end_matches('/')
    };
    let by_number = |_: &ConfigItemId, item: &Value, indexer: &Listed| {
        let torznab = item.get("adapter").and_then(Value::as_str) == Some(ADAPTER);
        match number(item) {
            Some(number) => {
                number == u64::from(indexer.id)
                    && (same_address(item, indexer) || same_name(item, indexer))
            }
            None => torznab && same_address(item, indexer),
        }
    };
    let by_name = |_: &ConfigItemId, item: &Value, indexer: &Listed| {
        number(item).is_some() && same_name(item, indexer)
    };
    paired(usable, held, &[&by_number, &by_name])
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
    let search_for = indexer.search_for();
    if !search_for.is_empty() {
        item.insert("search_for".to_owned(), json!(search_for));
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
    /// In place of the stored one.
    #[serde(default)]
    #[schemars(example = "http://127.0.0.1:9696")]
    pub url: Option<String>,
    /// For `url`.
    #[serde(default)]
    pub api_key: Option<Plaintext>,
    /// Unsaved, counted as saved.
    #[serde(default)]
    pub trackers: Vec<Value>,
    /// Of `trackers`.
    #[serde(default)]
    pub secrets: BTreeMap<SecretName, Plaintext>,
}

#[derive(Debug, Default, Serialize, JsonSchema)]
pub struct ProwlarrTestOutput {
    /// Null for none stored, or one whose key secret is unset.
    pub prowlarr: Option<Reached>,
    /// The sites it would add as trackers that one can also read without it. Empty unless `ready`.
    pub direct: Vec<NamedDirectSite>,
    /// The others it would add, and those it leaves out.
    pub others: Vec<OtherSite>,
}

const TOGETHER: &str = "give `url` and `api_key` together";

/// The address of a Prowlarr a call gives, with no `/` at its end.
fn given_url(url: &str) -> Result<String, String> {
    let url = url.trim().trim_end_matches('/');
    match url_field::check("url", url, Some("api_key")) {
        Some(error) => Err(format!("url: {}", error.message)),
        None => Ok(url.to_owned()),
    }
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
        let unsaved = Unsaved {
            trackers: given.trackers,
            secrets: given.secrets,
        };
        let prowlarr = match (given.url, given.api_key) {
            (None, None) => self.0.test_stored(&unsaved).await?,
            (Some(url), Some(key)) => {
                let url = given_url(&url).map_err(refuse)?;
                Some(self.0.test(&url, &key, &unsaved).await?)
            }
            // The stored key goes to the stored address alone.
            _ => return Err(refuse(TOGETHER.to_owned())),
        };
        Ok(prowlarr.unwrap_or_default())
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
        saved(planned(at, list, &held), held)
    }

    fn planned(at: &str, list: Value, held: &Held) -> Plan {
        let own = own(held, &BTreeMap::new(), |_| None);
        plan(at, &indexers(list), held, &own)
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
            let left = planned(AT, json!([indexer]), &Held::new()).left_out;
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
        let again = planned(AT, json!([indexer(1, "Harbor")]), &held);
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

    /// Imported from Prowlarr, a site stays one Tracker; Prowlarr's comes back once that goes.
    #[test]
    fn a_site_read_directly_is_not_brought_in_again() {
        let list = || {
            let harbor = with(
                indexer(1, "Harbor"),
                "indexerUrls",
                json!(["https://harbor.example/"]),
            );
            json!([harbor, indexer(2, "Lantern")])
        };
        let mut held = follow(AT, list(), Held::new());
        let item = held.get_mut(&id("harbor")).unwrap().as_mut().unwrap();
        *item = json!({"adapter": "unit3d", "name": "Harbor", "url": "https://harbor.example/"});
        let direct = item.clone();
        let mut held = follow(AT, list(), held);
        assert_eq!(ids(&held), ["harbor", "lantern"]);
        assert_eq!(held[&id("harbor")], Some(direct));
        held.remove(&id("harbor"));
        let held = follow(AT, list(), held);
        assert_eq!(at(&held, "harbor", "prowlarr"), 1);

        // One with a Tracker each way before keeps both.
        let own = json!({"adapter": "unit3d", "url": "https://harbor.example/"});
        let mut both = held;
        both.insert(id("mine"), Some(own));
        assert_eq!(
            ids(&follow(AT, list(), both)),
            ["harbor", "lantern", "mine"]
        );
    }

    /// Else one feed would be two Trackers after a rename, or two feeds one.
    #[test]
    fn a_feed_stays_one_tracker_under_any_name() {
        let feed = |number, name: &str, rest: &str| {
            let one = indexer(number, name);
            let one = with(one, "implementation", json!("TorrentRssIndexer"));
            let url = format!("https://buoy.example/rss?{rest}");
            with(one, "fields", json!([{"name": "baseUrl", "value": url}]))
        };
        let both = || json!([feed(3, "Films", "films"), feed(4, "Shows", "shows")]);
        let renamed = || json!([feed(3, "Cinema", "films"), feed(4, "Shows", "shows")]);
        let gone = || json!([]);
        let again = || json!([feed(5, "Cinema", "films"), feed(6, "Shows", "shows")]);
        // `moved`: Move to Bowerbird made it of Films. `rest`: what the person typed.
        for (case, name, moved, rest, expected) in [
            ("moved", "Films", true, "new", &["mine", "shows"][..]),
            ("moved, renamed", "Mine", true, "new", &["mine", "shows"]),
            (
                "moved, named as the other",
                "Shows",
                true,
                "new",
                &["mine", "shows"],
            ),
            (
                "by hand at its address",
                "Mine",
                false,
                "rss?films",
                &["mine", "shows"],
            ),
            (
                "that and named as the other",
                "Shows",
                false,
                "rss?films",
                &["mine", "shows"],
            ),
            (
                "by hand under its name",
                "Films",
                false,
                "new",
                &["mine", "shows"],
            ),
            (
                "another feed of the site",
                "Mine",
                false,
                "new",
                &["films", "mine", "shows"],
            ),
        ] {
            let mut item = json!({"adapter": "rss", "name": name, "url": "https://buoy.example/",
                "feed": "tracker.mine.feed"});
            if moved {
                item["prowlarr_feed"] = json!("Films");
            }
            let mut held = Held::from([(id("mine"), Some(item))]);
            // Each refresh starts from what the last one kept.
            let mut kept = BTreeMap::new();
            for (step, list) in [both(), both(), renamed(), gone(), again()]
                .into_iter()
                .enumerate()
            {
                let expected: Vec<&str> = (expected.iter().copied())
                    .filter(|id| *id == "mine" || list != gone())
                    // One added again takes its new name.
                    .map(|id| {
                        if step == 4 && id == "films" {
                            "cinema"
                        } else {
                            id
                        }
                    })
                    .collect();
                let own = own(&held, &kept, |_| Some(Plaintext::new(rest.to_owned())));
                let next = plan(AT, &indexers(list), &held, &own);
                kept = next.direct.clone();
                held = saved(next, held);
                assert_eq!(
                    BTreeSet::from_iter(ids(&held)),
                    BTreeSet::from_iter(expected),
                    "{case}, {step}"
                );
                assert_eq!(at(&held, "mine", "name"), name, "{case}");
            }
        }

        // On another site now, it is another Tracker.
        let moved = json!({"adapter": "rss", "name": "Mine", "url": "https://quay.example/",
            "prowlarr_feed": "Films"});
        let held = Held::from([(id("mine"), Some(moved))]);
        assert_eq!(ids(&follow(AT, both(), held)), ["films", "mine", "shows"]);
    }

    /// Else a site is missing from every list with no word. `mine` reads it by its address, and
    /// is what each reading, and each list after it, starts from.
    #[test]
    fn a_site_read_from_another_host_is_left_out_with_that_trackers_name() {
        let site = |url: &str| {
            let one = with(indexer(1, "Harbor"), "indexerUrls", json!([url]));
            json!([with(one, "implementation", json!("Cardigann"))])
        };
        let known = || site("https://nexusphp.example/");
        let mine = |url: &str, name: &str| {
            let item = json!({"adapter": "own", "name": name, "url": url});
            Held::from([(id("mine"), Some(item))])
        };
        let above = || mine("https://api.nexusphp.example/", "Cedar");
        let itself = || mine("https://nexusphp.example/", "Cedar");
        let off = json!([with(known()[0].clone(), "enable", json!(false))]);
        let feed = {
            let at = json!([{"name": "baseUrl", "value": "https://nexusphp.example/rss?films"}]);
            let one = with(indexer(1, "Harbor"), "fields", at);
            json!([with(one, "implementation", json!("TorrentRssIndexer"))])
        };
        let mut by_feed = above();
        let item = by_feed.get_mut(&id("mine")).unwrap().as_mut().unwrap();
        item["adapter"] = json!("rss");
        item["prowlarr_feed"] = json!("Harbor");
        let mut both = follow(AT, known(), Held::new());
        both.extend(above());
        // The name said at the reading and in a later list; `None` for no line.
        type Said = Option<Option<&'static str>>;
        let cedar = Some(Some("Cedar"));
        let rows: [(&str, Value, Held, Held, Said, Said); 11] = [
            ("under it", known(), above(), above(), cedar, cedar),
            (
                "above it",
                site("https://www.nexusphp.example/"),
                mine("https://example/", "Cedar"),
                mine("https://example/", "Cedar"),
                cedar,
                cedar,
            ),
            ("a feed", feed, by_feed.clone(), by_feed, cedar, cedar),
            ("its own host", known(), itself(), itself(), None, None),
            ("off in Prowlarr", off, above(), above(), None, None),
            ("a tracker already", known(), both.clone(), both, None, None),
            (
                "renamed since",
                known(),
                above(),
                mine("https://api.nexusphp.example/", "Quay"),
                cedar,
                Some(Some("Quay")),
            ),
            ("deleted since", known(), above(), Held::new(), cedar, None),
            (
                "at the site's own host since",
                known(),
                above(),
                itself(),
                cedar,
                None,
            ),
            (
                "at a host that is not kept",
                known(),
                above(),
                mine("https://buoy.example/", "Cedar"),
                cedar,
                Some(None),
            ),
            (
                "no Adapter is known for it",
                site("https://lantern.example/"),
                mine("https://api.lantern.example/", "Cedar"),
                mine("https://api.lantern.example/", "Cedar"),
                cedar,
                Some(None),
            ),
        ];
        for (case, list, held, later, read, listed) in rows {
            let expected = |said: Said| -> Vec<SiteNotUsed> {
                let line = |tracker: Option<&str>| SiteNotUsed {
                    name: "Harbor".to_owned(),
                    left_out: SiteLeftOut::Tracker,
                    tracker: tracker.map(str::to_owned),
                };
                said.map(line).into_iter().collect()
            };
            let plan = planned(AT, list, &held);
            let kept = (plan.left_out.iter())
                .map(|(number, site)| {
                    let (name, left_out) = (site.name.clone(), site.left_out);
                    (*number, KeptLeftOut { name, left_out })
                })
                .collect();
            let left = still_left_out(kept, &plan.direct, &later);
            assert_eq!(left, expected(listed), "{case}, listed");
            let left: Vec<_> = plan.left_out.into_values().collect();
            assert_eq!(left, expected(read), "{case}, read");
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
