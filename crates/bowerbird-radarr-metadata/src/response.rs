//! The service's JSON (PascalCase), read into the crossing types. Only the fields we use;
//! serde skips the rest. Lists may come as `null`, so each is an `Option`.

use bowerbird_core::date::day;
use bowerbird_core::plugin::{
    PartMetadata, Rating, ReleaseDates, SourceRating, TitleFacts, TitleMetadata,
};
use bowerbird_core::title::{aliases, language_names, non_empty, original_name};
use bowerbird_core::{ExternalIds, Kind, Language};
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
    #[serde(default)]
    pub movie_ratings: Option<MovieRatings>,
}

/// Each site's score by its name; only TMDB's is read.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct MovieRatings {
    #[serde(default)]
    pub tmdb: Option<SourceRating>,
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
    /// ISO 639-1. In the recorded answers, 29 of the 37 titles tagged `en` are in another
    /// language.
    #[serde(default)]
    pub language: Option<String>,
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
        let tmdb = (self.movie_ratings.as_ref()).and_then(|ratings| ratings.tmdb.as_ref());
        let alternative = self.alternative_titles.unwrap_or_default();
        let own = self
            .original_language
            .as_deref()
            .and_then(Language::from_code);
        let language_names = language_names(
            &self.title,
            (self
                .original_title
                .clone()
                .map(|title| (title, own))
                .into_iter())
            .chain(alternative.iter().filter_map(|t| {
                let language = Language::from_code(t.language.as_deref()?);
                Some((t.title.clone(), language))
            })),
        );
        let others = alternative.into_iter().map(|t| t.title);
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
                rating: tmdb.and_then(Rating::from_source),
                votes: tmdb.map(|rating| rating.count),
                name_languages: None,
            },
            orders: Vec::new(),
            language_names,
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

    /// The cases without a TMDB score are made up in the recorded answer's shape.
    #[test]
    fn a_film_has_its_genre_and_tmdbs_rating() {
        let rated = recorded::<Movie>("movie_529531.json").into_metadata();
        assert_eq!(rated.facts.genre().as_deref(), Some("Comedy"));
        assert_eq!(rated.facts.rating.map(Rating::score), Some(7.9));
        assert_eq!(rated.facts.votes, Some(315));
        let film = |ratings: serde_json::Value| -> TitleMetadata {
            serde_json::from_value::<Movie>(serde_json::json!({
                "TmdbId": 900002,
                "Title": "Quiet Orchard",
                "MovieRatings": ratings,
            }))
            .unwrap()
            .into_metadata()
        };
        let imdb_only = film(serde_json::json!({"Imdb": {"Count": 90000, "Value": 8.1}}));
        assert_eq!(imdb_only.facts.rating, None, "only TMDB's counts");
        assert_eq!(imdb_only.facts.votes, None);
        let unrated = film(serde_json::json!({"Tmdb": {"Count": 0, "Value": 0}}));
        assert_eq!(unrated.facts.rating, None, "no votes is no score");
    }

    /// The wrong-film case (docs/wrong-file.md): Radarr matched names against this answer's
    /// translations, one of them wrongly "Quill and Lantern". Bowerbird never reads them.
    #[test]
    fn nora_quill_paper_harbor_gains_no_name_from_its_translations() {
        let movie: Movie = serde_json::from_value(serde_json::json!({
            "TmdbId": 568563, "ImdbId": "tt9184886", "Title": "Nora Quill: Paper Harbor",
            "OriginalTitle": "Nora Quill: Paper Harbor", "Year": 2018, "Runtime": 57,
            "AlternativeTitles": [],
            "Translations": [{"Title": "Quill and Lantern", "Language": "es"}],
        }))
        .unwrap();
        assert!(movie.into_metadata().aliases.is_empty());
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
    fn a_name_keeps_its_language_tag() {
        let amelie = recorded::<Movie>("movie_194.json").into_metadata();
        let language_of = |name: &str| {
            let found = amelie.language_names.iter().find(|n| n.name == name);
            found.unwrap_or_else(|| panic!("{name} missing")).language
        };
        let original = "Le Fabuleux Destin d'Amélie Poulain";
        assert_eq!(language_of(original), Some(Language::French));
        assert_eq!(
            language_of("Neymovirna dolya Ameli Pulen"),
            Some(Language::Ukrainian)
        );
        // An untagged title is an Alias with no Language name, so it counts always.
        let untagged = serde_json::from_value::<Movie>(serde_json::json!({
            "TmdbId": 900003,
            "Title": "Quiet Orchard",
            "AlternativeTitles": [{"Title": "Still Orchard"}],
        }))
        .unwrap()
        .into_metadata();
        assert_eq!(untagged.aliases, ["Still Orchard"]);
        assert!(untagged.language_names.is_empty());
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
            old.out_date(None).as_deref(),
            Some("2007-11-19"),
            "out that day"
        );
        let new = dates(1719533);
        assert_eq!(new.cinema.as_deref(), Some("2026-06-22"), "{new:?}");
        assert_eq!(
            new.out_date(None).as_deref(),
            Some("2026-06-22"),
            "out that day"
        );
    }
}
