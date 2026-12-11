//! TMDB's JSON, read into the crossing types. Only the fields we use; serde skips the rest.

use bowerbird_core::plugin::{PartMetadata, ReleaseDates, TitleMetadata};
use bowerbird_core::{ExternalIds, Kind};
use serde::Deserialize;

/// `GET /search/movie`.
#[derive(Debug, Deserialize)]
pub struct SearchResponse {
    pub results: Vec<SearchResult>,
}

#[derive(Debug, Deserialize)]
pub struct SearchResult {
    pub id: u64,
    pub title: String,
    #[serde(default)]
    pub release_date: Option<String>,
}

/// `GET /find/{imdb_id}?external_source=imdb_id`.
#[derive(Debug, Deserialize)]
pub struct FindResponse {
    pub movie_results: Vec<SearchResult>,
}

/// `GET /movie/{id}?append_to_response=release_dates,external_ids`.
#[derive(Debug, Deserialize)]
pub struct Movie {
    pub id: u64,
    pub title: String,
    #[serde(default)]
    pub release_date: Option<String>,
    #[serde(default)]
    pub imdb_id: Option<String>,
    #[serde(default)]
    pub release_dates: Option<Countries>,
    #[serde(default)]
    pub external_ids: Option<MovieExternalIds>,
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

// TMDB's release types. 1 (premiere: festivals) and 6 (TV) are left out.
const THEATRICAL_LIMITED: u8 = 2;
const THEATRICAL: u8 = 3;
const DIGITAL: u8 = 4;
const PHYSICAL: u8 = 5;

impl SearchResult {
    /// Search results carry only the primary release date, taken as the cinema date;
    /// [`Movie::into_metadata`] has them all.
    pub fn into_metadata(self) -> TitleMetadata {
        let release_date = non_empty(self.release_date);
        film(
            self.title,
            ExternalIds {
                tmdb_id: Some(self.id),
                imdb_id: None,
            },
            ReleaseDates {
                cinema: release_date.as_deref().and_then(date),
                ..ReleaseDates::default()
            },
        )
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
                .filter_map(|release| date(release.release_date.as_deref()?))
                .min()
        };
        let primary = non_empty(self.release_date);
        let dates = ReleaseDates {
            cinema: earliest(&[THEATRICAL_LIMITED, THEATRICAL])
                .or_else(|| primary.as_deref().and_then(date)),
            digital: earliest(&[DIGITAL]),
            physical: earliest(&[PHYSICAL]),
        };
        let imdb_id = self
            .external_ids
            .and_then(|ids| non_empty(ids.imdb_id))
            .or_else(|| non_empty(self.imdb_id));
        film(
            self.title,
            ExternalIds {
                tmdb_id: Some(self.id),
                imdb_id,
            },
            dates,
        )
    }
}

fn film(name: String, ids: ExternalIds, release_dates: ReleaseDates) -> TitleMetadata {
    let year = release_dates
        .cinema
        .as_deref()
        .and_then(|date| date.get(0..4)?.parse().ok());
    TitleMetadata {
        kind: Kind::Film,
        name,
        year,
        ids,
        parts: vec![PartMetadata {
            release_dates,
            ..PartMetadata::default()
        }],
    }
}

/// TMDB sends `""` for an unknown date or id.
fn non_empty(text: Option<String>) -> Option<String> {
    text.filter(|text| !text.is_empty())
}

/// The `YYYY-MM-DD` of a date or timestamp.
fn date(text: &str) -> Option<String> {
    bowerbird_core::date::days(text)?;
    text.get(0..10).map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture<T: serde::de::DeserializeOwned>(name: &str) -> T {
        let path = format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap()
    }

    #[test]
    fn earliest_date_of_each_type_across_countries() {
        let dune = fixture::<Movie>("movie_438631.json").into_metadata();
        assert_eq!(dune.name, "Dune");
        assert_eq!(dune.year, Some(2021));
        assert_eq!(dune.ids.tmdb_id, Some(438631));
        assert_eq!(dune.ids.imdb_id.as_deref(), Some("tt1160419"));
        assert_eq!(dune.parts.len(), 1, "a film is one Part");
        let dates = &dune.parts[0].release_dates;
        // The Venice premiere (type 1) is earlier and does not count.
        assert_eq!(dates.cinema.as_deref(), Some("2021-09-15"));
        assert_eq!(dates.digital.as_deref(), Some("2021-11-23"));
        assert_eq!(dates.physical.as_deref(), Some("2022-01-11"));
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
    fn unannounced_film_has_no_dates() {
        let movie: Movie = serde_json::from_value(serde_json::json!({
            "id": 2, "title": "Rumoured", "release_date": ""
        }))
        .unwrap();
        let rumoured = movie.into_metadata();
        assert_eq!(rumoured.year, None);
        assert_eq!(rumoured.parts[0].release_dates, ReleaseDates::default());
    }

    #[test]
    fn find_by_imdb_id_gives_the_tmdb_id() {
        let found: FindResponse = fixture("find_tt1160419.json");
        let ids: Vec<u64> = found.movie_results.iter().map(|m| m.id).collect();
        assert_eq!(ids, [438631]);
    }

    #[test]
    fn search_results_in_order() {
        let search: SearchResponse = fixture("search_movie_dune_2021.json");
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
                ("Dune", Some(2021)),
                ("Dune: Behind the Scenes", Some(2021))
            ],
            "{titles:?}"
        );
        assert_eq!(titles[0].ids.tmdb_id, Some(438631));
    }
}
