//! The download client and Trackers a Radarr and a Sonarr use, kept for setup's Download client
//! and Trackers steps to fill in, and the category each files its downloads under, whose folder
//! the Media paths of its root folders take. No password or key is read: both apps mask theirs.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use std::net::Ipv6Addr;

use bowerbird_core::id::AdapterId;
use bowerbird_core::plugin::DownloadClientKind;
use bowerbird_core::store::{StoreError, record};
use bowerbird_core::{known_site, text_enum, url_field};
use bowerbird_indexers::{Site, read_by};
use reqwest::Url;
use rusqlite::Connection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::import::import_source::ImportSource;

/// What Prowlarr adds to the name of each indexer it gives them.
const PROWLARRS: &str = "(Prowlarr)";
const RSS: &str = "rss";
const TORZNAB: &str = "torznab";
const LONGEST_NAME: usize = 100;

/// A download client or an indexer, as their API lists it.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", default)]
#[derive(Default)]
pub(crate) struct Listed {
    name: Option<String>,
    implementation: Option<String>,
    protocol: Option<String>,
    /// A download client's switch; an indexer has the three below.
    enable: bool,
    enable_rss: bool,
    enable_automatic_search: bool,
    enable_interactive_search: bool,
    /// They ask 1 first.
    priority: i64,
    fields: Vec<Field>,
}

#[derive(Deserialize)]
struct Field {
    name: Option<String>,
    value: Option<Value>,
}

impl Listed {
    fn is(&self, implementation: &str) -> bool {
        self.implementation.as_deref() == Some(implementation)
    }

    fn on(&self) -> bool {
        self.enable
            || self.enable_rss
            || self.enable_automatic_search
            || self.enable_interactive_search
    }

    fn value(&self, name: &str) -> Option<&Value> {
        let named = |field: &&Field| field.name.as_deref() == Some(name);
        self.fields.iter().find(named)?.value.as_ref()
    }

    /// Never a masked value.
    fn text(&self, name: &str) -> Option<&str> {
        let text = self.value(name)?.as_str()?.trim();
        text.contains(|c| c != '*').then_some(text)
    }

    /// `None` for a program Bowerbird has no client for.
    fn client(&self) -> Option<Client> {
        let (kind, folders): (_, &[&str]) = match self.implementation.as_deref()? {
            "QBittorrent" => (DownloadClientKind::Qbittorrent, &[]),
            // It has no categories: a folder, or else the name of one in its default folder.
            "Transmission" => (
                DownloadClientKind::Transmission,
                &["movieDirectory", "tvDirectory"],
            ),
            // Its label, or the folder named for what is finished, or for all.
            "Deluge" => (
                DownloadClientKind::Deluge,
                &["completedDirectory", "downloadDirectory"],
            ),
            // Its label, or the folder named: it files nothing by label itself.
            "RTorrent" => (
                DownloadClientKind::RTorrent,
                &["movieDirectory", "tvDirectory"],
            ),
            _ => return None,
        };
        let tls = self.value("useSsl").and_then(Value::as_bool) == Some(true);
        let scheme = if tls { "https" } else { "http" };
        let host = self.text("host")?;
        let host = match host.parse::<Ipv6Addr>() {
            Ok(address) => format!("[{address}]"),
            Err(_) => host.to_owned(),
        };
        let port = self.value("port")?.as_u64()?;
        let base = self.text("urlBase").unwrap_or_default().trim_matches('/');
        Some(Client {
            kind,
            url: address(&format!("{scheme}://{host}:{port}/{base}"))?,
            username: self.text("username").map(str::to_owned),
            category: (folders.iter())
                .chain(&["movieCategory", "tvCategory"])
                .find_map(|field| self.text(field))
                .map(str::to_owned),
        })
    }

    fn left_out(&self, why: IndexerLeftOut) -> LeftOut {
        LeftOut {
            name: self.short_name(),
            why,
        }
    }

    fn short_name(&self) -> String {
        let name = self.name.as_deref().unwrap_or_default();
        let words: Vec<&str> = name.split_whitespace().collect();
        words.join(" ").chars().take(LONGEST_NAME).collect()
    }

    /// Read by another Adapter than Torznab's.
    fn direct(&self) -> Option<Direct> {
        let url = self.text("baseUrl")?;
        // The rest of a feed's address may hold a key.
        let feed = || Some((AdapterId::new(RSS), known_site::root(url)?));
        let (adapter, url) = if self.is("TorrentRssIndexer") {
            feed()?
        } else {
            known_site::known(url)?
        };
        Some(Direct {
            name: self.short_name(),
            adapter,
            url: address(&url)?,
        })
    }

    fn tracker(&self) -> Result<Torznab, IndexerLeftOut> {
        if self.protocol.as_deref() == Some("usenet") {
            return Err(IndexerLeftOut::Usenet);
        }
        if !self.is("Torznab") {
            return Err(IndexerLeftOut::Kind);
        }
        let path = self.text("apiPath").unwrap_or("/api").trim_matches('/');
        // A key could stand there.
        if path.contains(['?', '#']) {
            return Err(IndexerLeftOut::Address);
        }
        let url = self.text("baseUrl").and_then(address);
        Ok(Torznab {
            name: self.short_name(),
            url: url.ok_or(IndexerLeftOut::Address)?,
            path: path.to_owned(),
            has_key: (self.value("apiKey").and_then(Value::as_str))
                .is_some_and(|key| !key.is_empty()),
        })
    }
}

/// `text` with no `/` at its end; none for one a setting would refuse.
fn address(text: &str) -> Option<String> {
    if url_field::check("url", text, None).is_some() {
        return None;
    }
    let url = Url::parse(text).ok()?;
    Some(url.as_str().trim_end_matches('/').to_owned())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Client {
    /// Each kept before there was a second was a qBittorrent.
    #[serde(default)]
    kind: DownloadClientKind,
    url: String,
    username: Option<String>,
    /// The category its downloads go in, or their folder at a client without categories. Never
    /// Bowerbird's own.
    #[serde(default)]
    category: Option<String>,
}

/// The category `source` files its downloads under in `kind`, where it has one.
pub fn category(
    connection: &Connection,
    source: ImportSource,
    kind: DownloadClientKind,
) -> Result<Option<String>, StoreError> {
    Ok(Offered::kept(connection, source)?.category(kind))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Torznab {
    name: String,
    url: String,
    path: String,
    has_key: bool,
}

impl Torznab {
    /// The Prowlarr it may be of, and its number there: Prowlarr serves each at `/<number>/api`.
    fn numbered(&self) -> Option<(&str, u32)> {
        let (prowlarr, number) = self.url.rsplit_once('/')?;
        let number = number.parse().ok()?;
        (self.path == "api").then_some((prowlarr, number))
    }
}

/// A site a Tracker reads through an Adapter other than Torznab's.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Direct {
    name: String,
    adapter: AdapterId,
    url: String,
}

text_enum! {
    /// Why an indexer is not offered.
    pub enum IndexerLeftOut ("reason an indexer is left out") {
        /// Bowerbird reads torrent sites alone.
        Usenet = "usenet",
        /// No shipped adapter is known to read it.
        Kind = "kind",
        /// Its address is none a tracker may have.
        Address = "address",
        /// It is switched off there.
        Off = "off",
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct LeftOut {
    name: String,
    why: IndexerLeftOut,
}

/// What one source uses, as stored.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Offered {
    client: Option<Client>,
    trackers: Vec<Torznab>,
    #[serde(default)]
    direct: Vec<Direct>,
    #[serde(default)]
    left_out: Vec<LeftOut>,
}

impl Offered {
    /// The first client Bowerbird can use, each indexer an Adapter can read, and why each other one
    /// is left out. A client switched off there is in none of them.
    pub fn of(clients: &[Listed], indexers: &[Listed]) -> Self {
        let mut clients: Vec<&Listed> = clients.iter().filter(|one| one.on()).collect();
        clients.sort_by_key(|one| one.priority);
        let mut trackers = Vec::new();
        let mut direct = Vec::new();
        let mut left_out = Vec::new();
        for one in indexers.iter().filter(|one| one.on()) {
            match one.tracker() {
                Ok(site) => trackers.push(site),
                Err(IndexerLeftOut::Usenet) => left_out.push(one.left_out(IndexerLeftOut::Usenet)),
                Err(why) => match one.direct() {
                    Some(site) => direct.push(site),
                    None => left_out.push(one.left_out(why)),
                },
            }
        }
        let off: Vec<&Listed> = indexers.iter().filter(|one| !one.on()).collect();
        let sites: Vec<Torznab> = indexers
            .iter()
            .filter_map(|one| one.tracker().ok())
            .collect();
        let urls = prowlarrs(sites.iter());
        // Prowlarr says itself whether a site of its own is on.
        let through = |one: &Listed| {
            one.short_name().ends_with(PROWLARRS)
                || (one.tracker().ok())
                    .is_some_and(|site| site.numbered().is_some_and(|(at, _)| urls.contains(&at)))
        };
        left_out.extend(
            (off.into_iter())
                .filter(|one| !through(one))
                .map(|one| one.left_out(IndexerLeftOut::Off)),
        );
        Self {
            client: clients.into_iter().find_map(Listed::client),
            trackers,
            direct,
            left_out,
        }
    }

    /// Another client's category says nothing of a folder in `kind`.
    fn category(self, kind: DownloadClientKind) -> Option<String> {
        let client = self.client.filter(|client| client.kind == kind)?;
        client.category
    }

    pub fn keep(&self, connection: &Connection, source: ImportSource) -> Result<(), StoreError> {
        record::put(
            connection,
            "import_offered",
            "source",
            source.as_str(),
            self,
        )
    }

    fn kept(connection: &Connection, source: ImportSource) -> Result<Self, StoreError> {
        Ok(
            record::get(connection, "import_offered", "source", source.as_str())?
                .unwrap_or_default(),
        )
    }
}

/// The download client and trackers Radarr and Sonarr use. Nothing is saved, and none of them
/// asked, until a person saves them. Their password and key fields are not here.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, JsonSchema)]
pub struct ImportOffers {
    /// Radarr's where the two differ.
    pub client: Option<ClientOffer>,
    /// The Prowlarr their indexers come through: once it is connected, each is a tracker.
    pub prowlarr: Option<ProwlarrOffer>,
    /// Their other Torznab indexers.
    pub trackers: Vec<TrackerOffer>,
    /// Those of their other indexers that an adapter can read, each but for its keys.
    pub direct: Vec<DirectOffer>,
    /// Those of their indexers that do not come in.
    pub left_out: Vec<IndexerNotOffered>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct ClientOffer {
    /// For `downloads.client`.
    pub kind: DownloadClientKind,
    /// For that client's `url`, as the source reaches it.
    pub url: String,
    pub username: Option<String>,
    pub from: BTreeSet<ImportSource>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct ProwlarrOffer {
    /// For `prowlarr.url`.
    pub url: String,
    pub from: BTreeSet<ImportSource>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct TrackerOffer {
    pub name: String,
    /// For a tracker on the `torznab` adapter, with `path` its variable of that name.
    pub url: String,
    pub path: String,
    /// The source has a key for it, which it never gives.
    pub has_key: bool,
    /// A tracker reads it already.
    pub here: bool,
    pub from: BTreeSet<ImportSource>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct DirectOffer {
    pub name: String,
    pub adapter: AdapterId,
    /// The site's own address.
    pub url: String,
    /// A tracker reads it already.
    pub here: bool,
    pub from: BTreeSet<ImportSource>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct IndexerNotOffered {
    pub name: String,
    pub left_out: IndexerLeftOut,
    pub from: BTreeSet<ImportSource>,
}

impl ImportOffers {
    pub(crate) fn kept(connection: &Connection) -> Result<Self, StoreError> {
        Ok(Self::of(
            &Offered::kept(connection, ImportSource::Radarr)?,
            &Offered::kept(connection, ImportSource::Sonarr)?,
        ))
    }

    /// Marks those that one of `trackers` reads.
    pub(crate) fn mark(&mut self, trackers: &[Site]) {
        let torznab = self.trackers.iter_mut().map(|one| {
            let item = json!({"adapter": TORZNAB, "name": one.name, "url": one.url,
                "variables": {"path": one.path}});
            (item, &mut one.here)
        });
        let direct = self.direct.iter_mut().map(|one| {
            let item = json!({"adapter": one.adapter, "name": one.name, "url": one.url});
            (item, &mut one.here)
        });
        let (sites, here): (Vec<Site>, Vec<&mut bool>) = (torznab.chain(direct))
            .map(|(item, here)| (Site::of_tracker(&item, |_| None), here))
            .unzip();
        let trackers: Vec<&Site> = trackers.iter().collect();
        for (at, here) in read_by(&sites, &trackers).into_iter().zip(here) {
            *here = at.is_some();
        }
    }

    fn of(radarr: &Offered, sonarr: &Offered) -> Self {
        let both = [
            (ImportSource::Radarr, radarr),
            (ImportSource::Sonarr, sonarr),
        ];
        let from = |uses: &dyn Fn(&Offered) -> bool| {
            let using = both.iter().filter(|(_, offered)| uses(offered));
            using.map(|(source, _)| *source).collect::<BTreeSet<_>>()
        };
        let client = both.iter().find_map(|(_, offered)| offered.client.as_ref());
        let client = client.map(|client| ClientOffer {
            kind: client.kind,
            url: client.url.clone(),
            username: client.username.clone(),
            from: from(&|offered| {
                (offered.client.as_ref()).is_some_and(|one| {
                    (one.kind, &one.url, &one.username)
                        == (client.kind, &client.url, &client.username)
                })
            }),
        });
        let urls = prowlarrs(both.iter().flat_map(|(_, offered)| &offered.trackers));
        let through = |site: &Torznab| site.numbered().is_some_and(|(at, _)| urls.contains(&at));
        let prowlarr = urls.first().map(|url| ProwlarrOffer {
            url: (*url).to_owned(),
            from: from(&|offered| offered.trackers.iter().any(through)),
        });
        let mut trackers: Vec<TrackerOffer> = Vec::new();
        for (_, offered) in both {
            for site in offered.trackers.iter().filter(|site| !through(site)) {
                let same = |url: &str, path: &str| url == site.url && path == site.path;
                if trackers.iter().any(|one| same(&one.url, &one.path)) {
                    continue;
                }
                let has = |offered: &Offered| {
                    let mut sites = offered.trackers.iter();
                    sites.any(|one| same(&one.url, &one.path))
                };
                trackers.push(TrackerOffer {
                    name: site.name.clone(),
                    url: site.url.clone(),
                    path: site.path.clone(),
                    has_key: site.has_key,
                    here: false,
                    from: from(&has),
                });
            }
        }
        let mut direct: Vec<DirectOffer> = Vec::new();
        for site in both.iter().flat_map(|(_, offered)| &offered.direct) {
            // The names tell a site's feeds apart: the rest of an address is not kept.
            let same = |adapter: &AdapterId, url: &str, name: &str| {
                (adapter, url) == (&site.adapter, &site.url)
                    && (name == site.name || adapter.as_str() != RSS)
            };
            if !(direct.iter()).any(|one| same(&one.adapter, &one.url, &one.name)) {
                direct.push(DirectOffer {
                    name: site.name.clone(),
                    adapter: site.adapter.clone(),
                    url: site.url.clone(),
                    here: false,
                    from: from(&|offered| {
                        let mut sites = offered.direct.iter();
                        sites.any(|one| same(&one.adapter, &one.url, &one.name))
                    }),
                });
            }
        }
        let mut left_out: Vec<IndexerNotOffered> = Vec::new();
        let not_in: Vec<&LeftOut> = both.iter().flat_map(|(_, one)| &one.left_out).collect();
        let is_on = |name: &str| {
            both.iter().any(|(_, app)| {
                app.trackers.iter().any(|one| one.name == name)
                    || app.direct.iter().any(|one| one.name == name)
                    || (app.left_out.iter())
                        .any(|one| one.name == name && one.why != IndexerLeftOut::Off)
            })
        };
        for &one in &not_in {
            // On in the other app, that one says what becomes of it.
            if one.why == IndexerLeftOut::Off && is_on(&one.name) {
                continue;
            }
            if !(left_out.iter()).any(|has| has.name == one.name && has.left_out == one.why) {
                left_out.push(IndexerNotOffered {
                    name: one.name.clone(),
                    left_out: one.why,
                    from: from(&|offered| offered.left_out.contains(one)),
                });
            }
        }
        Self {
            client,
            prowlarr,
            trackers,
            direct,
            left_out,
        }
    }
}

/// The addresses numbered sites share, the one with most first: each source may reach one Prowlarr
/// at its own. A number alone may be any site's path, so it takes two numbers at one address, or
/// the name Prowlarr gives.
fn prowlarrs<'a>(sites: impl Iterator<Item = &'a Torznab>) -> Vec<&'a str> {
    let mut found: BTreeMap<&str, (BTreeSet<u32>, bool)> = BTreeMap::new();
    for site in sites {
        if let Some((at, number)) = site.numbered() {
            let (numbers, named) = found.entry(at).or_default();
            numbers.insert(number);
            *named |= site.name.ends_with(PROWLARRS);
        }
    }
    let mut found: Vec<_> = (found.into_iter())
        .filter(|(_, (numbers, named))| *named || numbers.len() > 1)
        .collect();
    found.sort_by_key(|(_, (numbers, _))| Reverse(numbers.len()));
    found.into_iter().map(|(at, _)| at).collect()
}

/// Over made-up answers in the form Radarr 7 and Sonarr 4 give.
#[cfg(test)]
mod tests {
    use super::*;
    use ImportSource::{Radarr, Sonarr};

    const MASK: &str = "********";

    /// Its name, each source's indexers, the Prowlarr found, and the other Trackers.
    type Row<'a> = (&'a str, Value, Value, Option<&'a str>, &'a [&'a str]);

    fn uses(clients: Value, indexers: Value) -> Offered {
        let listed = |entries| -> Vec<Listed> { serde_json::from_value(entries).unwrap() };
        Offered::of(&listed(clients), &listed(indexers))
    }

    fn client(host: &str, secret: &str) -> Value {
        json!({"name": "qBittorrent", "implementation": "QBittorrent", "enable": true, "priority": 1,
            "protocol": "torrent", "fields": [
                {"name": "host", "value": host}, {"name": "port", "value": 8080},
                {"name": "useSsl", "value": false}, {"name": "urlBase"},
                {"name": "username", "value": "someone", "privacy": "userName"},
                {"name": "password", "value": secret, "privacy": "password"},
                {"name": "movieCategory", "value": "radarr"}]})
    }

    fn indexer(name: &str, url: &str, secret: &str) -> Value {
        json!({"name": name, "implementation": "Torznab", "protocol": "torrent", "priority": 25,
            "enableRss": true, "enableAutomaticSearch": true, "enableInteractiveSearch": true,
            "fields": [{"name": "baseUrl", "value": url}, {"name": "apiPath", "value": "/api"},
                {"name": "apiKey", "value": secret, "privacy": "apiKey"}]})
    }

    fn with_field(mut entry: Value, field: &str, value: Value) -> Value {
        let fields = entry["fields"].as_array_mut().unwrap();
        fields.retain(|one| one["name"] != field);
        fields.push(json!({"name": field, "value": value}));
        entry
    }

    fn with(mut entry: Value, key: &str, value: Value) -> Value {
        entry[key] = value;
        entry
    }

    #[test]
    fn a_clients_address_is_put_together_from_its_fields() {
        let plain = || client("qbittorrent", MASK);
        let secure = with_field(plain(), "useSsl", json!(true));
        let rows = [
            ("plain", plain(), Some("http://qbittorrent:8080")),
            (
                "TLS and a base",
                with_field(secure, "urlBase", json!("/qb/")),
                Some("https://qbittorrent:8080/qb"),
            ),
            (
                "IPv6",
                client("fd00::7", MASK),
                Some("http://[fd00::7]:8080"),
            ),
            ("a login in the host", client("a:b@qbittorrent", MASK), None),
            ("no host", with_field(plain(), "host", Value::Null), None),
            ("off", with(plain(), "enable", json!(false)), None),
            (
                "another client",
                with(plain(), "implementation", json!("UTorrent")),
                None,
            ),
        ];
        for (name, entry, url) in rows {
            let found = uses(json!([entry]), json!([])).client;
            assert_eq!(found.as_ref().map(|c| c.url.as_str()), url, "{name}");
        }
        let second = with(client("second", MASK), "priority", json!(2));
        let found = uses(json!([second, client("first", MASK)]), json!([]));
        assert_eq!(found.client.unwrap().url, "http://first:8080");
    }

    /// Each names its category by a field of its own, and one client used under two is one client.
    #[test]
    fn a_clients_category_is_kept_and_does_not_part_it() {
        let radarr = || uses(json!([client("q", MASK)]), json!([]));
        let mut plain = client("q", MASK);
        plain["fields"].as_array_mut().unwrap().pop();
        let sonarr = |name: Value| {
            let entry = with_field(plain.clone(), "tvCategory", name);
            uses(json!([entry]), json!([]))
        };
        let category = |offered: &Offered| offered.client.as_ref().unwrap().category.clone();
        assert_eq!(category(&radarr()).as_deref(), Some("radarr"));
        assert_eq!(category(&sonarr(json!("tv"))).as_deref(), Some("tv"));
        assert_eq!(category(&sonarr(json!(""))), None, "none set");
        let offer = ImportOffers::of(&radarr(), &sonarr(json!("tv"))).client;
        assert_eq!(offer.unwrap().from, [Radarr, Sonarr].into());
    }

    /// A folder named whole goes before the category's name.
    #[test]
    fn another_client_is_offered_with_the_folder_its_downloads_go_to() {
        let plain = with(client("t", MASK), "implementation", json!("Transmission"));
        let plain = with_field(plain, "urlBase", json!("/transmission/"));
        let folder = with_field(plain.clone(), "movieDirectory", json!("/downloads/films"));
        for (entry, category) in [(plain, "radarr"), (folder, "/downloads/films")] {
            let offered = uses(json!([entry]), json!([]));
            assert_eq!(
                offered.clone().category(DownloadClientKind::Qbittorrent),
                None
            );
            let found = offered.client.unwrap();
            assert_eq!(found.kind, DownloadClientKind::Transmission);
            assert_eq!(found.url, "http://t:8080/transmission");
            assert_eq!(found.category.as_deref(), Some(category));
        }
        // Deluge has labels. What is finished leaves the first folder for the second.
        let plain = with(client("d", MASK), "implementation", json!("Deluge"));
        let folder = with_field(plain.clone(), "downloadDirectory", json!("/downloads/new"));
        let moved = with_field(
            folder.clone(),
            "completedDirectory",
            json!("/downloads/done"),
        );
        for (entry, category) in [
            (plain, "radarr"),
            (folder, "/downloads/new"),
            (moved, "/downloads/done"),
        ] {
            let found = uses(json!([entry]), json!([])).client.unwrap();
            assert_eq!(found.kind, DownloadClientKind::Deluge);
            assert_eq!(found.category.as_deref(), Some(category));
        }
        let plain = with(client("r", MASK), "implementation", json!("RTorrent"));
        let plain = with_field(plain, "urlBase", json!("RPC2"));
        let folder = with_field(plain.clone(), "movieDirectory", json!("/downloads/films"));
        for (entry, category) in [(plain, "radarr"), (folder, "/downloads/films")] {
            let found = uses(json!([entry]), json!([])).client.unwrap();
            assert_eq!(found.kind, DownloadClientKind::RTorrent);
            assert_eq!(found.url, "http://r:8080/RPC2");
            assert_eq!(found.category.as_deref(), Some(category));
        }
        // One kept before there was a second kind.
        let kept: Client =
            serde_json::from_value(json!({"url": "http://q", "username": null, "category": null}))
                .unwrap();
        assert_eq!(kept.kind, DownloadClientKind::Qbittorrent);
    }

    #[test]
    fn radarrs_client_is_offered_where_the_two_differ() {
        let one = |host: &str| uses(json!([client(host, MASK)]), json!([]));
        let none = Offered::default;
        for (name, radarr, sonarr, expected) in [
            (
                "agree",
                one("a"),
                one("a"),
                Some(("a", vec![Radarr, Sonarr])),
            ),
            ("differ", one("a"), one("b"), Some(("a", vec![Radarr]))),
            ("Sonarr alone", none(), one("b"), Some(("b", vec![Sonarr]))),
            ("none", none(), none(), None),
        ] {
            let expected = expected.map(|(host, from)| ClientOffer {
                kind: DownloadClientKind::Qbittorrent,
                url: format!("http://{host}:8080"),
                username: Some("someone".to_owned()),
                from: from.into_iter().collect(),
            });
            let found = ImportOffers::of(&radarr, &sonarr).client;
            assert_eq!(found, expected, "{name}");
        }
    }

    #[test]
    fn a_prowlarr_is_found_by_its_numbered_addresses() {
        let at = |n: u32| indexer("Site", &format!("http://prowlarr:9696/{n}/"), MASK);
        let behind = |n: u32| indexer("Site", &format!("https://home.example/prowlarr/{n}"), MASK);
        let named = indexer("Lantern (Prowlarr)", "http://prowlarr:9696/4/", MASK);
        let plain = || indexer("Quay", "https://quay.example/torznab/", MASK);
        let usenet = with(at(9), "implementation", json!("Newznab"));
        let off = [
            "enableRss",
            "enableAutomaticSearch",
            "enableInteractiveSearch",
        ]
        .into_iter()
        .fold(plain(), |entry, key| with(entry, key, json!(false)));
        let keyed = indexer("Keyed", "https://keyed.example/?passkey=made-up", MASK);
        let main = Some("http://prowlarr:9696");
        let quay: &[&str] = &["https://quay.example/torznab"];
        let rows: [Row<'_>; 9] = [
            ("one Prowlarr", json!([at(1), at(2)]), json!([]), main, &[]),
            (
                "one number in each",
                json!([at(1)]),
                json!([at(2)]),
                main,
                &[],
            ),
            (
                "one at two addresses",
                json!([at(1), at(2), at(3)]),
                json!([behind(1), behind(2)]),
                main,
                &[],
            ),
            ("one it named", json!([named]), json!([]), main, &[]),
            (
                "under a path",
                json!([behind(1), behind(2)]),
                json!([]),
                Some("https://home.example/prowlarr"),
                &[],
            ),
            (
                "one number with another name",
                json!([at(1)]),
                json!([]),
                None,
                &["http://prowlarr:9696/1"],
            ),
            (
                "a plain one in both",
                json!([plain()]),
                json!([plain()]),
                None,
                quay,
            ),
            (
                "a mix",
                json!([at(1), at(2), plain()]),
                json!([]),
                main,
                quay,
            ),
            (
                "none of use",
                json!([usenet, off, keyed]),
                json!([]),
                None,
                &[],
            ),
        ];
        for (name, radarr, sonarr, url, others) in rows {
            let found = ImportOffers::of(&uses(json!([]), radarr), &uses(json!([]), sonarr));
            let prowlarr = found.prowlarr.as_ref().map(|p| p.url.as_str());
            let trackers: Vec<&str> = found.trackers.iter().map(|t| t.url.as_str()).collect();
            assert_eq!((prowlarr, trackers.as_slice()), (url, others), "{name}");
        }
    }

    /// A feed's address may hold a key, which must not be stored.
    #[test]
    fn a_feed_or_a_known_site_is_offered_the_adapter_that_reads_it() {
        let of = |name: &str, kind: &str, url: &str| {
            let named = with(indexer(name, url, MASK), "name", json!(name));
            with(named, "implementation", json!(kind))
        };
        let feed = of(
            "Quay",
            "TorrentRssIndexer",
            "https://quay.example/rss/made-up-key?k=made-up",
        );
        let other = of(
            "Quay shows",
            "TorrentRssIndexer",
            "https://quay.example/rss/made-up-key?k=made-up&shows",
        );
        let known = of("Harbor", "Harbor", "https://harbor.example/made-up-key");
        let named = of("Mine", "Harbor", "https://harbor.example/made-up-key");
        let radarr = uses(json!([]), json!([feed, known]));
        assert!(!serde_json::to_string(&radarr).unwrap().contains("made-up"));
        let offers = ImportOffers::of(&radarr, &uses(json!([]), json!([named, feed, other])));
        let found: Vec<_> = (offers.direct.iter())
            .map(|d| {
                (
                    d.name.as_str(),
                    d.adapter.as_str(),
                    d.url.as_str(),
                    d.from.len(),
                )
            })
            .collect();
        assert_eq!(
            found,
            [
                ("Quay", "rss", "https://quay.example", 2),
                ("Harbor", "unit3d", "https://harbor.example", 2),
                ("Quay shows", "rss", "https://quay.example", 1),
            ]
        );
        assert_eq!(offers.left_out, []);
    }

    /// Else a person would type its keys again and have it twice.
    #[test]
    fn an_indexer_a_tracker_reads_is_here() {
        let known = with(
            indexer("Harbor", "https://harbor.example/", MASK),
            "implementation",
            json!("Harbor"),
        );
        let quay = indexer("Quay", "http://quay.example:9117/quay/", MASK);
        let skiff = indexer("Skiff", "http://quay.example:9117/skiff/", MASK);
        let offered = uses(json!([]), json!([known, quay, skiff]));
        let tracker = |adapter: &str, url: &str| {
            let item = json!({"adapter": adapter, "name": "Mine", "url": url});
            Site::of_tracker(&item, |_| None)
        };
        for (case, trackers, here) in [
            ("none", vec![], [false, false, false]),
            (
                "the site's API",
                vec![tracker("unit3d", "https://api.harbor.example/")],
                [false, false, true],
            ),
            (
                "one of a server",
                vec![tracker("torznab", "http://quay.example:9117/skiff")],
                [false, true, false],
            ),
        ] {
            let mut offers = ImportOffers::of(&offered, &Offered::default());
            offers.mark(&trackers);
            let torznab = offers.trackers.iter().map(|one| one.here);
            let found: Vec<bool> =
                (torznab.chain(offers.direct.iter().map(|one| one.here))).collect();
            assert_eq!(found, here, "{case}");
        }
    }

    #[test]
    fn an_indexer_that_cannot_come_in_says_why() {
        let plain = || indexer("Quay", "https://quay.example", MASK);
        let named = |name: &str| with(plain(), "name", json!(name));
        let own = with(named("Harbor"), "implementation", json!("Harbor"));
        let news = with(named("News"), "implementation", json!("Newznab"));
        let news = with(news, "protocol", json!("usenet"));
        let keyed = indexer("Keyed", "https://keyed.example/?passkey=made-up", MASK);
        let key_in_path = with_field(named("Path"), "apiPath", json!("/api?passkey=made-up"));
        let nowhere = with_field(named("Nowhere"), "baseUrl", Value::Null);
        let off = [
            "enableRss",
            "enableAutomaticSearch",
            "enableInteractiveSearch",
        ]
        .into_iter()
        .fold(own.clone(), |entry, key| with(entry, key, json!(false)));
        let off = |name: &str| with(off.clone(), "name", json!(name));
        // Its site may be on in Prowlarr, which says so itself.
        let theirs = off("Lantern (Prowlarr)");
        // On in Sonarr alone.
        let half = named("Half");
        let radarr = json!([plain(), own, news, keyed, off("Off"), theirs, off("Half")]);
        let sonarr = json!([own, key_in_path, nowhere, off("Off"), half]);
        let radarr = uses(json!([]), radarr);
        let stored = serde_json::to_string(&radarr).unwrap();
        assert!(!stored.contains("passkey"), "{stored}");
        let found = ImportOffers::of(&radarr, &uses(json!([]), sonarr)).left_out;
        let found: Vec<_> = (found.into_iter())
            .map(|one| (one.name, one.left_out, one.from.into_iter().collect()))
            .collect();
        let row = |name: &str, why, from: &[ImportSource]| (name.to_owned(), why, from.to_vec());
        assert_eq!(
            found,
            [
                row("Harbor", IndexerLeftOut::Kind, &[Radarr, Sonarr]),
                row("News", IndexerLeftOut::Usenet, &[Radarr]),
                row("Keyed", IndexerLeftOut::Address, &[Radarr]),
                row("Off", IndexerLeftOut::Off, &[Radarr, Sonarr]),
                row("Path", IndexerLeftOut::Address, &[Sonarr]),
                row("Nowhere", IndexerLeftOut::Address, &[Sonarr]),
            ]
        );
    }

    /// An older Radarr or Sonarr may send the real one.
    #[test]
    fn no_password_or_key_is_kept_masked_or_not() {
        for secret in [MASK, "made-up-secret-7731"] {
            let offered = uses(
                json!([with_field(
                    client("qbittorrent", secret),
                    "apiKey",
                    json!(secret)
                )]),
                json!([indexer("Quay", "https://quay.example", secret)]),
            );
            assert!(offered.client.is_some() && offered.trackers.len() == 1);
            let stored = serde_json::to_string(&offered).unwrap();
            assert!(!stored.contains(secret), "{stored}");
        }
        let masked = with_field(client("qbittorrent", MASK), "username", json!(MASK));
        let offered = uses(json!([masked]), json!([]));
        assert_eq!(offered.client.unwrap().username, None, "a masked name");
    }
}
