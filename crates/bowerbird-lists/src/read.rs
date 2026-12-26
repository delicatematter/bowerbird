//! Reads a List: Plex's watchlist, Trakt's API, or a JSON list at any address. Nothing is ever
//! written there.
//!
//! - Plex: `GET /library/sections/watchlist/all` of its discover service, paged by
//!   `X-Plex-Container-Start` and `-Size`, with the account's token. Plex documents neither it nor
//!   `GET /library/metadata/<key>`, which gives the ids of an entry that comes without any.
//! - Trakt: `GET /users/<user>/watchlist/movie,show` and `/users/<user>/lists/<list>/items/movie,show`
//!   (github.com/trakt/trakt-api), paged by `page` and `limit`.
//! - An address: a JSON array whose entries name ids as public MDBList lists do, or as the custom
//!   lists people already keep for Radarr and Sonarr.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};

use bowerbird_core::title::imdb_id;
use bowerbird_core::words::UNAUTHORIZED;
use bowerbird_core::{ExternalIds, Kind};
use bowerbird_http::{
    HttpClient, HttpError, MAX_LIST_BYTES, RateLimit, RateLimitKey, read_body, refuses_the_key,
};
use bowerbird_secrets::Plaintext;
use futures::StreamExt as _;
use reqwest::header::ACCEPT;
use reqwest::{Method, RequestBuilder, Response, StatusCode};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};
use url::Url;

use crate::list::{List, ListSource};

/// Far past any list a person keeps: past it something answers without end.
const MAX_PAGES: usize = 200;
const PLEX_PAGE: usize = 100;
const TRAKT_PAGE: usize = 250;
/// Entries whose ids are asked for at once.
const AT_ONCE: usize = 8;

const PLEX: RateLimitKey = RateLimitKey::Import("Plex");
const TRAKT: RateLimitKey = RateLimitKey::Import("Trakt");
const ADDRESS: RateLimitKey = RateLimitKey::Import("Lists");

/// Where Plex and Trakt answer; a test points them at a stand-in.
#[derive(Debug, Clone)]
pub struct Addresses {
    pub plex: String,
    /// Who a Plex token belongs to.
    pub plex_account: String,
    pub trakt: String,
}

impl Default for Addresses {
    fn default() -> Self {
        Self {
            plex: "https://discover.provider.plex.tv".to_owned(),
            plex_account: "https://plex.tv".to_owned(),
            trakt: "https://api.trakt.tv".to_owned(),
        }
    }
}

/// Why a List was not read, as its row says it. It holds no address's path and no key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadError(String);

impl ReadError {
    fn unreadable() -> Self {
        Self("Not a JSON list of films and shows".to_owned())
    }
}

impl fmt::Display for ReadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<HttpError> for ReadError {
    fn from(error: HttpError) -> Self {
        Self(error.to_string())
    }
}

/// One film or show on a List.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Entry {
    pub kind: Kind,
    pub name: String,
    pub year: Option<u16>,
    pub ids: ExternalIds,
}

/// What a List holds.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Entries {
    /// Each once, with at least one id.
    pub with_ids: Vec<Entry>,
    /// Films and shows with no id Bowerbird reads.
    pub without: usize,
}

impl Entries {
    fn of(read: impl IntoIterator<Item = Option<Entry>>) -> Self {
        let mut entries = Self::default();
        let mut seen = HashSet::new();
        for entry in read {
            match entry.filter(|entry| !entry.ids.is_empty()) {
                None => entries.without += 1,
                Some(entry) => {
                    let ids = &entry.ids;
                    let key = (
                        entry.kind.is_show(),
                        ids.tmdb_id,
                        ids.imdb_id.clone(),
                        ids.tvdb_id,
                    );
                    if seen.insert(key) {
                        entries.with_ids.push(entry);
                    }
                }
            }
        }
        entries
    }

    pub(crate) fn len(&self) -> usize {
        self.with_ids.len() + self.without
    }
}

#[derive(Clone)]
pub struct Readers {
    http: HttpClient,
    addresses: Arc<Addresses>,
    /// The ids of each Plex entry asked for, by its key: they never change.
    plex_ids: Arc<Mutex<HashMap<String, ExternalIds>>>,
}

impl Readers {
    pub fn new(http: HttpClient, addresses: Addresses) -> Self {
        // Plex documents no limit; its first reading asks once for each entry.
        http.set_rate_limit(&PLEX, Some(RateLimit::per_minute(240, 60)));
        // Trakt lets one Client ID ask 500 times in five minutes.
        http.set_rate_limit(&TRAKT, Some(RateLimit::per_minute(90, 30)));
        http.set_rate_limit(&ADDRESS, Some(RateLimit::per_minute(60, 20)));
        Self {
            http,
            addresses: Arc::new(addresses),
            plex_ids: Arc::default(),
        }
    }

    /// Everything on `list`, whole or not at all. `secret` is what [`List::secret`] names.
    pub(crate) async fn read(
        &self,
        list: &List,
        secret: Option<&Plaintext>,
    ) -> Result<Entries, ReadError> {
        let unset = || ReadError(UNAUTHORIZED.to_owned());
        match list.kind {
            ListSource::PlexWatchlist => self.plex(secret.ok_or_else(unset)?).await,
            ListSource::Trakt => self.trakt(list, secret.ok_or_else(unset)?).await,
            ListSource::Address => {
                let at = list.url.as_deref().unwrap_or_default();
                let request = self
                    .http
                    .request(Method::GET, at)
                    .header(ACCEPT, "application/json");
                let entries: Vec<Map<String, Value>> =
                    json(self.answer(&ADDRESS, request).await?).await?;
                Ok(Entries::of(entries.iter().map(entry_at_address)))
            }
        }
    }

    /// How many films and shows `list` holds, in one call where its first page says so.
    pub(crate) async fn count(
        &self,
        list: &List,
        secret: Option<&Plaintext>,
    ) -> Result<usize, ReadError> {
        let unset = || ReadError(UNAUTHORIZED.to_owned());
        match list.kind {
            ListSource::PlexWatchlist => {
                let page = self.plex_page(secret.ok_or_else(unset)?, 0).await?;
                Ok(page.total_size.unwrap_or(page.entries.len()))
            }
            ListSource::Trakt => {
                let answer = self.trakt_page(list, secret.ok_or_else(unset)?, 1).await?;
                let total = header(&answer, "x-pagination-item-count");
                let entries: Vec<TraktEntry> = json(answer).await?;
                Ok(total.unwrap_or(entries.len()))
            }
            ListSource::Address => Ok(self.read(list, secret).await?.len()),
        }
    }

    /// The Plex account `token` signs in as.
    pub async fn plex_account(&self, token: &Plaintext) -> Result<String, ReadError> {
        #[derive(Deserialize)]
        struct Account {
            uuid: String,
        }
        let at = format!("{}/api/v2/user", self.addresses.plex_account);
        let answer = self.answer(&PLEX, self.plex_request(&at, token)).await?;
        Ok(json::<Account>(answer).await?.uuid)
    }

    async fn plex(&self, token: &Plaintext) -> Result<Entries, ReadError> {
        let mut listed = Vec::new();
        for _ in 0..MAX_PAGES {
            let page = self.plex_page(token, listed.len()).await?;
            let read = page.entries.len();
            listed.extend(page.entries);
            let done = page
                .total_size
                .map_or(read < PLEX_PAGE, |total| listed.len() >= total);
            if read == 0 || done {
                break;
            }
        }
        let entries: Vec<Result<Option<Entry>, ReadError>> = futures::stream::iter(listed)
            .map(|entry| async move {
                let Some(kind) = kind_of(&entry.kind) else {
                    return Ok(None);
                };
                let mut ids = ids_of(&entry.guids);
                if ids.is_empty() {
                    ids = self.plex_ids(token, &entry.rating_key).await?;
                }
                Ok(Some(Entry {
                    kind,
                    name: entry.title,
                    year: entry.year,
                    ids,
                }))
            })
            .buffered(AT_ONCE)
            .collect()
            .await;
        Ok(Entries::of(
            entries.into_iter().collect::<Result<Vec<_>, _>>()?,
        ))
    }

    async fn plex_page(&self, token: &Plaintext, start: usize) -> Result<PlexEntries, ReadError> {
        let at = format!("{}/library/sections/watchlist/all", self.addresses.plex);
        let request = self.plex_request(&at, token).query(&[
            ("includeGuids", "1".to_owned()),
            ("X-Plex-Container-Start", start.to_string()),
            ("X-Plex-Container-Size", PLEX_PAGE.to_string()),
        ]);
        let page: PlexAnswer = json(self.answer(&PLEX, request).await?).await?;
        Ok(page.container)
    }

    /// The ids of one entry; none for one Plex no longer has.
    async fn plex_ids(&self, token: &Plaintext, key: &str) -> Result<ExternalIds, ReadError> {
        let kept = || self.plex_ids.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(ids) = kept().get(key) {
            return Ok(ids.clone());
        }
        // One segment, whatever a key holds.
        let mut at = Url::parse(&self.addresses.plex).map_err(|_| ReadError::unreadable())?;
        if let Ok(mut path) = at.path_segments_mut() {
            path.pop_if_empty().extend(["library", "metadata", key]);
        }
        let request = self.plex_request(at.as_str(), token);
        let answer = self.http.send_limited(&PLEX, request).await?;
        if answer.status() == StatusCode::NOT_FOUND {
            return Ok(ExternalIds::default());
        }
        let page: PlexAnswer = json(succeeded(answer)?).await?;
        let ids = page
            .container
            .entries
            .first()
            .map(|entry| ids_of(&entry.guids))
            .unwrap_or_default();
        // Without any it is asked again: Plex adds them to a new title later.
        if !ids.is_empty() {
            kept().insert(key.to_owned(), ids.clone());
        }
        Ok(ids)
    }

    /// Follows no redirect: one could take the token to another host.
    fn plex_request(&self, at: &str, token: &Plaintext) -> RequestBuilder {
        (self.http.request_unfollowed(Method::GET, at))
            .header("X-Plex-Token", token.expose())
            .header("X-Plex-Client-Identifier", "bowerbird")
            .header(ACCEPT, "application/json")
    }

    async fn trakt(&self, list: &List, client_id: &Plaintext) -> Result<Entries, ReadError> {
        let mut entries = Vec::new();
        for page in 1..=MAX_PAGES {
            let answer = self.trakt_page(list, client_id, page).await?;
            let pages = header(&answer, "x-pagination-page-count");
            let read: Vec<TraktEntry> = json(answer).await?;
            let last = pages.map_or(read.len() < TRAKT_PAGE, |pages| page >= pages);
            let none = read.is_empty();
            entries.extend(read.into_iter().map(TraktEntry::entry));
            if none || last {
                break;
            }
        }
        Ok(Entries::of(entries))
    }

    async fn trakt_page(
        &self,
        list: &List,
        client_id: &Plaintext,
        page: usize,
    ) -> Result<Response, ReadError> {
        let mut at = Url::parse(&self.addresses.trakt).map_err(|_| ReadError::unreadable())?;
        if let Ok(mut path) = at.path_segments_mut() {
            path.pop_if_empty()
                .extend(["users", list.user.as_deref().unwrap_or_default()]);
            match list.list.as_deref().filter(|name| !name.is_empty()) {
                Some(name) => path.extend(["lists", name, "items"]),
                None => path.push("watchlist"),
            };
            path.push("movie,show");
        }
        let request = (self.http.request_unfollowed(Method::GET, at.as_str()))
            .query(&[("page", page), ("limit", TRAKT_PAGE)])
            .header("trakt-api-version", "2")
            .header("trakt-api-key", client_id.expose())
            .header(ACCEPT, "application/json");
        self.answer(&TRAKT, request).await
    }

    async fn answer(
        &self,
        key: &RateLimitKey,
        request: RequestBuilder,
    ) -> Result<Response, ReadError> {
        succeeded(self.http.send_limited(key, request).await?)
    }
}

fn succeeded(answer: Response) -> Result<Response, ReadError> {
    let status = answer.status();
    if refuses_the_key(status) {
        return Err(ReadError(UNAUTHORIZED.to_owned()));
    }
    if status == StatusCode::NOT_FOUND {
        return Err(ReadError("No such list".to_owned()));
    }
    if !status.is_success() {
        return Err(HttpError::answered(&answer).into());
    }
    Ok(answer)
}

/// Not serde's words: they may quote the answer.
async fn json<T: DeserializeOwned>(answer: Response) -> Result<T, ReadError> {
    let body = read_body(answer, MAX_LIST_BYTES).await?;
    serde_json::from_slice(&body).map_err(|_| ReadError::unreadable())
}

fn header(answer: &Response, name: &str) -> Option<usize> {
    answer.headers().get(name)?.to_str().ok()?.parse().ok()
}

fn kind_of(word: &str) -> Option<Kind> {
    match word.to_ascii_lowercase().as_str() {
        "movie" | "film" => Some(Kind::Film),
        "show" | "series" | "tv" => Some(Kind::Show),
        _ => None,
    }
}

#[derive(Deserialize)]
struct PlexAnswer {
    #[serde(rename = "MediaContainer")]
    container: PlexEntries,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PlexEntries {
    #[serde(rename = "Metadata", default)]
    entries: Vec<PlexEntry>,
    total_size: Option<usize>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PlexEntry {
    #[serde(default)]
    rating_key: String,
    #[serde(rename = "type", default)]
    kind: String,
    #[serde(default)]
    title: String,
    year: Option<u16>,
    #[serde(rename = "Guid", default)]
    guids: Vec<Guid>,
}

#[derive(Deserialize)]
struct Guid {
    id: String,
}

/// From `tmdb://603` and the like.
fn ids_of(guids: &[Guid]) -> ExternalIds {
    let mut ids = ExternalIds::default();
    for guid in guids {
        match guid.id.split_once("://") {
            Some(("tmdb", id)) => ids.tmdb_id = id.parse().ok(),
            Some(("imdb", id)) => ids.imdb_id = imdb_id(id),
            Some(("tvdb", id)) => ids.tvdb_id = id.parse().ok(),
            _ => {}
        }
    }
    ids
}

#[derive(Deserialize)]
struct TraktEntry {
    #[serde(rename = "type", default)]
    kind: String,
    movie: Option<TraktTitle>,
    show: Option<TraktTitle>,
}

#[derive(Deserialize)]
struct TraktTitle {
    #[serde(default)]
    title: Option<String>,
    year: Option<u16>,
    #[serde(default)]
    ids: TraktIds,
}

#[derive(Default, Deserialize)]
struct TraktIds {
    tmdb: Option<u64>,
    imdb: Option<String>,
    tvdb: Option<u64>,
}

impl TraktEntry {
    fn entry(self) -> Option<Entry> {
        let kind = kind_of(&self.kind)?;
        let title = match kind {
            Kind::Film => self.movie,
            Kind::Show => self.show,
        }?;
        Some(Entry {
            kind,
            name: title.title.unwrap_or_default(),
            year: title.year,
            ids: ExternalIds {
                tmdb_id: title.ids.tmdb.filter(|id| *id > 0),
                imdb_id: title.ids.imdb.as_deref().and_then(imdb_id),
                tvdb_id: title.ids.tvdb.filter(|id| *id > 0),
            },
        })
    }
}

/// An entry of a JSON list, its keys in any case. `id` is a TMDB id, as MDBList and the lists kept
/// for Radarr give it. One that says neither film nor show is a film where it has `id`, and a show
/// where it has a TheTVDB id, as the lists kept for Radarr and for Sonarr are.
fn entry_at_address(entry: &Map<String, Value>) -> Option<Entry> {
    let field = |names: &[&str]| {
        names.iter().find_map(|name| {
            let (_, value) = entry
                .iter()
                .find(|(key, _)| key.eq_ignore_ascii_case(name))?;
            Some(value).filter(|value| !value.is_null())
        })
    };
    let text = |names: &[&str]| field(names).and_then(Value::as_str).map(str::trim);
    let number = |names: &[&str]| {
        let value = field(names)?;
        let number = value
            .as_u64()
            .or_else(|| value.as_str()?.trim().parse().ok())?;
        (number > 0).then_some(number)
    };
    let tmdb_id = number(&["tmdb_id", "tmdbid", "tmdb"]);
    let own_id = number(&["id"]);
    let ids = ExternalIds {
        tmdb_id: tmdb_id.or(own_id),
        imdb_id: text(&["imdb_id", "imdbid", "imdb"]).and_then(imdb_id),
        tvdb_id: number(&["tvdb_id", "tvdbid", "tvdb"]),
    };
    let kind = match text(&["mediatype", "media_type", "type"]) {
        Some(word) => kind_of(word)?,
        None if own_id.is_some() => Kind::Film,
        None if ids.tvdb_id.is_some() => Kind::Show,
        None => return None,
    };
    Some(Entry {
        kind,
        name: text(&["title", "name"]).unwrap_or_default().to_owned(),
        year: number(&["release_year", "year"]).and_then(|year| year.try_into().ok()),
        ids,
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn read(list: Value) -> Entries {
        let list: Vec<Map<String, Value>> = serde_json::from_value(list).unwrap();
        Entries::of(list.iter().map(entry_at_address))
    }

    fn entry(
        kind: Kind,
        name: &str,
        year: Option<u16>,
        ids: (Option<u64>, Option<&str>, Option<u64>),
    ) -> Entry {
        let (tmdb_id, imdb_id, tvdb_id) = ids;
        Entry {
            kind,
            name: name.to_owned(),
            year,
            ids: ExternalIds {
                tmdb_id,
                imdb_id: imdb_id.map(str::to_owned),
                tvdb_id,
            },
        }
    }

    /// An MDBList list: its `id` is TMDB's, and `mediatype` tells a film from a show.
    #[test]
    fn an_address_reads_the_mdblist_form() {
        let list = json!([
            {"id": 900001, "rank": 1, "adult": 0, "title": "Harbor Film", "tvdbid": null,
                "imdb_id": "tt9000001", "mediatype": "movie", "release_year": 2000},
            {"id": 900002, "rank": 2, "adult": 0, "title": "Lantern Show", "tvdbid": 800002,
                "imdb_id": "tt9000002", "mediatype": "show", "release_year": 2013},
            {"id": 900001, "rank": 3, "adult": 0, "title": "Harbor Film", "tvdbid": null,
                "imdb_id": "tt9000001", "mediatype": "movie", "release_year": 2000},
            {"id": null, "rank": 4, "title": "No Ids", "mediatype": "movie"},
        ]);
        let harbor = entry(
            Kind::Film,
            "Harbor Film",
            Some(2000),
            (Some(900_001), Some("tt9000001"), None),
        );
        let lantern = entry(
            Kind::Show,
            "Lantern Show",
            Some(2013),
            (Some(900_002), Some("tt9000002"), Some(800_002)),
        );
        assert_eq!(
            read(list),
            Entries {
                with_ids: vec![harbor, lantern],
                without: 1
            }
        );
    }

    /// The lists people keep for Radarr hold films by `id`, and for Sonarr shows by `TvdbId`.
    #[test]
    fn an_address_without_a_kind_reads_the_radarr_and_sonarr_forms() {
        let list = json!([
            {"id": 900001, "title": "Harbor Film"},
            {"Title": "Lantern Show", "TvdbId": "800002"},
            {"title": "Neither", "imdb_id": "tt9000003"},
            {"id": 900004, "mediatype": "person"},
        ]);
        let harbor = entry(Kind::Film, "Harbor Film", None, (Some(900_001), None, None));
        let lantern = entry(
            Kind::Show,
            "Lantern Show",
            None,
            (None, None, Some(800_002)),
        );
        assert_eq!(
            read(list),
            Entries {
                with_ids: vec![harbor, lantern],
                without: 2
            }
        );
    }
}
