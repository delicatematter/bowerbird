//! TMDB's JSON, read into the crossing types. Only the fields we use; serde skips the rest.

use crate::metadata_types::date::{day, year};
use crate::metadata_types::language::{Language, of_country};
use crate::metadata_types::metadata::{
    PartMetadata, Rating, ReleaseDates, SearchRow, ShowStatus, ShowType, TitleFacts, TitleMetadata,
};
use crate::metadata_types::title::{
    ExternalIds, Kind, LanguageName, aliases, language_names, non_empty, original_name as original,
};
use crate::request::Request;
use serde::Deserialize;
use serde_json::Value;
use std::collections::HashMap;

/// TMDB answers a poster as a path: this is its image host and the size Bowerbird shows.
pub const IMAGES: &str = "https://image.tmdb.org/t/p/w342";

/// TMDB answers at most this many `append_to_response` items in one request.
const APPEND_LIMIT: usize = 20;

/// What a film's record appends: the fields [`Movie`] reads, in one call.
const FILM_APPENDS: &str = "release_dates,external_ids,alternative_titles,keywords,translations";

/// What a show's record appends for [`Show`]; its seasons are [`Show::season_appends`].
const SHOW_APPENDS: &str = "external_ids,alternative_titles,keywords,translations";

/// Films by name; answers a [`SearchResponse`] of [`SearchResult`].
pub fn search_films(name: &str, year: Option<u32>) -> Request {
    Request::new("/search/movie")
        .with("query", name.trim())
        .with_year("year", year)
}

/// Shows by name; answers a [`SearchResponse`] of [`ShowResult`].
pub fn search_shows(name: &str, year: Option<u32>) -> Request {
    Request::new("/search/tv")
        .with("query", name.trim())
        .with_year("first_air_date_year", year)
}

/// What TMDB has under an IMDb id; answers a [`FindResponse`].
pub fn by_imdb_id(id: &str) -> Request {
    found_by(id, "imdb_id")
}

/// What TMDB has under a TheTVDB id; answers a [`FindResponse`].
pub fn by_tvdb_id(id: u64) -> Request {
    found_by(&id.to_string(), "tvdb_id")
}

fn found_by(id: &str, source: &str) -> Request {
    Request::new(format!("/find/{id}")).with("external_source", source)
}

/// Answers a [`Movie`].
pub fn film_by_id(id: u64) -> Request {
    Request::new(format!("/movie/{id}")).with("append_to_response", FILM_APPENDS)
}

/// Answers a [`Show`].
pub fn show_by_id(id: u64) -> Request {
    seasons(id, SHOW_APPENDS)
}

/// `appends` is one of [`Show::season_appends`]; [`appended_seasons`] reads the answer.
pub fn seasons(id: u64, appends: &str) -> Request {
    Request::new(format!("/tv/{id}")).with("append_to_response", appends)
}

#[derive(Debug, Deserialize)]
pub struct SearchResponse<T> {
    pub results: Vec<T>,
}

#[derive(Debug, Deserialize)]
pub struct SearchResult {
    pub id: u64,
    pub title: String,
    #[serde(default)]
    pub original_title: Option<String>,
    #[serde(default)]
    pub release_date: Option<String>,
    #[serde(default)]
    pub poster_path: Option<String>,
    #[serde(default)]
    pub vote_count: Option<u64>,
}

#[derive(Debug, Deserialize)]
pub struct ShowResult {
    pub id: u64,
    pub name: String,
    #[serde(default)]
    pub original_name: Option<String>,
    #[serde(default)]
    pub first_air_date: Option<String>,
    #[serde(default)]
    pub poster_path: Option<String>,
    #[serde(default)]
    pub vote_count: Option<u64>,
}

#[derive(Debug, Deserialize)]
pub struct FindResponse {
    #[serde(default)]
    pub movie_results: Vec<SearchResult>,
    #[serde(default)]
    pub tv_results: Vec<ShowResult>,
}

/// Its seasons list no episodes; those
/// come from [`Season`].
#[derive(Debug, Deserialize)]
pub struct Show {
    pub id: u64,
    pub name: String,
    #[serde(default)]
    pub original_name: Option<String>,
    #[serde(default)]
    pub alternative_titles: Option<AlternativeTitles>,
    #[serde(default)]
    pub translations: Option<Translations>,
    #[serde(default)]
    pub first_air_date: Option<String>,
    #[serde(default)]
    pub seasons: Vec<SeasonSummary>,
    #[serde(default)]
    pub poster_path: Option<String>,
    #[serde(default)]
    pub overview: Option<String>,
    #[serde(default)]
    pub external_ids: Option<ShowExternalIds>,
    /// `Returning Series`, `In Production`, `Planned`, `Pilot`, `Ended` or `Canceled`.
    #[serde(default)]
    pub status: Option<String>,
    #[serde(flatten)]
    pub about: About,
    #[serde(default)]
    pub networks: Vec<Named>,
    #[serde(default)]
    pub origin_country: Vec<String>,
    /// `Scripted`, `Miniseries`, `Talk Show`, `News`, `Reality`, `Documentary`, ...
    #[serde(default, rename = "type")]
    pub show_type: Option<String>,
}

/// What Automations read, as both a film and a show carry it.
#[derive(Debug, Default, Deserialize)]
pub struct About {
    #[serde(default)]
    pub genres: Vec<Named>,
    #[serde(default)]
    pub original_language: Option<String>,
    /// `keywords` appended: the list is `keywords` for a film, `results` for a show.
    #[serde(default)]
    pub keywords: Option<Keywords>,
    #[serde(default)]
    pub vote_average: Option<f64>,
    #[serde(default)]
    pub vote_count: Option<u64>,
}

#[derive(Debug, Default, Deserialize)]
pub struct Keywords {
    #[serde(default, alias = "results")]
    pub keywords: Vec<Named>,
}

/// A genre, keyword, company or network.
#[derive(Debug, Deserialize)]
pub struct Named {
    pub name: String,
}

#[derive(Debug, Deserialize)]
pub struct ProductionCountry {
    pub iso_3166_1: String,
}

impl About {
    fn into_facts(self, studios: Vec<Named>, countries: Vec<String>) -> TitleFacts {
        let names = |list: Vec<Named>| list.into_iter().map(|n| n.name).collect();
        TitleFacts {
            genres: names(self.genres),
            keywords: names(self.keywords.unwrap_or_default().keywords),
            studios: names(studios),
            original_language: non_empty(self.original_language),
            countries,
            show_type: None,
            rating: self
                .vote_average
                .and_then(|score| Rating::out_of_ten(score, self.vote_count.unwrap_or(0))),
            votes: self.vote_count,
            name_languages: None,
            premiere_year: None,
        }
    }
}

/// `alternative_titles` appended: the list is `titles` for a film, `results` for a show.
#[derive(Debug, Default, Deserialize)]
pub struct AlternativeTitles {
    #[serde(default, alias = "results")]
    pub titles: Vec<AlternativeTitle>,
}

#[derive(Debug, Deserialize)]
pub struct AlternativeTitle {
    pub title: String,
    /// The country the title is used in, not its language.
    #[serde(default)]
    pub iso_3166_1: Option<String>,
}

impl AlternativeTitles {
    fn names(&self) -> impl Iterator<Item = String> + '_ {
        self.titles.iter().map(|t| t.title.clone())
    }

    /// Each title once per language of its country; `None` for a country whose languages
    /// Bowerbird names none of.
    fn tagged(&self) -> impl Iterator<Item = (String, Option<Language>)> + '_ {
        self.titles.iter().flat_map(|alternative| {
            let spoken = of_country(alternative.iso_3166_1.as_deref().unwrap_or_default());
            let languages: Vec<Option<Language>> = match spoken {
                [] => vec![None],
                spoken => spoken.iter().copied().map(Some).collect(),
            };
            (languages.into_iter()).map(|language| (alternative.title.clone(), language))
        })
    }
}

/// `translations` appended: the title in each language TMDB has it in. A film's is `title`,
/// a show's `name`; empty where it is the original's.
#[derive(Debug, Default, Deserialize)]
pub struct Translations {
    #[serde(default)]
    pub translations: Vec<Translation>,
}

#[derive(Debug, Deserialize)]
pub struct Translation {
    pub iso_639_1: String,
    #[serde(default)]
    pub data: TranslationData,
}

#[derive(Debug, Default, Deserialize)]
pub struct TranslationData {
    #[serde(default, alias = "name")]
    pub title: Option<String>,
}

impl Translations {
    fn tagged(self) -> impl Iterator<Item = (String, Option<Language>)> {
        (self.translations.into_iter()).filter_map(|translation| {
            let title = non_empty(translation.data.title)?;
            Some((title, Language::from_code(&translation.iso_639_1)))
        })
    }
}

/// The original title in the original language, the alternative titles by country and the
/// translations by language.
fn tagged_names(
    name: &str,
    original_title: Option<&String>,
    original_language: Option<&str>,
    alternative: &AlternativeTitles,
    translations: Option<Translations>,
) -> Vec<LanguageName> {
    let own = original_language.and_then(Language::from_code);
    language_names(
        name,
        (original_title.map(|title| (title.clone(), own)).into_iter())
            .chain(alternative.tagged())
            .chain(translations.into_iter().flat_map(Translations::tagged)),
    )
}

#[derive(Debug, Deserialize)]
pub struct SeasonSummary {
    pub season_number: u32,
}

#[derive(Debug, Deserialize)]
pub struct ShowExternalIds {
    #[serde(default)]
    pub imdb_id: Option<String>,
    #[serde(default)]
    pub tvdb_id: Option<u64>,
}

/// `GET /tv/{id}/season/{n}`, or `season/{n}` appended to the show.
#[derive(Debug, Deserialize)]
pub struct Season {
    #[serde(default)]
    pub episodes: Vec<Episode>,
}

/// The seasons one of [`Show::season_appends`] asked for. One TMDB lists but cannot serve is
/// left out, not the whole show.
pub fn appended_seasons(
    mut answer: HashMap<String, Value>,
    appends: &str,
) -> Result<Vec<Season>, serde_json::Error> {
    appends
        .split(',')
        .filter_map(|key| answer.remove(key))
        .map(serde_json::from_value)
        .collect()
}

#[derive(Debug, Deserialize)]
pub struct Episode {
    pub season_number: u32,
    pub episode_number: u32,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub air_date: Option<String>,
    /// Minutes.
    #[serde(default)]
    pub runtime: Option<u32>,
}

/// `GET /movie/{id}?append_to_response=release_dates,external_ids`.
#[derive(Debug, Deserialize)]
pub struct Movie {
    pub id: u64,
    pub title: String,
    #[serde(default)]
    pub original_title: Option<String>,
    #[serde(default)]
    pub alternative_titles: Option<AlternativeTitles>,
    #[serde(default)]
    pub translations: Option<Translations>,
    #[serde(default)]
    pub release_date: Option<String>,
    #[serde(default)]
    pub imdb_id: Option<String>,
    #[serde(default)]
    pub poster_path: Option<String>,
    #[serde(default)]
    pub overview: Option<String>,
    /// Minutes.
    #[serde(default)]
    pub runtime: Option<u32>,
    #[serde(default)]
    pub release_dates: Option<Countries>,
    #[serde(default)]
    pub external_ids: Option<MovieExternalIds>,
    #[serde(flatten)]
    pub about: About,
    #[serde(default)]
    pub production_companies: Vec<Named>,
    #[serde(default)]
    pub production_countries: Vec<ProductionCountry>,
}

#[derive(Debug, Deserialize)]
pub struct Countries {
    pub results: Vec<Country>,
}

#[derive(Debug, Deserialize)]
pub struct Country {
    pub release_dates: Vec<CountryRelease>,
}

#[derive(Debug, Deserialize)]
pub struct CountryRelease {
    /// An ISO 8601 timestamp; the date is its first ten characters.
    #[serde(default)]
    pub release_date: Option<String>,
    #[serde(rename = "type")]
    pub release_type: u8,
}

#[derive(Debug, Deserialize)]
pub struct MovieExternalIds {
    #[serde(default)]
    pub imdb_id: Option<String>,
}

// TMDB's release types. 6 (TV) is left out.
/// Festivals: it gives a film's `premiere_year` and no release date.
const PREMIERE: u8 = 1;
const THEATRICAL_LIMITED: u8 = 2;
const THEATRICAL: u8 = 3;
const DIGITAL: u8 = 4;
const PHYSICAL: u8 = 5;

impl SearchResult {
    /// A Search row: [`Movie::into_metadata`] has the rest.
    pub fn into_metadata(self) -> TitleMetadata {
        SearchRow {
            kind: Kind::Film,
            original_name: original(&self.title, self.original_title.as_deref()),
            aliases: aliases(&self.title, self.original_title),
            name: self.title,
            year: self.release_date.as_deref().and_then(year),
            ids: ExternalIds::read(Some(self.id), None, None),
            poster: non_empty(self.poster_path),
            network: None,
            votes: self.vote_count,
            name_languages: None,
        }
        .into()
    }
}

impl Movie {
    pub fn into_metadata(self) -> TitleMetadata {
        let mut releases = Vec::new();
        for country in self.release_dates.map(|c| c.results).unwrap_or_default() {
            releases.extend(country.release_dates);
        }
        let earliest = |types: &[u8]| -> Option<String> {
            releases
                .iter()
                .filter(|release| types.contains(&release.release_type))
                .filter_map(|release| day(release.release_date.as_deref()?))
                .min()
        };
        let dates = ReleaseDates {
            cinema: earliest(&[THEATRICAL_LIMITED, THEATRICAL])
                .or_else(|| self.release_date.as_deref().and_then(day)),
            digital: earliest(&[DIGITAL]),
            physical: earliest(&[PHYSICAL]),
            air: None,
        };
        let premiere_year = earliest(&[PREMIERE]).as_deref().and_then(year);
        let imdb_id = self
            .external_ids
            .and_then(|ids| non_empty(ids.imdb_id))
            .or_else(|| non_empty(self.imdb_id));
        let ids = ExternalIds::read(Some(self.id), imdb_id.as_deref(), None);
        let alternative = self.alternative_titles.unwrap_or_default();
        let language_names = tagged_names(
            &self.title,
            self.original_title.as_ref(),
            self.about.original_language.as_deref(),
            &alternative,
            self.translations,
        );
        let original_name = original(&self.title, self.original_title.as_deref());
        let aliases = aliases(
            &self.title,
            self.original_title.into_iter().chain(alternative.names()),
        );
        let running_minutes = self.runtime.filter(|m| *m > 0);
        let countries = self
            .production_countries
            .into_iter()
            .map(|country| country.iso_3166_1)
            .collect();
        let mut metadata = TitleMetadata {
            facts: self.about.into_facts(self.production_companies, countries),
            original_name,
            language_names,
            overview: non_empty(self.overview),
            ..film(self.title, aliases, ids, dates, non_empty(self.poster_path))
        };
        metadata.facts.premiere_year = premiere_year.filter(|first| Some(*first) < metadata.year);
        if let Some(film) = metadata.parts.first_mut() {
            film.running_minutes = running_minutes;
        }
        metadata
    }
}

impl ShowResult {
    /// A Search row: [`Show::into_metadata`] has the rest.
    pub fn into_metadata(self, kind: Kind) -> TitleMetadata {
        SearchRow {
            kind,
            original_name: original(&self.name, self.original_name.as_deref()),
            aliases: aliases(&self.name, self.original_name),
            name: self.name,
            year: self.first_air_date.as_deref().and_then(year),
            ids: ExternalIds::read(Some(self.id), None, None),
            poster: non_empty(self.poster_path),
            network: None,
            votes: self.vote_count,
            name_languages: None,
        }
        .into()
    }
}

impl Show {
    /// The `append_to_response` of each further request that reads its seasons.
    pub fn season_appends(&self) -> Vec<String> {
        self.seasons
            .chunks(APPEND_LIMIT)
            .map(|chunk| {
                let keys: Vec<String> = chunk
                    .iter()
                    .map(|season| format!("season/{}", season.season_number))
                    .collect();
                keys.join(",")
            })
            .collect()
    }

    /// One Part per episode in `seasons`, in season and episode order, with the air
    /// date as its release date. Specials are season 0, as TMDB numbers them.
    pub fn into_metadata(self, kind: Kind, seasons: Vec<Season>) -> TitleMetadata {
        let mut parts: Vec<PartMetadata> = seasons
            .into_iter()
            .flat_map(|season| season.episodes)
            .map(|episode| PartMetadata {
                season: Some(episode.season_number),
                number: Some(episode.episode_number),
                name: non_empty(episode.name),
                release_dates: ReleaseDates {
                    air: episode.air_date.as_deref().and_then(day),
                    ..ReleaseDates::default()
                },
                running_minutes: episode.runtime.filter(|m| *m > 0),
                absolute: None,
                tvdb_id: None,
            })
            .collect();
        parts.sort_by_key(|part| (part.season, part.number));
        parts.dedup_by_key(|part| (part.season, part.number));
        let external = self.external_ids;
        let status = self.status.as_deref().and_then(show_status);
        let alternative = self.alternative_titles.unwrap_or_default();
        let language_names = tagged_names(
            &self.name,
            self.original_name.as_ref(),
            self.about.original_language.as_deref(),
            &alternative,
            self.translations,
        );
        let show_type = self.show_type.as_deref().and_then(show_type);
        TitleMetadata {
            kind,
            original_name: original(&self.name, self.original_name.as_deref()),
            overview: non_empty(self.overview),
            aliases: aliases(
                &self.name,
                self.original_name.into_iter().chain(alternative.names()),
            ),
            language_names,
            name: self.name,
            year: self.first_air_date.as_deref().and_then(year),
            ids: ExternalIds::read(
                Some(self.id),
                external.as_ref().and_then(|ids| ids.imdb_id.as_deref()),
                external.as_ref().and_then(|ids| ids.tvdb_id),
            ),
            parts,
            poster: non_empty(self.poster_path),
            status,
            facts: TitleFacts {
                show_type,
                ..self.about.into_facts(self.networks, self.origin_country)
            },
            orders: Vec::new(),
            tmdb_parts: Vec::new(),
        }
    }
}

fn film(
    name: String,
    aliases: Vec<String>,
    ids: ExternalIds,
    release_dates: ReleaseDates,
    poster: Option<String>,
) -> TitleMetadata {
    TitleMetadata {
        kind: Kind::Film,
        name,
        aliases,
        original_name: None,
        overview: None,
        year: release_dates.cinema.as_deref().and_then(year),
        ids,
        parts: vec![PartMetadata {
            release_dates,
            ..PartMetadata::default()
        }],
        poster,
        status: None,
        facts: Default::default(),
        orders: Vec::new(),
        tmdb_parts: Vec::new(),
        language_names: Vec::new(),
    }
}

fn show_status(status: &str) -> Option<ShowStatus> {
    match status {
        "Ended" | "Canceled" => Some(ShowStatus::Ended),
        "" => None,
        _ => Some(ShowStatus::Continuing),
    }
}

/// Any other word is no type, so a new one never fails a match.
fn show_type(text: &str) -> Option<ShowType> {
    match text {
        "Scripted" => Some(ShowType::Scripted),
        "Miniseries" => Some(ShowType::Miniseries),
        "Talk Show" => Some(ShowType::TalkShow),
        "News" => Some(ShowType::News),
        "Reality" => Some(ShowType::Reality),
        "Documentary" => Some(ShowType::Documentary),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture<T: serde::de::DeserializeOwned>(name: &str) -> T {
        let path = format!(
            "{}/../bowerbird-metadata/tests/fixtures/tmdb/{name}",
            env!("CARGO_MANIFEST_DIR")
        );
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap()
    }

    #[test]
    fn earliest_date_of_each_type_across_countries() {
        let quarry = fixture::<Movie>("movie_9300001.json").into_metadata();
        assert_eq!(quarry.name, "Velvet Quarry");
        assert_eq!(quarry.year, Some(2021));
        assert_eq!(quarry.ids.tmdb_id, Some(9300001));
        assert_eq!(quarry.ids.imdb_id.as_deref(), Some("tt99300001"));
        assert_eq!(quarry.parts.len(), 1, "a film is one part");
        let dates = &quarry.parts[0].release_dates;
        // The festival premiere (type 1) and the TV showing (6) are earlier and do not count.
        assert_eq!(dates.cinema.as_deref(), Some("2021-03-10"));
        assert_eq!(dates.digital.as_deref(), Some("2021-06-01"));
        assert_eq!(dates.physical.as_deref(), Some("2021-08-10"));
    }

    #[test]
    fn a_premiere_counts_only_in_an_earlier_year() {
        for (premieres, expected) in [
            (vec!["2025-11-02", "2025-09-23"], Some(2025)),
            (vec!["2026-01-20"], None),
            (vec!["2027-01-20"], None),
            (vec![], None),
        ] {
            let mut dates = vec![serde_json::json!({"release_date": "2026-02-13", "type": 3})];
            for day in &premieres {
                dates.push(serde_json::json!({"release_date": day, "type": 1}));
            }
            let movie: Movie = serde_json::from_value(serde_json::json!({
                "id": 1, "title": "Lantern Bay", "release_date": "2026-02-13",
                "release_dates": {"results": [{"release_dates": dates}]}
            }))
            .unwrap();
            let film = movie.into_metadata();
            assert_eq!(film.year, Some(2026), "{premieres:?}");
            assert_eq!(film.facts.premiere_year, expected, "{premieres:?}");
        }
    }

    #[test]
    fn cinema_falls_back_to_the_primary_date() {
        let movie: Movie = serde_json::from_value(serde_json::json!({
            "id": 1, "title": "Old", "release_date": "1950-05-01", "imdb_id": "",
            "release_dates": {"results": []}, "external_ids": {"imdb_id": null}
        }))
        .unwrap();
        let old = movie.into_metadata();
        assert_eq!(old.ids.imdb_id, None, "empty id is no id");
        assert_eq!(old.year, Some(1950));
        let dates = &old.parts[0].release_dates;
        assert_eq!(dates.cinema.as_deref(), Some("1950-05-01"));
        assert_eq!((&dates.digital, &dates.physical), (&None, &None));
    }

    #[test]
    fn aliases_are_the_original_and_alternative_titles_in_latin_script() {
        let movie: Movie = serde_json::from_value(serde_json::json!({
            "id": 1, "title": "The Paper Crane", "original_title": "折り鶴の家",
            "alternative_titles": {"titles": [
                {"iso_3166_1": "JP", "title": "Orizuru no Ie", "type": "romaji"},
                {"iso_3166_1": "US", "title": "The paper crane", "type": ""},
                {"iso_3166_1": "FR", "title": "La Maison des Grues", "type": ""},
                {"iso_3166_1": "FR", "title": "La maison des grues", "type": ""},
            ]}
        }))
        .unwrap();
        assert_eq!(
            movie.into_metadata().aliases,
            ["Orizuru no Ie", "La Maison des Grues"]
        );
        let show: Show = serde_json::from_value(serde_json::json!({
            "id": 2, "name": "Paper Comet", "original_name": "紙の彗星",
            "alternative_titles": {"results": [
                {"iso_3166_1": "JP", "title": "Kami no Suisei", "type": "Romaji"},
            ]}
        }))
        .unwrap();
        assert_eq!(
            show.into_metadata(Kind::Show, Vec::new()).aliases,
            ["Kami no Suisei"]
        );
    }

    /// The example of BEHAVIORS.md 4.2: the Mexican Spanish translation of Paper Harbor is
    /// titled "Quill & Lantern", another film. A translation never becomes an Alias.
    #[test]
    fn paper_harbor_gains_no_name_from_its_translations() {
        let movie: Movie = serde_json::from_value(serde_json::json!({
            "id": 900001, "title": "Nora Quill: Paper Harbor",
            "original_title": "Nora Quill: Paper Harbor", "runtime": 60,
            "alternative_titles": {"titles": []},
            "translations": {"translations": [
                {"iso_3166_1": "MX", "iso_639_1": "es", "data": {"title": "Quill & Lantern"}},
            ]}
        }))
        .unwrap();
        assert!(movie.into_metadata().aliases.is_empty());
    }

    /// The Mexican Spanish title of "Nora Quill: Paper Harbor" is "Quill &
    /// Lantern", another film. It is kept tagged Spanish, so it never names an English film;
    /// each title carries its country's languages, a translation its own.
    #[test]
    fn paper_harbor_its_mexican_title_is_tagged_spanish() {
        let movie: Movie = serde_json::from_value(serde_json::json!({
            "id": 900001, "title": "Nora Quill: Paper Harbor",
            "original_title": "Nora Quill: Paper Harbor", "original_language": "en",
            "alternative_titles": {"titles": [
                {"iso_3166_1": "MX", "title": "Quill & Lantern", "type": ""},
                {"iso_3166_1": "CA", "title": "Paper Harbor", "type": ""},
                {"iso_3166_1": "SI", "title": "Papirnati pristan", "type": ""},
            ]},
            "translations": {"translations": [
                {"iso_3166_1": "MX", "iso_639_1": "es", "data": {"title": "Quill & Lantern"}},
                {"iso_3166_1": "HU", "iso_639_1": "hu", "data": {"title": "Papírkikötő"}},
                {"iso_3166_1": "DE", "iso_639_1": "de", "data": {"title": ""}},
            ]}
        }))
        .unwrap();
        let film = movie.into_metadata();
        let tagged: Vec<(&str, Option<Language>)> = (film.language_names.iter())
            .map(|named| (named.name.as_str(), named.language))
            .collect();
        assert_eq!(
            tagged,
            [
                ("Quill & Lantern", Some(Language::Spanish)),
                ("Paper Harbor", Some(Language::English)),
                ("Paper Harbor", Some(Language::French)),
                ("Papirnati pristan", None),
                ("Papírkikötő", Some(Language::Hungarian)),
            ]
        );
        // A translation is no Alias: a build that reads no languages counts every Alias.
        assert_eq!(
            film.aliases,
            ["Quill & Lantern", "Paper Harbor", "Papirnati pristan"]
        );
    }

    #[test]
    fn an_original_differing_only_in_case_or_punctuation_is_not_kept() {
        assert_eq!(original("Spider-Man", Some("Spider Man")), None);
        assert_eq!(original("WALL·E", Some("Wall-E")), None);
        assert_eq!(
            original("The Paper Crane", Some("折り鶴の家")).as_deref(),
            Some("折り鶴の家")
        );
    }

    #[test]
    fn unannounced_film_has_no_dates() {
        let movie: Movie = serde_json::from_value(serde_json::json!({
            "id": 2, "title": "Rumored", "release_date": ""
        }))
        .unwrap();
        let rumored = movie.into_metadata();
        assert_eq!(rumored.year, None);
        assert_eq!(rumored.parts[0].release_dates, ReleaseDates::default());
    }

    #[test]
    fn find_by_imdb_id_gives_the_tmdb_id() {
        let found: FindResponse = fixture("find_tt99300001.json");
        let ids: Vec<u64> = found.movie_results.iter().map(|m| m.id).collect();
        assert_eq!(ids, [9300001]);
    }

    #[test]
    fn search_results_in_order() {
        let search: SearchResponse<SearchResult> = fixture("search_movie_velvet_quarry_2021.json");
        let titles: Vec<TitleMetadata> = search
            .results
            .into_iter()
            .map(SearchResult::into_metadata)
            .collect();
        let names: Vec<(&str, Option<u16>)> =
            titles.iter().map(|t| (t.name.as_str(), t.year)).collect();
        assert_eq!(
            names,
            [
                ("Velvet Quarry", Some(2021)),
                ("Velvet Quarry: Behind the Scenes", Some(2021))
            ],
            "{titles:?}"
        );
        assert_eq!(titles[0].ids.tmdb_id, Some(9300001));
        let votes: Vec<_> = titles.iter().map(|t| t.facts.votes).collect();
        assert_eq!(votes, [Some(12000), Some(0)]);
    }

    #[test]
    fn a_film_has_its_genre_and_a_rating_once_voted_on() {
        let quarry = fixture::<Movie>("movie_9300001.json").into_metadata();
        assert_eq!(quarry.facts.genre().as_deref(), Some("Science Fiction"));
        assert_eq!(quarry.facts.rating.map(Rating::score), Some(7.8));
        let unvoted: Movie = serde_json::from_value(serde_json::json!({
            "id": 900003,
            "title": "Unseen Lantern",
            "vote_average": 0.0,
            "vote_count": 0,
        }))
        .unwrap();
        assert_eq!(unvoted.into_metadata().facts.rating, None);
    }

    fn tin_compass() -> TitleMetadata {
        let show: Show = fixture("tv_9400002.json");
        let appended: serde_json::Map<String, serde_json::Value> =
            fixture("tv_9400002_seasons_0-3.json");
        let seasons = ["season/2", "season/3", "season/0", "season/1"]
            .map(|key| serde_json::from_value(appended[key].clone()).unwrap());
        show.into_metadata(Kind::Show, seasons.into())
    }

    #[test]
    fn tmdb_statuses_map_to_continuing_or_ended() {
        let cases = [
            ("Ended", Some(ShowStatus::Ended)),
            ("Canceled", Some(ShowStatus::Ended)),
            ("Returning Series", Some(ShowStatus::Continuing)),
            ("Planned", Some(ShowStatus::Continuing)),
            ("", None),
        ];
        for (tmdb, status) in cases {
            assert_eq!(show_status(tmdb), status, "{tmdb:?}");
        }
    }

    #[test]
    fn a_show_has_a_part_per_episode_dated_by_air_date() {
        let show = tin_compass();
        assert_eq!((show.kind, show.name.as_str()), (Kind::Show, "Tin Compass"));
        assert_eq!(show.year, Some(2022));
        assert_eq!(
            show.ids,
            ExternalIds {
                tmdb_id: Some(9400002),
                imdb_id: Some("tt99400002".to_owned()),
                tvdb_id: Some(9700002),
            }
        );
        // A special, 2 and 3 episodes, and a third season announced with none yet.
        assert_eq!(show.parts.len(), 6);
        assert_eq!(
            show.status,
            Some(ShowStatus::Continuing),
            "Returning Series"
        );
        let special = &show.parts[0];
        assert_eq!(
            (special.season, special.number),
            (Some(0), Some(1)),
            "sorted"
        );
        assert_eq!(special.release_dates.air.as_deref(), Some("2022-01-12"));
        let pilot = &show.parts[1];
        assert_eq!((pilot.season, pilot.number), (Some(1), Some(1)));
        assert_eq!(pilot.name.as_deref(), Some("True North"));
        assert_eq!(
            pilot.release_dates,
            ReleaseDates {
                air: Some("2022-04-06".to_owned()),
                ..ReleaseDates::default()
            }
        );
        let last = &show.parts[5];
        assert_eq!((last.season, last.number), (Some(2), Some(3)));
        assert_eq!(last.release_dates.air.as_deref(), Some("2024-11-06"));
    }

    #[test]
    fn an_undated_episode_has_no_air_date_and_is_not_out() {
        let show: Show = serde_json::from_value(serde_json::json!({
            "id": 3, "name": "New", "first_air_date": "", "seasons": [{"season_number": 1}]
        }))
        .unwrap();
        let season: Season = serde_json::from_value(serde_json::json!({"episodes": [
            {"season_number": 1, "episode_number": 2, "name": "", "air_date": null},
            {"season_number": 1, "episode_number": 1, "name": "Pilot", "air_date": "2099-01-01"}
        ]}))
        .unwrap();
        let new = show.into_metadata(Kind::Show, vec![season]);
        assert_eq!(new.year, None);
        assert_eq!(new.ids.tvdb_id, None, "no external_ids appended");
        let pilot = &new.parts[0];
        assert_eq!(pilot.number, Some(1));
        assert_eq!(
            pilot.release_dates.out_date(None).as_deref(),
            Some("2099-01-02")
        );
        let second = &new.parts[1];
        assert_eq!(second.name, None, "empty name is no name");
        assert_eq!(second.release_dates, ReleaseDates::default());
    }

    #[test]
    fn show_search_results_carry_no_parts() {
        let search: SearchResponse<ShowResult> = fixture("search_tv_tin_compass.json");
        let found: Vec<TitleMetadata> = search
            .results
            .into_iter()
            .map(|show| show.into_metadata(Kind::Show))
            .collect();
        assert_eq!(found[0].name, "Tin Compass");
        assert_eq!(found[0].year, Some(2022));
        assert_eq!(found[0].ids.tmdb_id, Some(9400002));
        assert!(found[0].parts.is_empty());
    }
}
