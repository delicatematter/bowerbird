//! The contract: what a site's answer must become before Bowerbird judges it.

use std::collections::{BTreeMap, HashSet};

use bowerbird_core::id::{IndexerId, ReleaseId};
use bowerbird_core::plugin::{DropReason, Dropped};
use bowerbird_core::title::imdb_id;
use bowerbird_core::{
    Access, DownloadLink, ExternalIds, InfoHash, Language, MAGNET_PLAIN, Release, SecretMarker,
    date, invisible, mark_unlisted,
};
use bowerbird_http::link_may_leave;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use url::Url;

use crate::variable::USERNAME;

/// One release as a site reports it. Read with unknown fields refused, so a misspelled
/// field fails the page instead of passing as absent. Every field is optional here: the
/// contract check, not serde, drops a listing that lacks a required one.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Listing {
    #[serde(default)]
    pub name: Option<String>,
    /// A magnet or an http(s) URL. May hold secret markers, on the indexer's hosts alone.
    #[serde(default)]
    pub link: Option<String>,
    /// The site's own torrent id; joins the release id (rule C).
    #[serde(default)]
    pub site_id: Option<SiteText>,
    #[serde(default)]
    pub bytes: Option<i64>,
    /// Absent is unknown, `0` is none; never defaulted.
    #[serde(default)]
    pub seeders: Option<i64>,
    #[serde(default)]
    pub leechers: Option<i64>,
    /// RFC 3339. Required on a feed page: the cursor stops on it.
    #[serde(default)]
    pub published_at: Option<String>,
    #[serde(default)]
    pub ids: Option<ListingIds>,
    #[serde(default)]
    pub info_url: Option<String>,
    /// 40 hex digits: the v1 info hash, or the v2 one cut to 20 bytes. A fetched torrent
    /// file whose hash differs refuses the release.
    #[serde(default)]
    pub info_hash: Option<String>,
    /// The audio language the site's category states, such as a dubbed-audio category's.
    /// Leave it out when the category says nothing of the audio. A release holds it beside
    /// the languages its name states. `not_english` for a category that says only that.
    #[serde(default)]
    pub language: Option<Language>,
    /// The site's category it is listed under, as the site names it, such as `film_hun`.
    #[serde(default)]
    pub category: Option<String>,
}

/// What one site response yields. `next` is handed back unchanged as the next page's
/// `next`; absent means no more pages.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ListingPage {
    pub listings: Vec<Listing>,
    #[serde(default)]
    pub next: Option<serde_json::Value>,
    /// Only for a `capabilities_request`: the value of each `found` variable the site tells.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub found: BTreeMap<String, String>,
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

/// `0` or `tt0` is absent.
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

/// The only addresses an Indexer's requests, and its links that hold a key, may reach: its
/// Adapter's hosts and its own `url`. The hosts are lowercased.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Hosts {
    hosts: Vec<String>,
    own: Option<Url>,
    /// No link leaves them, with or without a key.
    keep_links: bool,
}

impl Hosts {
    pub fn new(hosts: impl IntoIterator<Item = String>) -> Self {
        let mut hosts: Vec<String> = hosts.into_iter().map(|h| h.to_lowercase()).collect();
        hosts.sort();
        hosts.dedup();
        Self {
            hosts,
            ..Self::default()
        }
    }

    /// Also `url`: its host, scheme and port.
    pub fn with_own(self, url: Url) -> Self {
        let own = url.host_str().map(str::to_owned);
        Self {
            own: Some(url),
            keep_links: self.keep_links,
            ..Self::new(self.hosts.into_iter().chain(own))
        }
    }

    /// For a Tracker with a proxy, which looks names up itself: Bowerbird cannot check the
    /// address a link elsewhere reaches.
    pub fn keeping_links(self, keep_links: bool) -> Self {
        Self { keep_links, ..self }
    }

    /// The scheme, host and port of `url`: https on its usual port on any of the hosts, plain
    /// http only where the Tracker's `url` is plain http, another port only as in that `url`.
    ///
    /// The address a host resolves to is not checked: a Tracker may sit at home, and over
    /// https a name pointed at an inside machine fails the certificate check.
    pub fn allow(&self, url: &Url) -> bool {
        let own = self.own.as_ref();
        self.knows(url)
            && (own.is_some_and(|own| own.origin() == url.origin())
                || url.port().is_none()
                    && (url.scheme() == "https" || own.is_some_and(|own| own.scheme() == "http")))
    }

    /// On the Tracker's own host, at another scheme or port than its `url` has. A Secret was
    /// saved for that `url`, so a request here carries none.
    pub fn off_own_address(&self, url: &Url) -> bool {
        (self.own.as_ref())
            .is_some_and(|own| own.host_str() == url.host_str() && own.origin() != url.origin())
    }

    /// The addresses these reach and `other` does not. Another own address counts, also where
    /// `other` may ask it without a Secret.
    pub fn beyond(&self, other: &Self) -> Vec<String> {
        let same = |own: &Url| (other.own.as_ref()).is_some_and(|o| o.origin() == own.origin());
        let own = (self.own.iter())
            .filter(|own| !same(own))
            .map(|own| own.origin().ascii_serialization());
        let own_host = self.own.as_ref().and_then(Url::host_str);
        (self.hosts.iter())
            .filter(|host| own_host != Some(host.as_str()) && !other.hosts.contains(host))
            .cloned()
            .chain(own)
            .collect()
    }

    pub fn names(&self) -> &[String] {
        &self.hosts
    }

    /// On one of the hosts, at any port. Enough for a magnet's tracker: announce ports vary,
    /// and the Download client calls it, not Bowerbird.
    fn knows(&self, url: &Url) -> bool {
        matches!(url.scheme(), "http" | "https")
            && url.host_str().is_some_and(|host| {
                (self.hosts.iter()).any(|known| known.eq_ignore_ascii_case(host))
            })
    }
}

/// Far past any real release name, which is also a file name.
const MAX_NAME_CHARS: usize = 1_000;
/// Room for a magnet with dozens of trackers.
const MAX_LINK_BYTES: usize = 8_192;

/// Far past any real category's name.
const MAX_CATEGORY_CHARS: usize = 200;

/// What a page's Listings are checked against.
pub struct Contract<'a> {
    pub indexer_id: &'a IndexerId,
    pub access: &'a Access,
    pub hosts: &'a Hosts,
    /// The Adapter's `plain_params`: query parameters its links may carry as they came.
    pub plain_params: &'a [String],
    /// The Adapter's `added_dub`.
    pub added_dub: Option<Language>,
    /// A Feed page, whose Listings must carry `published_at`.
    pub feed: bool,
    /// Drops count in `bowerbird_indexer_listings_dropped_total`; a test on recorded
    /// responses must not read as the Indexer's site.
    pub counted: bool,
}

/// The share of a page's Listings the check may drop before the page fails and its
/// Indexer is failing. A few odd Listings are the site's; past half, the Adapter reads the
/// site wrong and what passed is likely garbage too.
pub const MOSTLY_DROPPED: f64 = 0.5;

/// More than [`MOSTLY_DROPPED`] of a page's Listings dropped.
pub(crate) fn mostly_dropped(dropped: u32, kept: u32) -> bool {
    f64::from(dropped) > MOSTLY_DROPPED * f64::from(dropped.saturating_add(kept))
}

/// A page's Releases, in site order, and what the check dropped.
#[derive(Debug, Default)]
pub struct Checked {
    pub releases: Vec<Release>,
    /// Of `releases`, those the site dates ahead of now.
    pub ahead: HashSet<ReleaseId>,
    pub dropped: Dropped,
    /// Each Listing in site order: what was read, and why it was dropped.
    pub listings: Vec<ListingReport>,
}

impl Checked {
    /// More than [`MOSTLY_DROPPED`] of its Listings dropped.
    pub fn mostly_dropped(&self) -> bool {
        let kept = u32::try_from(self.releases.len()).unwrap_or(u32::MAX);
        mostly_dropped(self.dropped.values().sum(), kept)
    }

    /// The first dropped Listing's reason, field and value, for an error message.
    pub fn first_drop(&self) -> Option<&ListingDrop> {
        self.listings
            .iter()
            .find_map(|listing| listing.dropped.as_ref())
    }
}

/// What the contract made of one listing: the fields it gave, and why it was dropped.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct ListingReport {
    pub name: Option<String>,
    /// The listing fields the adapter filled, e.g. `ids.imdb_id`.
    pub read: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dropped: Option<ListingDrop>,
}

/// The field that dropped a listing and its value, secrets as markers.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct ListingDrop {
    pub reason: DropReason,
    pub field: String,
    /// Absent when the field was missing.
    pub value: Option<String>,
}

impl std::fmt::Display for ListingDrop {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.value {
            Some(value) => write!(f, "{} {}: {value:?}", self.reason.as_str(), self.field),
            None => write!(f, "{} {}: missing", self.reason.as_str(), self.field),
        }
    }
}

impl ListingDrop {
    fn new(reason: DropReason, field: &str, value: Option<String>) -> Self {
        Self {
            reason,
            field: field.to_owned(),
            value,
        }
    }
}

impl Listing {
    /// The fields given, as `indexer_test` names them.
    fn read(&self) -> Vec<String> {
        let ids = self.ids.clone().unwrap_or_default();
        [
            ("name", self.name.is_some()),
            ("link", self.link.is_some()),
            ("site_id", self.site_id.is_some()),
            ("bytes", self.bytes.is_some()),
            ("seeders", self.seeders.is_some()),
            ("leechers", self.leechers.is_some()),
            ("published_at", self.published_at.is_some()),
            ("ids.imdb_id", ids.imdb_id.is_some()),
            ("ids.tmdb_id", ids.tmdb_id.is_some()),
            ("ids.tvdb_id", ids.tvdb_id.is_some()),
            ("info_url", self.info_url.is_some()),
            ("info_hash", self.info_hash.is_some()),
            ("language", self.language.is_some()),
            ("category", self.category.is_some()),
        ]
        .into_iter()
        .filter(|(_, given)| *given)
        .map(|(field, _)| field.to_owned())
        .collect()
    }
}

impl Contract<'_> {
    /// Each Listing as a Release, or dropped and counted by reason.
    pub fn check(&self, listings: Vec<Listing>) -> Checked {
        let mut checked = Checked::default();
        // A Release's name shows the user name where the site's own name holds it.
        let in_names = self.access.clone().without(USERNAME);
        for listing in listings {
            let mut report = ListingReport {
                name: (listing.name.as_deref())
                    .map(|name| in_names.mark(name).chars().take(MAX_NAME_CHARS).collect()),
                read: listing.read(),
                dropped: None,
            };
            let ahead = (listing.published_at.as_deref())
                .and_then(|text| text.trim().parse::<jiff::Timestamp>().ok())
                .is_some_and(|at| at.as_second() > date::now_seconds());
            match self.release(listing) {
                Ok(release) => {
                    if ahead {
                        checked.ahead.insert(release.id.clone());
                    }
                    checked.releases.push(release);
                }
                Err(dropped) => {
                    if self.counted {
                        metrics::counter!(
                            "bowerbird_indexer_listings_dropped_total",
                            "indexer" => self.indexer_id.to_string(),
                            "reason" => dropped.reason.as_str(),
                        )
                        .increment(1);
                    }
                    *checked.dropped.entry(dropped.reason).or_default() += 1;
                    report.dropped = Some(dropped);
                }
            }
            checked.listings.push(report);
        }
        checked
    }

    /// A magnet is never fetched, so no host check meets it, but its markers are filled
    /// before the download client announces it. A marker may sit only in a `tr=` tracker
    /// on the Hosts: anywhere else it would hand the value to whoever the page named. The
    /// user name may also be a word of the Release's name in `dn`, or letters of its hash.
    fn magnet_keeps_markers_home(&self, link: &str) -> bool {
        let link = self.access.mark(link);
        let (head, query) = link.split_once('?').unwrap_or((&link, ""));
        let marked = |text: &str| SecretMarker::names_in(text).next().is_some();
        let keys = self.access.clone().without(USERNAME);
        !marked(head)
            && query.split('&').filter(|pair| marked(pair)).all(|pair| {
                let filled = self.access.fill_text(pair).unwrap_or_default();
                let plain =
                    (filled.split_once('=')).is_some_and(|(name, _)| MAGNET_PLAIN.contains(&name));
                if plain && !marked(&keys.mark(&filled)) {
                    return true;
                }
                url::form_urlencoded::parse(filled.as_bytes())
                    .next()
                    .is_some_and(|(name, tracker)| {
                        // Clients differ on where the host ends once a `#` follows.
                        name == "tr"
                            && !tracker.contains('#')
                            && Url::parse(&tracker).is_ok_and(|url| self.hosts.knows(&url))
                    })
            })
    }

    fn release(&self, listing: Listing) -> Result<Release, ListingDrop> {
        let marked = |text: &str| Some(self.access.mark(text));
        let name = listing
            .name
            .map(|name| clean_name(&name))
            .filter(|name| !name.is_empty())
            .ok_or_else(|| ListingDrop::new(DropReason::NoName, "name", None))?;
        if name.chars().nth(MAX_NAME_CHARS).is_some() {
            let why = format!("over {MAX_NAME_CHARS} characters");
            return Err(ListingDrop::new(DropReason::BadName, "name", Some(why)));
        }
        let link = listing
            .link
            .map(|link| link.trim().to_owned())
            .filter(|link| !link.is_empty())
            .ok_or_else(|| ListingDrop::new(DropReason::NoLink, "link", None))?;
        if link.len() > MAX_LINK_BYTES {
            let why = format!("over {MAX_LINK_BYTES} bytes");
            return Err(ListingDrop::new(DropReason::BadLink, "link", Some(why)));
        }
        let link = self.access.mark(&link);
        let (unlisted, names) = mark_unlisted(&link, self.plain_params);
        if !names.is_empty() {
            return Err(ListingDrop::new(
                DropReason::BadLink,
                "link",
                Some(unlisted),
            ));
        }
        let magnet = link
            .get(..7)
            .is_some_and(|scheme| scheme.eq_ignore_ascii_case("magnet:"));
        // The host checked is the filled one's, which the fetch will reach.
        let allowed = if magnet {
            self.magnet_keeps_markers_home(&link)
        } else {
            let keyed = SecretMarker::names_in(&link).next().is_some();
            (self.access.fill_text(&link).ok())
                .and_then(|filled| Url::parse(&filled).ok())
                .is_some_and(|url| {
                    if self.hosts.allow(&url) {
                        !(keyed && self.hosts.off_own_address(&url))
                    } else {
                        !keyed && !self.hosts.keep_links && link_may_leave(&url, self.access)
                    }
                })
        };
        // qBittorrent takes one link per line.
        if !allowed || link.contains(char::is_control) {
            return Err(ListingDrop::new(DropReason::BadLink, "link", marked(&link)));
        }
        let published_at = match listing.published_at {
            Some(text) => {
                let bad =
                    || ListingDrop::new(DropReason::BadPublishedAt, "published_at", marked(&text));
                let at = text.trim().parse::<jiff::Timestamp>().map_err(|_| bad())?;
                // Whole seconds, so the Cursor's string order is time order. A date ahead of
                // now is now: the wait for a better Release counts from it.
                let second = at.as_second().min(date::now_seconds());
                let whole = jiff::Timestamp::from_second(second).map_err(|_| bad())?;
                Some(whole.to_string())
            }
            None if self.feed => {
                return Err(ListingDrop::new(
                    DropReason::NoPublishedAt,
                    "published_at",
                    None,
                ));
            }
            None => None,
        };
        let bytes =
            match listing.bytes {
                Some(bytes) => Some(u64::try_from(bytes).ok().filter(|&b| b > 0).ok_or_else(
                    || ListingDrop::new(DropReason::BadBytes, "bytes", Some(bytes.to_string())),
                )?),
                None => None,
            };
        let count = |field: &str, value: Option<i64>| -> Result<Option<u32>, ListingDrop> {
            match value {
                None => Ok(None),
                Some(negative @ ..0) => Err(ListingDrop::new(
                    DropReason::BadPeers,
                    field,
                    Some(negative.to_string()),
                )),
                Some(value) => Ok(Some(u32::try_from(value).unwrap_or(u32::MAX))),
            }
        };
        let seeders = count("seeders", listing.seeders)?;
        let leechers = count("leechers", listing.leechers)?;
        let info_url = match listing.info_url.map(|url| self.access.mark(&url)) {
            Some(url) if url.len() > MAX_LINK_BYTES => {
                let why = format!("over {MAX_LINK_BYTES} bytes");
                return Err(ListingDrop::new(
                    DropReason::BadInfoUrl,
                    "info_url",
                    Some(why),
                ));
            }
            Some(url) => {
                let (unlisted, names) = mark_unlisted(&url, self.plain_params);
                if !names.is_empty() || !is_http(&url) {
                    return Err(ListingDrop::new(
                        DropReason::BadInfoUrl,
                        "info_url",
                        Some(unlisted),
                    ));
                }
                // A person opens it, so one off the Hosts is left out.
                (self.access.fill_text(&url).ok())
                    .and_then(|filled| Url::parse(&filled).ok())
                    .is_some_and(|filled| self.hosts.knows(&filled))
                    .then_some(url)
            }
            None => None,
        };
        let info_hash = match listing.info_hash.as_deref() {
            Some(hex) => Some(hex.parse::<InfoHash>().map_err(|_| {
                ListingDrop::new(DropReason::BadInfoHash, "info_hash", marked(hex))
            })?),
            None => None,
        };
        let listed = listing.ids.unwrap_or_default();
        let positive = |id: Option<i64>| {
            id.and_then(|id| u64::try_from(id).ok())
                .filter(|&id| id > 0)
        };
        // Left out whole: cut, two torrents could share one.
        let site_id = (listing.site_id.map(SiteText::into_text))
            .filter(|site_id| site_id.len() <= MAX_LINK_BYTES);
        let category = (listing.category).map(|category| {
            (category.chars().filter(|c| !c.is_control()))
                .take(MAX_CATEGORY_CHARS)
                .collect()
        });
        Ok(Release {
            id: ReleaseId::with_site_id(self.indexer_id, &name, site_id.as_deref()),
            indexer_id: self.indexer_id.clone(),
            name,
            link: DownloadLink::marked(&link, self.access),
            bytes,
            seeders,
            peers: seeders.zip(leechers).map(|(s, l)| s.saturating_add(l)),
            published_at,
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
            info_hash,
            category_language: listing.language,
            added_dub: self.added_dub,
            category,
            site_id,
        })
    }
}

fn is_http(url: &str) -> bool {
    Url::parse(url).is_ok_and(|url| matches!(url.scheme(), "http" | "https"))
}

/// A name as a person reads it: one line, with nothing that hides or turns the text around it.
fn clean_name(name: &str) -> String {
    let shown: String = (name.chars())
        .map(|c| if c.is_control() { ' ' } else { c })
        .filter(|c| !invisible(*c))
        .collect();
    shown.trim().to_owned()
}
