//! How a site of Prowlarr is read without Prowlarr (docs/architecture/indexers.md).

use std::collections::BTreeMap;
use std::fmt;

use bowerbird_core::id::{AdapterId, ConfigItemId};
use bowerbird_core::store::{Store, StoreError, record};
use bowerbird_core::{PlacementRule, known_site, url_field};
use bowerbird_secrets::Plaintext;
use bowerbird_settings::config::SiteKeys;
use rusqlite::Connection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::prowlarr::SiteLeftOut;
use crate::same_site::{Site, api, host};

pub(crate) const TORZNAB: &str = "torznab";
pub(crate) const RSS: &str = "rss";
const NEXUSPHP: &str = "nexusphp";
const UNIT3D: &str = "unit3d";
/// The secrets Prowlarr gives where it does not hide them, by its name for each in any case, and
/// the adapter's.
const KEYS: [(&str, &str); 4] = [
    ("apikey", "api_key"),
    ("passkey", "passkey"),
    ("username", "username"),
    ("apiuser", "api_user"),
];
/// What Prowlarr calls a site read by Torznab.
const TORZNAB_SITE: &str = "Torznab";
/// What Prowlarr calls a feed read by its address.
const FEED: &str = "TorrentRssIndexer";

/// How a site is read without Prowlarr: the adapter and what fills it in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct DirectSite {
    pub adapter: AdapterId,
    /// The site's own address.
    pub url: String,
    /// For the tracker's `variables`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub variables: BTreeMap<String, String>,
    /// The secrets settings_save can take from Prowlarr, by an adapter's name for each. A person
    /// gives the rest.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keys: Vec<String>,
}

/// A site of a Prowlarr that a tracker can read without it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct NamedDirectSite {
    /// Its number in Prowlarr.
    pub prowlarr: u32,
    pub name: String,
    /// For a new tracker's `search_for`.
    pub search_for: Vec<PlacementRule>,
    pub direct: DirectSite,
}

/// Another site switched on in a Prowlarr.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct OtherSite {
    pub name: String,
    pub url: Option<String>,
    /// Why it cannot be a tracker. Null for one that is read through Prowlarr alone.
    pub left_out: Option<SiteLeftOut>,
    /// The name of the tracker that reads it, for `tracker`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tracker: Option<String>,
}

/// What Prowlarr's API says of an indexer that tells how to read its site.
#[derive(Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct Reported {
    implementation: Option<String>,
    fields: Option<Vec<Field>>,
    indexer_urls: Option<Vec<String>>,
    legacy_urls: Option<Vec<String>>,
}

/// An address in it may hold a key.
impl fmt::Debug for Reported {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut shown = f.debug_struct("Reported");
        shown.field("implementation", &self.implementation);
        shown.finish_non_exhaustive()
    }
}

#[derive(Clone, Deserialize)]
#[serde(from = "ReportedField")]
struct Field {
    name: String,
    /// Of an address alone.
    text: Option<String>,
    key: Option<Plaintext>,
}

#[derive(Deserialize)]
struct ReportedField {
    name: Option<String>,
    value: Option<Value>,
}

impl From<ReportedField> for Field {
    fn from(field: ReportedField) -> Self {
        let name = field.name.unwrap_or_default();
        let is_address = ["baseUrl", "apiPath"].contains(&name.as_str());
        let is_key = KEYS.iter().any(|(key, _)| name.eq_ignore_ascii_case(key));
        let (mut text, mut key) = (None, None);
        match field.value {
            Some(Value::String(value)) if is_address => text = Some(value.trim().to_owned()),
            // Prowlarr hides some behind stars.
            Some(Value::String(value)) if is_key && value.contains(|c| c != '*') => {
                key = Plaintext::entered(value).ok().filter(|key| !key.is_empty());
            }
            _ => {}
        }
        Self { name, text, key }
    }
}

impl Reported {
    /// `categories`: the site's own, by number.
    pub fn direct(&self, categories: &[(i64, &str)]) -> Option<DirectSite> {
        let base = self.base()?;
        let mut variables = BTreeMap::new();
        let (adapter, url) = match self.implementation.as_deref() {
            Some(TORZNAB_SITE) => {
                let path = self.text("apiPath").unwrap_or("/api").trim_matches('/');
                // A key could stand there.
                if path.contains(['?', '#']) {
                    return None;
                }
                variables.insert("path".to_owned(), path.to_owned());
                let url = format!("{}/", base.trim_end_matches('/'));
                (AdapterId::new(TORZNAB), url)
            }
            // The rest of a feed's address may hold a key, so a person types it.
            Some(FEED) => (AdapterId::new(RSS), known_site::root(base)?),
            _ => {
                let (adapter, url) = known_site::known(base)?;
                // Another Adapter is for one site, whose categories it knows.
                let usual: Option<(&[_], &[_])> = match adapter.as_str() {
                    NEXUSPHP => Some((&[401], &[402, 403, 404, 405])),
                    UNIT3D => Some((&[1], &[2])),
                    _ => None,
                };
                if let Some((films, shows)) = usual {
                    variables.extend(kinds_categories(categories, films, shows));
                }
                (adapter, url)
            }
        };
        if url_field::check("url", &url, None).is_some() {
            return None;
        }
        Some(DirectSite {
            adapter,
            url,
            variables,
            keys: self.keys().into_keys().collect(),
        })
    }

    /// The adapter's secrets that Prowlarr gives.
    pub fn keys(&self) -> SiteKeys {
        let given = |(theirs, ours): &(&str, &str)| {
            Some(((*ours).to_owned(), self.field(theirs)?.key.clone()?))
        };
        KEYS.iter().filter_map(given).collect()
    }

    pub fn is_feed(&self) -> bool {
        self.implementation.as_deref() == Some(FEED)
    }

    /// What tells which tracker reads it, which its name and number in Prowlarr help to.
    pub fn site(&self, name: String, number: u32, on: bool) -> Site {
        let is_torznab = self.implementation.as_deref() == Some(TORZNAB_SITE);
        let urls = [&self.indexer_urls, &self.legacy_urls];
        let api = || api(self.base()?, self.text("apiPath"));
        let address = || Some(Plaintext::new(self.base()?.to_owned()));
        Site {
            name,
            number: Some(number),
            on,
            hosts: (urls.into_iter().flatten().flatten())
                .map(String::as_str)
                .chain(self.text("baseUrl"))
                .filter_map(host)
                .collect(),
            api: is_torznab.then(api).flatten(),
            is_feed: self.is_feed(),
            address: self.is_feed().then(address).flatten(),
        }
    }

    /// The site's own address, with nothing that may hold a key.
    pub fn root(&self) -> Option<String> {
        known_site::root(self.base()?)
    }

    /// The address picked in Prowlarr, else the site's first.
    fn base(&self) -> Option<&str> {
        let first = || self.indexer_urls.as_ref()?.first().map(String::as_str);
        self.text("baseUrl").or_else(first)
    }

    fn field(&self, name: &str) -> Option<&Field> {
        let mut fields = self.fields.iter().flatten();
        fields.find(|field| field.name.eq_ignore_ascii_case(name))
    }

    fn text(&self, name: &str) -> Option<&str> {
        let text = self.field(name)?.text.as_deref()?;
        (!text.is_empty()).then_some(text)
    }
}

const FILM_WORDS: [&str; 3] = ["movie", "film", "pelicula"];
const SHOW_WORDS: [&str; 7] = [
    "tv",
    "serie",
    "show",
    "anime",
    "animation",
    "documentar",
    "sport",
];
const OTHER_WORDS: [&str; 4] = ["xxx", "adult", "music", "game"];

/// The two category variables. Prowlarr gives each of the site's categories with its name and not
/// whether it counts it as films or shows, so the name says. `films` and `shows` are the numbers
/// the software starts with, kept where the site has them and no name says otherwise. A kind with
/// none is left to the Adapter's default.
fn kinds_categories(
    categories: &[(i64, &str)],
    films: &[i64],
    shows: &[i64],
) -> impl Iterator<Item = (String, String)> {
    let mut of_films = Vec::new();
    let mut of_shows = Vec::new();
    for (number, name) in categories {
        let name = name.to_lowercase().replace('í', "i").replace('é', "e");
        let has = |words: &[&str]| {
            let mut parts = name.split(|c: char| !c.is_ascii_alphanumeric());
            parts.any(|part| words.iter().any(|word| part.starts_with(word)))
        };
        let kind = if has(&OTHER_WORDS) {
            continue;
        } else if has(&FILM_WORDS) {
            &mut of_films
        } else if has(&SHOW_WORDS) {
            &mut of_shows
        } else if films.contains(number) {
            &mut of_films
        } else if shows.contains(number) {
            &mut of_shows
        } else {
            continue;
        };
        if !kind.contains(number) {
            kind.push(*number);
        }
    }
    [("film_categories", of_films), ("show_categories", of_shows)]
        .into_iter()
        .filter(|(_, numbers)| !numbers.is_empty())
        .map(|(key, mut numbers)| {
            numbers.sort_unstable();
            let numbers: Vec<String> = numbers.iter().map(ToString::to_string).collect();
            (key.to_owned(), numbers.join(","))
        })
}

const TABLE: &str = "prowlarr_direct_site";

/// A site of Prowlarr that can be read without it, and the Tracker that reads it either way.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct KeptSite {
    pub tracker: ConfigItemId,
    pub direct: DirectSite,
}

impl KeptSite {
    /// What tells which tracker reads it, for the site Prowlarr calls `name`.
    pub fn site(&self, name: &str) -> Site {
        let DirectSite {
            adapter,
            url,
            variables,
            ..
        } = &self.direct;
        let item = json!({"adapter": adapter, "name": name, "url": url, "variables": variables});
        Site::of_tracker(&item, |_| None)
    }
}

/// `sites`, by their number in Prowlarr, in place of those of the last refresh.
pub(crate) fn keep(
    connection: &mut Connection,
    sites: &BTreeMap<u32, KeptSite>,
) -> Result<(), StoreError> {
    let transaction = connection.transaction()?;
    transaction.execute(&format!("DELETE FROM {TABLE}"), [])?;
    for (number, site) in sites {
        record::put(&transaction, TABLE, "site", &number.to_string(), site)?;
    }
    Ok(transaction.commit()?)
}

/// Those the last refresh that got a full list could name an Adapter for, by their number.
pub(crate) async fn kept(store: &Store) -> Result<BTreeMap<u32, KeptSite>, StoreError> {
    let read = |connection: &mut Connection| {
        let mut statement = connection.prepare(&format!("SELECT site, body FROM {TABLE}"))?;
        let mut rows = statement.query([])?;
        let mut sites = BTreeMap::new();
        while let Some(row) = rows.next()? {
            let (site, body): (String, String) = (row.get(0)?, row.get(1)?);
            let read = record::decode_listed(TABLE, &site, &body);
            sites.extend(site.parse().ok().zip(read));
        }
        Ok(sites)
    };
    store.call(read).await
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::same_site::read_by;

    fn reported(implementation: &str, fields: Value) -> Reported {
        serde_json::from_value(json!({"implementation": implementation, "fields": fields,
            "indexerUrls": ["https://harbor.example/", "https://www.harbor.test/"],
            "legacyUrls": ["https://old-harbor.example/"]}))
        .unwrap()
    }

    /// Without it, a site with an Adapter of its own could not leave Prowlarr.
    #[test]
    fn an_adapter_for_one_site_is_offered_for_it() {
        let mut offered = Vec::new();
        for (id, yaml) in crate::adapter::SHIPPED {
            let Some(url) = yaml.lines().find_map(|line| line.strip_prefix("url: ")) else {
                continue;
            };
            if !url.ends_with(".example/") {
                let found = known_site::known(url).map(|(adapter, _)| adapter.to_string());
                assert_eq!(found.as_deref(), Some(*id));
                offered.push(id);
            }
        }
        assert!(!offered.is_empty());
    }

    /// A wrong Adapter would be offered in place of a site that works.
    #[test]
    fn a_site_of_prowlarr_is_read_by_the_adapter_that_covers_it() {
        let at = |url: &str| json!({"name": "baseUrl", "value": url});
        let torznab = |path: &str| json!([at("https://api.quay.example/a"), {"name": "apiPath", "value": path}]);
        for (case, implementation, fields, expected) in [
            (
                "a known site",
                "Cardigann",
                json!([]),
                Some(("unit3d", "https://harbor.example/")),
            ),
            (
                "at the address picked there",
                "Cardigann",
                json!([at("https://nexusphp.example/x")]),
                Some(("nexusphp", "https://nexusphp.example/")),
            ),
            (
                "an unknown one",
                "Cardigann",
                json!([at("https://quay.example/")]),
                None,
            ),
            (
                "Torznab",
                "Torznab",
                torznab("/api.php"),
                Some(("torznab", "https://api.quay.example/a/")),
            ),
            (
                "Torznab with a key in its path",
                "Torznab",
                torznab("/api?key=1"),
                None,
            ),
            (
                "a feed, without what may be its key",
                "TorrentRssIndexer",
                json!([at("https://quay.example/rss/made-up-key?k=made-up")]),
                Some(("rss", "https://quay.example/")),
            ),
        ] {
            let direct = reported(implementation, fields).direct(&[]);
            let found = (direct.as_ref()).map(|d| (d.adapter.as_str(), d.url.as_str()));
            assert_eq!(found, expected, "{case}");
        }
    }

    #[test]
    fn a_categorys_name_says_its_kind_and_the_usual_numbers_fill_in() {
        let names = |list: &[(i64, &str)]| {
            let found: BTreeMap<_, _> = kinds_categories(list, &[1], &[2]).collect();
            let of = |key: &str| found.get(key).cloned().unwrap_or_default();
            [of("film_categories"), of("show_categories")]
        };
        for (case, list, expected) in [
            ("none", &[][..], ["", ""]),
            (
                "by name",
                &[
                    (7, "TV/Anime"),
                    (3, "Anime Movie"),
                    (1, "Movies"),
                    (2, "TV Shows"),
                ],
                ["1,3", "2,7"],
            ),
            ("accents", &[(4, "Películas"), (5, "Séries")], ["4", "5"]),
            (
                "the usual numbers, in another language",
                &[(1, "Filme"), (2, "Dizi"), (9, "Belgesel")],
                ["1", "2"],
            ),
            (
                "the usual numbers, swapped",
                &[(1, "TV"), (2, "Movies")],
                ["2", "1"],
            ),
            ("neither", &[(1, "Music"), (2, "XXX Movies")], ["", ""]),
        ] {
            assert_eq!(names(list), expected, "{case}");
        }
    }

    /// Else a site would come in again beside the tracker that Move to Bowerbird made of it.
    #[test]
    fn a_site_is_read_by_what_move_to_bowerbird_fills_in_and_at_any_address_it_had() {
        let at = |url: &str, path: &str| json!([{"name": "baseUrl", "value": url}, {"name": "apiPath", "value": path}]);
        let read = |site: &Reported, item: &Value| {
            let tracker = Site::of_tracker(item, |_| None);
            read_by(&[site.site("Skiff".to_owned(), 1, true)], &[&tracker])[0].is_some()
        };
        for (implementation, fields) in [
            ("Cardigann", json!([])),
            ("Torznab", at("http://quay.example:9117/skiff", "/api")),
            (
                "Torznab",
                at("http://quay.example:9117/", "/skiff/results/api/"),
            ),
            (FEED, at("https://quay.example/rss?k=made-up", "")),
        ] {
            let site = reported(implementation, fields);
            let direct = site.direct(&[]).unwrap();
            let item = json!({"adapter": direct.adapter, "url": direct.url, "name": "Skiff",
                "variables": direct.variables});
            assert!(read(&site, &item), "{item}");
        }
        let site = reported("Cardigann", json!([]));
        for (url, expected) in [
            ("https://harbor.test/", true),
            ("https://old-harbor.example/", true),
            ("https://quay.example/", false),
        ] {
            let item = json!({"adapter": "own", "url": url});
            assert_eq!(read(&site, &item), expected, "{url}");
        }
    }

    /// Else Move to Bowerbird would seal a row of stars, or ask for no key where one is missing.
    #[test]
    fn a_key_is_taken_from_prowlarr_only_where_it_gives_one() {
        for (case, name, value, expected) in [
            ("its API key", "apikey", json!("made-up"), &["api_key"][..]),
            ("its passkey", "passkey", json!("made-up"), &["passkey"]),
            ("its user name", "username", json!("made-up"), &["username"]),
            ("its API user", "aPIUser", json!("made-up"), &["api_user"]),
            (
                "hidden by a site with a page of its own there",
                "aPIKey",
                json!("********"),
                &[],
            ),
            ("hidden", "apikey", json!("********"), &[]),
            ("empty", "apikey", json!(" "), &[]),
            ("none", "apikey", json!(null), &[]),
            ("another value", "sort", json!("made-up"), &[]),
        ] {
            let site = reported("Cardigann", json!([{"name": name, "value": value}]));
            let direct = site.direct(&[]).unwrap();
            assert_eq!(direct.keys, expected, "{case}");
            let kept = serde_json::to_string(&direct).unwrap();
            assert!(!kept.contains("made-up"), "{case}: {kept}");
            assert!(site.text(name).is_none(), "{case}");
        }
    }
}
