//! TheTVDB's JSON, read into the crossing types. Only the fields we use; serde skips the
//! rest. Any field may be missing or `null`, so each is an `Option` or defaults.

use std::collections::HashMap;

use bowerbird_metadata_types::date::{day, year};
use bowerbird_metadata_types::language::Language;
use bowerbird_metadata_types::metadata::{
    EpisodeOrder, EpisodeOrderName, OrderedEpisode, PartMetadata, ReleaseDates, ShowStatus,
    TitleFacts, TitleMetadata,
};
use bowerbird_metadata_types::title::{ExternalIds, Kind, aliases, non_empty, original_name};
use serde::{Deserialize, Deserializer};

use crate::codes;

/// TheTVDB's three-letter code for English: the language a name is read in.
pub const ENGLISH: &str = "eng";

/// Every answer wraps its data.
#[derive(Debug, Deserialize)]
pub struct Answer<T> {
    pub data: T,
    #[serde(default)]
    pub links: Option<Links>,
}

#[derive(Debug, Deserialize)]
pub struct Links {
    /// The next page's URL; absent or `null` on the last.
    #[serde(default)]
    pub next: Option<String>,
}

impl<T> Answer<T> {
    pub fn has_next(&self) -> bool {
        self.links
            .as_ref()
            .and_then(|links| links.next.as_deref())
            .is_some_and(|next| !next.is_empty())
    }
}

/// `POST /login`.
#[derive(Debug, Deserialize)]
pub struct SignedIn {
    pub token: String,
}

/// `GET /search?type=series`: a show without episodes.
#[derive(Debug, Deserialize)]
pub struct SearchResult {
    /// Digits, as a string.
    pub tvdb_id: String,
    pub name: String,
    #[serde(default)]
    pub year: Option<String>,
    #[serde(default)]
    pub first_air_time: Option<String>,
    #[serde(default)]
    pub overview: Option<String>,
    /// By three-letter language code.
    #[serde(default, deserialize_with = "or_default")]
    pub overviews: HashMap<String, String>,
    #[serde(default, deserialize_with = "or_default")]
    pub translations: HashMap<String, String>,
    #[serde(default, deserialize_with = "or_default")]
    pub aliases: Vec<String>,
    #[serde(default)]
    pub image_url: Option<String>,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub network: Option<String>,
    #[serde(default, deserialize_with = "or_default")]
    pub genres: Vec<String>,
    #[serde(default)]
    pub primary_language: Option<String>,
    /// ISO 3166-1 alpha-3, lowercase.
    #[serde(default)]
    pub country: Option<String>,
    #[serde(default, deserialize_with = "or_default")]
    pub remote_ids: Vec<RemoteId>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteId {
    pub id: String,
    #[serde(default)]
    pub source_name: Option<String>,
}

/// `GET /search/remoteid/{id}`: one entry per kind of record that has the id.
#[derive(Debug, Deserialize)]
pub struct ByRemoteId {
    #[serde(default)]
    pub series: Option<SeriesId>,
}

/// Also `GET /series/slug/{slug}`, whose record holds more than the id.
#[derive(Debug, Deserialize)]
pub struct SeriesId {
    pub id: u64,
}

/// `GET /series/{id}/extended?meta=translations&short=true`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Series {
    pub id: u64,
    pub name: String,
    #[serde(default)]
    pub year: Option<String>,
    #[serde(default)]
    pub first_aired: Option<String>,
    #[serde(default)]
    pub overview: Option<String>,
    /// The poster's URL.
    #[serde(default)]
    pub image: Option<String>,
    #[serde(default)]
    pub status: Option<Named>,
    #[serde(default)]
    pub original_network: Option<Named>,
    #[serde(default)]
    pub latest_network: Option<Named>,
    #[serde(default, deserialize_with = "or_default")]
    pub genres: Vec<Named>,
    #[serde(default, deserialize_with = "or_default")]
    pub aliases: Vec<Alias>,
    #[serde(default, deserialize_with = "or_default")]
    pub remote_ids: Vec<RemoteId>,
    /// Minutes.
    #[serde(default)]
    pub average_runtime: Option<u32>,
    /// ISO 639-2, e.g. `eng`.
    #[serde(default)]
    pub original_language: Option<String>,
    /// ISO 3166-1 alpha-3, lowercase.
    #[serde(default)]
    pub original_country: Option<String>,
    /// Every order's seasons: which orders the show has.
    #[serde(default, deserialize_with = "or_default")]
    pub seasons: Vec<Season>,
    #[serde(default)]
    pub translations: Option<Translations>,
}

#[derive(Debug, Deserialize)]
pub struct Named {
    pub name: String,
}

#[derive(Debug, Deserialize)]
pub struct Alias {
    pub name: String,
}

#[derive(Debug, Deserialize)]
pub struct Season {
    #[serde(rename = "type", default)]
    pub season_type: Option<SeasonType>,
}

#[derive(Debug, Deserialize)]
pub struct SeasonType {
    /// `official`, `dvd`, `absolute`, `alternate`, `regional`, `altdvd` or `alttwo`.
    #[serde(rename = "type")]
    pub name: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Translations {
    #[serde(default, deserialize_with = "or_default")]
    pub name_translations: Vec<Translation>,
    #[serde(default, deserialize_with = "or_default")]
    pub overview_translations: Vec<Translation>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Translation {
    pub language: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub overview: Option<String>,
    /// An alias in that language, listed beside the language's name.
    #[serde(default)]
    pub is_alias: bool,
}

/// `GET /series/{id}/episodes/{season-type}`: one page.
#[derive(Debug, Deserialize)]
pub struct EpisodePage {
    #[serde(default, deserialize_with = "or_default")]
    pub episodes: Vec<Episode>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Episode {
    pub id: u64,
    /// `null` in either skips the episode, not the show.
    #[serde(default)]
    pub season_number: Option<u32>,
    #[serde(default)]
    pub number: Option<u32>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub aired: Option<String>,
    /// Minutes.
    #[serde(default)]
    pub runtime: Option<u32>,
    #[serde(default)]
    pub absolute_number: Option<u32>,
}

/// `null` reads as empty, as a missing field does.
fn or_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
}

/// The path segment TheTVDB names an order by; the aired order is `official`.
pub fn season_type(order: EpisodeOrderName) -> &'static str {
    match order {
        EpisodeOrderName::Dvd => "dvd",
        EpisodeOrderName::Absolute => "absolute",
        EpisodeOrderName::Alternate => "alternate",
        EpisodeOrderName::Regional => "regional",
        EpisodeOrderName::AlternateDvd => "altdvd",
        EpisodeOrderName::AlternateTwo => "alttwo",
    }
}

fn order_named(season_type: &str) -> Option<EpisodeOrderName> {
    EpisodeOrderName::ALL
        .iter()
        .copied()
        .find(|order| self::season_type(*order) == season_type)
}

fn show_status(status: &str) -> Option<ShowStatus> {
    match status {
        "Ended" => Some(ShowStatus::Ended),
        "Continuing" | "Upcoming" => Some(ShowStatus::Continuing),
        _ => None,
    }
}

fn ids(tvdb_id: u64, remote: &[RemoteId]) -> ExternalIds {
    let of = |source: &str| {
        remote
            .iter()
            .find(|id| {
                id.source_name
                    .as_deref()
                    .is_some_and(|name| name.eq_ignore_ascii_case(source))
            })
            .map(|id| id.id.trim())
    };
    ExternalIds {
        tvdb_id: Some(tvdb_id),
        tmdb_id: of("TheMovieDB.com")
            .and_then(|id| id.parse().ok())
            .filter(|id| *id > 0),
        imdb_id: of("IMDB").and_then(bowerbird_metadata_types::title::imdb_id),
    }
}

fn facts(
    genres: Vec<String>,
    network: Option<String>,
    language: Option<&str>,
    country: Option<&str>,
    name_languages: usize,
) -> TitleFacts {
    TitleFacts {
        show_type: codes::show_type(&genres),
        genres,
        keywords: Vec::new(),
        studios: non_empty(network).into_iter().collect(),
        original_language: language.and_then(Language::two_letter).map(str::to_owned),
        countries: country
            .and_then(codes::country)
            .map(str::to_owned)
            .into_iter()
            .collect(),
        // TheTVDB gives no users' score: its `score` counts popularity, and only a call per
        // show reads it.
        rating: None,
        votes: None,
        name_languages: u32::try_from(name_languages).ok().filter(|&n| n > 0),
    }
}

/// The English name where TheTVDB has one, as release names are; else its own, which is
/// the original.
fn english_name(own: String, english: Option<String>) -> (String, Option<String>) {
    match non_empty(english) {
        Some(english) => {
            let original = original_name(&english, Some(&own));
            (english, original)
        }
        None => (own, None),
    }
}

impl SearchResult {
    /// No Parts: [`Series::into_metadata`] has the episodes.
    pub fn into_metadata(mut self, kind: Kind) -> Option<TitleMetadata> {
        let tvdb_id = self.tvdb_id.trim().parse().ok()?;
        let name_languages = self.translations.len();
        let english = self.translations.remove(ENGLISH);
        let (name, original) = english_name(self.name, english);
        let others = original.clone().into_iter().chain(self.aliases);
        let overview = self.overviews.remove(ENGLISH).or(self.overview);
        Some(TitleMetadata {
            kind,
            aliases: aliases(&name, others),
            year: self
                .year
                .as_deref()
                .and_then(year)
                .or_else(|| self.first_air_time.as_deref().and_then(year)),
            ids: ids(tvdb_id, &self.remote_ids),
            name,
            original_name: original,
            overview: non_empty(overview),
            parts: Vec::new(),
            poster: non_empty(self.image_url),
            status: self.status.as_deref().and_then(show_status),
            facts: facts(
                self.genres,
                self.network,
                self.primary_language.as_deref(),
                self.country.as_deref(),
                name_languages,
            ),
            orders: Vec::new(),
        })
    }
}

impl Series {
    /// The other orders the show has, each named once.
    pub fn orders(&self) -> Vec<EpisodeOrderName> {
        let mut orders: Vec<EpisodeOrderName> = self
            .seasons
            .iter()
            .filter_map(|season| season.season_type.as_ref())
            .filter_map(|season_type| order_named(&season_type.name))
            .collect();
        orders.sort_by_key(|order| order.as_str());
        orders.dedup();
        orders
    }

    /// One Part per episode of the aired order, in season and episode order. An episode
    /// with no running time takes the show's.
    pub fn into_metadata(
        self,
        kind: Kind,
        aired: Vec<Episode>,
        orders: Vec<(EpisodeOrderName, Vec<Episode>)>,
    ) -> TitleMetadata {
        let usual = self.average_runtime.filter(|m| *m > 0);
        let mut parts: Vec<PartMetadata> = aired
            .into_iter()
            .filter(|episode| episode.season_number.is_some() && episode.number.is_some())
            .map(|episode| PartMetadata {
                season: episode.season_number,
                number: episode.number,
                name: non_empty(episode.name)
                    .map(|name| name.trim().to_owned())
                    .filter(|name| name != "TBA"),
                release_dates: ReleaseDates {
                    air: episode.aired.as_deref().and_then(day),
                    ..ReleaseDates::default()
                },
                running_minutes: episode.runtime.filter(|m| *m > 0).or(usual),
                absolute: episode.absolute_number.filter(|n| *n > 0),
                tvdb_id: Some(episode.id),
            })
            .collect();
        parts.sort_by_key(|part| (part.season, part.number));
        parts.dedup_by_key(|part| (part.season, part.number));
        let orders = orders
            .into_iter()
            .map(|(order, episodes)| EpisodeOrder {
                order,
                episodes: episodes
                    .into_iter()
                    .filter_map(|episode| {
                        Some(OrderedEpisode {
                            tvdb_id: episode.id,
                            season: episode.season_number?,
                            number: episode.number?,
                        })
                    })
                    .collect(),
            })
            // A season can name an order that lists no episode.
            .filter(|order| !order.episodes.is_empty())
            .collect();
        let translations = self.translations.unwrap_or_default();
        let mut named_in: Vec<&str> = (translations.name_translations.iter())
            .map(|translation| translation.language.as_str())
            .collect();
        named_in.sort_unstable();
        named_in.dedup();
        let name_languages = named_in.len();
        let mut english_aliases = Vec::new();
        let mut english_name = None;
        for translation in translations.name_translations {
            if translation.language != ENGLISH {
                continue;
            }
            if translation.is_alias {
                english_aliases.extend(translation.name);
            } else {
                english_name = translation.name;
            }
        }
        let english_overview = translations
            .overview_translations
            .into_iter()
            .find(|translation| translation.language == ENGLISH)
            .and_then(|translation| translation.overview);
        let (name, original) = self::english_name(self.name, english_name);
        let others = original
            .clone()
            .into_iter()
            .chain(english_aliases)
            .chain(self.aliases.into_iter().map(|alias| alias.name));
        let network = self.original_network.or(self.latest_network);
        TitleMetadata {
            kind,
            aliases: aliases(&name, others),
            year: self
                .year
                .as_deref()
                .and_then(year)
                .or_else(|| self.first_aired.as_deref().and_then(year)),
            ids: ids(self.id, &self.remote_ids),
            name,
            original_name: original,
            overview: non_empty(english_overview.or(self.overview)),
            parts,
            poster: non_empty(self.image),
            status: self.status.and_then(|status| show_status(&status.name)),
            facts: facts(
                self.genres.into_iter().map(|genre| genre.name).collect(),
                network.map(|network| network.name),
                self.original_language.as_deref(),
                self.original_country.as_deref(),
                name_languages,
            ),
            orders,
        }
    }
}
