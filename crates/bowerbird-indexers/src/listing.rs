//! The contract: what a site's answer must become before Bowerbird judges it.

use std::collections::BTreeMap;

use bowerbird_core::id::{IndexerId, ReleaseId};
use bowerbird_core::plugin::{DropReason, Dropped};
use bowerbird_core::title::imdb_id;
use bowerbird_core::{Access, DownloadLink, ExternalIds, Kind, Release};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use url::Url;

/// One release as a site reports it. Read with unknown fields refused, so a misspelt
/// field fails the page instead of passing as absent. Every field is optional here: the
/// contract check, not serde, drops a Listing that lacks a required one.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Listing {
    #[serde(default)]
    pub name: Option<String>,
    /// A magnet, or an http(s) URL on the Indexer's hosts. May hold Secret markers.
    #[serde(default)]
    pub link: Option<String>,
    /// The site's own torrent id; joins the Release id (rule C).
    #[serde(default)]
    pub site_id: Option<SiteText>,
    #[serde(default)]
    pub bytes: Option<i64>,
    /// Absent is unknown, `0` is none; never defaulted.
    #[serde(default)]
    pub seeders: Option<i64>,
    #[serde(default)]
    pub leechers: Option<i64>,
    /// RFC 3339. Required on a Feed page: the Cursor stops on it.
    #[serde(default)]
    pub published_at: Option<String>,
    /// The site's own category; the script's category map turns it into a Kind.
    #[serde(default)]
    pub category: Option<SiteText>,
    /// When the site says it directly; beats `category`.
    #[serde(default)]
    pub kind: Option<Kind>,
    #[serde(default)]
    pub ids: Option<ListingIds>,
    #[serde(default)]
    pub info_url: Option<String>,
    #[serde(default)]
    pub info_hash: Option<String>,
    /// `0` is freeleech. Carried, not judged yet.
    #[serde(default)]
    pub download_factor: Option<f64>,
    #[serde(default)]
    pub upload_factor: Option<f64>,
    #[serde(default)]
    pub flags: Vec<Flag>,
    /// The site's hit-and-run rule.
    #[serde(default)]
    pub seed_rule: Option<SeedRule>,
}

/// What one Site response yields. `next` is handed back unchanged as the next page's
/// `next`; absent means no more pages.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ListingPage {
    pub listings: Vec<Listing>,
    #[serde(default)]
    pub next: Option<serde_json::Value>,
}

/// Text a site may also send as a number, such as an id.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum SiteText {
    Text(String),
    Number(i64),
}

impl SiteText {
    fn into_text(self) -> String {
        match self {
            Self::Text(text) => text,
            Self::Number(number) => number.to_string(),
        }
    }
}

/// `0` or `tt0` is absent, as with Torznab.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ListingIds {
    #[serde(default)]
    pub imdb_id: Option<SiteText>,
    #[serde(default)]
    pub tmdb_id: Option<i64>,
    #[serde(default)]
    pub tvdb_id: Option<i64>,
}

bowerbird_core::text_enum! {
    /// A closed list, so names don't drift between scripts.
    pub enum Flag ("listing flag") {
        Internal = "internal",
        Scene = "scene",
        Exclusive = "exclusive",
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SeedRule {
    #[serde(default)]
    pub min_ratio: Option<f64>,
    #[serde(default)]
    pub min_hours: Option<f64>,
}

/// The only hosts an Indexer's requests and links may reach, lowercased.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Hosts(Vec<String>);

impl Hosts {
    pub fn new(hosts: impl IntoIterator<Item = String>) -> Self {
        let mut all: Vec<String> = hosts.into_iter().map(|h| h.to_lowercase()).collect();
        all.sort();
        all.dedup();
        Self(all)
    }

    /// An http(s) URL on one of the hosts.
    pub fn allow(&self, url: &Url) -> bool {
        matches!(url.scheme(), "http" | "https")
            && url
                .host_str()
                .is_some_and(|host| self.0.iter().any(|known| known.eq_ignore_ascii_case(host)))
    }
}

/// What a page's Listings are checked against.
pub struct Contract<'a> {
    pub indexer_id: &'a IndexerId,
    pub access: &'a Access,
    pub hosts: &'a Hosts,
    /// Site category to Kind, from the script's header.
    pub categories: &'a BTreeMap<String, Kind>,
    /// A Feed page, whose Listings must carry `published_at`.
    pub feed: bool,
}

/// A page's Releases, in site order, and what the check dropped.
#[derive(Debug, Default)]
pub struct Checked {
    pub releases: Vec<Release>,
    pub dropped: Dropped,
}

impl Checked {
    /// More than half dropped: the script is out of step with its site, and what passed
    /// is likely garbage too.
    pub fn mostly_dropped(&self) -> bool {
        let dropped: u32 = self.dropped.values().sum();
        dropped as usize > self.releases.len()
    }
}

impl Contract<'_> {
    /// Each Listing as a Release, or dropped and counted by reason.
    pub fn check(&self, listings: Vec<Listing>) -> Checked {
        let mut checked = Checked::default();
        for listing in listings {
            match self.release(listing) {
                Ok(release) => checked.releases.push(release),
                Err(reason) => {
                    metrics::counter!(
                        "bowerbird_indexer_listings_dropped_total",
                        "indexer" => self.indexer_id.to_string(),
                        "reason" => reason.as_str(),
                    )
                    .increment(1);
                    *checked.dropped.entry(reason).or_default() += 1;
                }
            }
        }
        checked
    }

    fn release(&self, listing: Listing) -> Result<Release, DropReason> {
        let name = listing
            .name
            .map(|name| name.trim().to_owned())
            .filter(|name| !name.is_empty())
            .ok_or(DropReason::NoName)?;
        let link = listing
            .link
            .map(|link| link.trim().to_owned())
            .filter(|link| !link.is_empty())
            .ok_or(DropReason::NoLink)?;
        let magnet = link
            .get(..7)
            .is_some_and(|scheme| scheme.eq_ignore_ascii_case("magnet:"));
        // The host checked is the filled one's, which the fetch will reach.
        if !magnet
            && !self
                .access
                .fill_text(&link)
                .ok()
                .and_then(|filled| Url::parse(&filled).ok())
                .is_some_and(|url| self.hosts.allow(&url))
        {
            return Err(DropReason::BadLink);
        }
        let published_at = match listing.published_at {
            Some(text) => {
                let at = text
                    .trim()
                    .parse::<jiff::Timestamp>()
                    .map_err(|_| DropReason::BadPublishedAt)?;
                // Whole seconds, so the Cursor's string order is time order.
                let whole = jiff::Timestamp::from_second(at.as_second())
                    .map_err(|_| DropReason::BadPublishedAt)?;
                Some(whole.to_string())
            }
            None if self.feed => return Err(DropReason::NoPublishedAt),
            None => None,
        };
        let bytes = match listing.bytes {
            Some(bytes) => Some(
                u64::try_from(bytes)
                    .ok()
                    .filter(|&b| b > 0)
                    .ok_or(DropReason::BadBytes)?,
            ),
            None => None,
        };
        let count = |value: Option<i64>| -> Result<Option<u32>, DropReason> {
            match value {
                None => Ok(None),
                Some(..0) => Err(DropReason::BadPeers),
                Some(value) => Ok(Some(u32::try_from(value).unwrap_or(u32::MAX))),
            }
        };
        let seeders = count(listing.seeders)?;
        let leechers = count(listing.leechers)?;
        let info_url = match listing.info_url {
            Some(url) if is_http(&url) => Some(self.access.mark(&url)),
            Some(_) => return Err(DropReason::BadInfoUrl),
            None => None,
        };
        if listing
            .info_hash
            .as_deref()
            .is_some_and(|hash| hash.len() != 40 || !hash.bytes().all(|b| b.is_ascii_hexdigit()))
        {
            return Err(DropReason::BadInfoHash);
        }
        let seed_rule = listing.seed_rule.unwrap_or_default();
        let numbers = [
            listing.download_factor,
            listing.upload_factor,
            seed_rule.min_ratio,
            seed_rule.min_hours,
        ];
        if numbers
            .into_iter()
            .flatten()
            .any(|number| !number.is_finite() || number < 0.0)
        {
            return Err(DropReason::BadNumber);
        }
        let kind = listing.kind.or_else(|| {
            let category = listing.category?.into_text();
            self.categories.get(&category).copied()
        });
        let listed = listing.ids.unwrap_or_default();
        let positive = |id: Option<i64>| {
            id.and_then(|id| u64::try_from(id).ok())
                .filter(|&id| id > 0)
        };
        let site_id = listing.site_id.map(SiteText::into_text);
        Ok(Release {
            id: ReleaseId::with_site_id(self.indexer_id, &name, site_id.as_deref()),
            indexer_id: self.indexer_id.clone(),
            name,
            link: DownloadLink::marked(&link, self.access),
            bytes,
            seeders,
            peers: seeders.zip(leechers).map(|(s, l)| s.saturating_add(l)),
            published_at,
            categories: kind.map(newznab_category).into_iter().collect(),
            ids: ExternalIds {
                tmdb_id: positive(listed.tmdb_id),
                imdb_id: listed
                    .imdb_id
                    .map(SiteText::into_text)
                    .as_deref()
                    .and_then(imdb_id),
                tvdb_id: positive(listed.tvdb_id),
            },
            info_url,
        })
    }
}

fn is_http(url: &str) -> bool {
    Url::parse(url).is_ok_and(|url| matches!(url.scheme(), "http" | "https"))
}

/// Newznab's standard number for a Kind, so `Release.categories` reads the same whatever
/// the protocol.
fn newznab_category(kind: Kind) -> u32 {
    match kind {
        Kind::Film => 2000,
        Kind::Show | Kind::DailyShow => 5000,
        Kind::Anime => 5070,
    }
}
