//! The service's JSON (PascalCase), read into the crossing types. Only the fields we use;
//! serde skips the rest. Lists may come as `null`, so each is an `Option`.

use bowerbird_core::date::day;
use bowerbird_core::plugin::{PartMetadata, Rating, ReleaseDates, TitleFacts, TitleMetadata};
use bowerbird_core::title::{aliases, non_empty, original_name};
use bowerbird_core::{ExternalIds, Kind};
use serde::Deserialize;

/// `GET /movie/{tmdb_id}`; `GET /search` and `GET /movie/imdb/{id}` answer lists of them.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct Movie {
    pub tmdb_id: u64,
    #[serde(default)]
    pub imdb_id: Option<String>,
    pub title: String,
    #[serde(default)]
    pub original_title: Option<String>,
    #[serde(default)]
    pub overview: Option<String>,
    #[serde(default)]
    pub year: Option<u16>,
    /// Minutes.
    #[serde(default)]
    pub runtime: Option<u32>,
    /// ISO 8601 timestamps; the date is the first ten characters.
    #[serde(default)]
    pub in_cinema: Option<String>,
    /// TMDB's primary release date; TMDB's own parser takes it as the cinema fallback too.
    #[serde(default)]
    pub premier: Option<String>,
    #[serde(default)]
    pub digital_release: Option<String>,
    #[serde(default)]
    pub physical_release: Option<String>,
    #[serde(default)]
    pub images: Option<Vec<Image>>,
    #[serde(default)]
    pub genres: Option<Vec<String>>,
    #[serde(default)]
    pub keywords: Option<Vec<String>>,
    #[serde(default)]
    pub studio: Option<String>,
    /// ISO 639-1.
    #[serde(default)]
    pub original_language: Option<String>,
    #[serde(default)]
    pub alternative_titles: Option<Vec<AlternativeTitle>>,
    /// Each site's score by its name: `{"Tmdb": {"Count": 1200, "Value": 7.8}, "Imdb": ...}`,
    /// in Radarr's shape; #1838 checks it against a recorded answer; #1941 types it.
    #[serde(default)]
    pub movie_ratings: Option<serde_json::Value>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct Image {
    pub cover_type: String,
    pub url: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct AlternativeTitle {
    pub title: String,
}

/// TMDB's image host serves every size; `original` is megabytes per poster, so a card
/// asks for the 342 px one TMDB's own client shows.
const ORIGINAL: &str = "image.tmdb.org/t/p/original/";
const CARD: &str = "image.tmdb.org/t/p/w342/";

impl Movie {
    /// The service gives one date of each kind, already chosen across countries.
    pub fn into_metadata(self) -> TitleMetadata {
        let dates = ReleaseDates {
            cinema: (self.in_cinema.as_deref().and_then(day))
                .or_else(|| self.premier.as_deref().and_then(day)),
            digital: self.digital_release.as_deref().and_then(day),
            physical: self.physical_release.as_deref().and_then(day),
            air: None,
        };
        let poster = self
            .images
            .unwrap_or_default()
            .into_iter()
            .find(|image| image.cover_type.eq_ignore_ascii_case("poster"))
            .map(|image| image.url.replacen(ORIGINAL, CARD, 1));
        let others = self
            .alternative_titles
            .unwrap_or_default()
            .into_iter()
            .map(|t| t.title);
        let names = self.original_title.clone().into_iter().chain(others);
        TitleMetadata {
            kind: Kind::Film,
            original_name: original_name(&self.title, self.original_title.as_deref()),
            aliases: aliases(&self.title, names),
            overview: non_empty(self.overview),
            year: self.year.filter(|year| *year > 0),
            name: self.title,
            ids: ExternalIds {
                tmdb_id: Some(self.tmdb_id),
                imdb_id: non_empty(self.imdb_id),
                tvdb_id: None,
            },
            parts: vec![PartMetadata {
                release_dates: dates,
                running_minutes: self.runtime.filter(|m| *m > 0),
                ..PartMetadata::default()
            }],
            poster,
            status: None,
            facts: TitleFacts {
                genres: self.genres.unwrap_or_default(),
                keywords: self.keywords.unwrap_or_default(),
                studios: non_empty(self.studio).into_iter().collect(),
                original_language: non_empty(self.original_language),
                countries: Vec::new(),
                show_type: None,
                // TMDB's, so a film scores the same whichever film source is chosen.
                rating: (self.movie_ratings.as_ref())
                    .and_then(|ratings| ratings.get("Tmdb"))
                    .and_then(Rating::from_votes),
                votes: (self.movie_ratings.as_ref())
                    .and_then(|ratings| ratings.get("Tmdb")?.get("Count")?.as_u64()),
                name_languages: None,
            },
            orders: Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn recorded<T: serde::de::DeserializeOwned>(name: &str) -> T {
        let path = format!(
            "{}/tests/fixtures/recorded/{name}",
            env!("CARGO_MANIFEST_DIR")
        );
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap()
    }

    #[test]
    fn a_film_has_its_dates_ids_and_running_time() {
        let dune = recorded::<Movie>("movie_438631.json").into_metadata();
        assert_eq!(dune.name, "Dune");
        assert_eq!(dune.year, Some(2021));
        assert_eq!(dune.ids.tmdb_id, Some(438631));
        assert_eq!(dune.ids.imdb_id.as_deref(), Some("tt1160419"));
        let film = &dune.parts[0];
        assert_eq!(film.release_dates.cinema.as_deref(), Some("2021-09-15"));
        assert_eq!(film.release_dates.digital.as_deref(), Some("2021-10-21"));
        assert_eq!(film.release_dates.physical.as_deref(), Some("2021-12-22"));
        assert_eq!(film.running_minutes, Some(155));
        assert!(dune.poster.as_deref().is_some_and(|p| p.contains("/w342/")));
        assert!(dune.aliases.iter().any(|a| a == "Dune: Part One"));
        assert!(dune.aliases.iter().all(|a| !a.contains('デ')), "Latin only");
        assert_eq!(dune.facts.original_language.as_deref(), Some("en"));
        assert!(dune.facts.countries.is_empty(), "the service gives none");
    }

    /// The recorded answers were trimmed of `MovieRatings`; this one is made up in Radarr's
    /// shape.
    #[test]
    fn a_film_has_its_genre_and_tmdbs_rating() {
        let film = |ratings: serde_json::Value| -> TitleMetadata {
            serde_json::from_value::<Movie>(serde_json::json!({
                "TmdbId": 900002,
                "Title": "Quiet Orchard",
                "Genres": ["Comedy", "Romance"],
                "MovieRatings": ratings,
            }))
            .unwrap()
            .into_metadata()
        };
        let rated = film(serde_json::json!({
            "Tmdb": {"Count": 1200, "Value": 7.8, "Type": "User"},
            "Imdb": {"Count": 90000, "Value": 8.1, "Type": "User"},
        }));
        assert_eq!(rated.facts.genre().as_deref(), Some("Comedy"));
        assert_eq!(rated.facts.rating.map(Rating::score), Some(7.8));
        assert_eq!(rated.facts.votes, Some(1200));
        let imdb_only = film(serde_json::json!({"Imdb": {"Count": 90000, "Value": 8.1}}));
        assert_eq!(imdb_only.facts.rating, None, "only TMDB's counts");
        assert_eq!(imdb_only.facts.votes, None);
        let unrated = film(serde_json::json!({"Tmdb": {"Count": 0, "Value": 0}}));
        assert_eq!(unrated.facts.rating, None, "no votes is no score");
    }

    #[test]
    fn a_non_english_film_keeps_its_original_name() {
        let amelie = recorded::<Movie>("movie_194.json").into_metadata();
        assert_eq!(amelie.name, "Amélie");
        assert_eq!(
            amelie.original_name.as_deref(),
            Some("Le Fabuleux Destin d'Amélie Poulain")
        );
        assert_eq!(amelie.facts.original_language.as_deref(), Some("fr"));
    }

    #[test]
    fn a_remake_is_told_apart_by_year_and_id() {
        let found: Vec<Movie> = recorded("search_the_lion_king.json");
        let kings: Vec<TitleMetadata> = found
            .into_iter()
            .map(Movie::into_metadata)
            .filter(|t| t.name == "The Lion King")
            .collect();
        let years: Vec<(Option<u16>, Option<u64>)> =
            kings.iter().map(|t| (t.year, t.ids.tmdb_id)).collect();
        assert!(years.contains(&(Some(1994), Some(8587))), "{years:?}");
        assert!(years.contains(&(Some(2019), Some(420818))), "{years:?}");
    }

    /// Recorded answers with only a premiere date, from 2007 and from 2026 (#1782).
    #[test]
    fn a_film_with_only_a_premiere_counts_it_as_cinema() {
        let dates = |tmdb_id| {
            let found: Vec<Movie> = recorded("search_amelie.json");
            let film = found.into_iter().find(|m| m.tmdb_id == tmdb_id).unwrap();
            film.into_metadata().parts[0].release_dates.clone()
        };
        let old = dates(751223);
        assert_eq!(old.cinema.as_deref(), Some("2007-11-19"), "{old:?}");
        assert_eq!(
            old.out_date().as_deref(),
            Some("2008-02-17"),
            "90 days after"
        );
        let new = dates(1719533);
        assert_eq!(new.cinema.as_deref(), Some("2026-06-22"), "{new:?}");
        assert_eq!(
            new.out_date().as_deref(),
            Some("2026-09-20"),
            "90 days after"
        );
    }
}
