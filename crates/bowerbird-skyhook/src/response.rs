//! Skyhook's JSON, read into the crossing types. Only the fields we use; serde skips the
//! rest. Lists may come as `null`, so each is an `Option`.

use bowerbird_core::date::{day, year};
use bowerbird_core::plugin::{
    PartMetadata, Rating, ReleaseDates, ShowStatus, TitleFacts, TitleMetadata,
};
use bowerbird_core::title::{aliases, non_empty};
use bowerbird_core::{ExternalIds, Kind, Language};
use bowerbird_tvdb::codes;
use serde::Deserialize;

/// `GET /search/en/?term=` answers a list of these without episodes; `GET /shows/en/{id}`
/// one with them.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Show {
    pub tvdb_id: u64,
    pub title: String,
    #[serde(default)]
    pub overview: Option<String>,
    #[serde(default)]
    pub first_aired: Option<String>,
    #[serde(default)]
    pub tmdb_id: Option<u64>,
    #[serde(default)]
    pub imdb_id: Option<String>,
    /// `Continuing`, `Ended` or `Upcoming`.
    #[serde(default)]
    pub status: Option<String>,
    /// Minutes, the show's usual.
    #[serde(default)]
    pub runtime: Option<u32>,
    #[serde(default)]
    pub network: Option<String>,
    /// ISO 639-2, e.g. `eng`.
    #[serde(default)]
    pub original_language: Option<String>,
    /// ISO 3166-1 alpha-3, lowercase.
    #[serde(default)]
    pub original_country: Option<String>,
    #[serde(default)]
    pub genres: Option<Vec<String>>,
    /// TheTVDB's users' score: `{"count": 1200, "value": 8.6}`, in Sonarr's shape; #1838
    /// checks it against a recorded answer; #1941 types it.
    #[serde(default)]
    pub rating: Option<serde_json::Value>,
    #[serde(default)]
    pub images: Option<Vec<Image>>,
    #[serde(default)]
    pub alternative_titles: Option<Vec<AlternativeTitle>>,
    #[serde(default)]
    pub episodes: Option<Vec<Episode>>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Image {
    pub cover_type: String,
    pub url: String,
}

#[derive(Debug, Deserialize)]
pub struct AlternativeTitle {
    pub title: String,
}

/// Numbered as TheTVDB airs them; specials are season 0.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Episode {
    pub season_number: u32,
    pub episode_number: u32,
    #[serde(default)]
    pub absolute_episode_number: Option<u32>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub air_date: Option<String>,
    /// Minutes.
    #[serde(default)]
    pub runtime: Option<u32>,
    /// TheTVDB's id of the episode.
    #[serde(default)]
    pub tvdb_id: Option<u64>,
}

impl Show {
    /// One Part per episode, in season and episode order. An episode with no running time
    /// takes the show's.
    pub fn into_metadata(self, kind: Kind) -> TitleMetadata {
        let usual = self.runtime.filter(|m| *m > 0);
        let mut parts: Vec<PartMetadata> = self
            .episodes
            .unwrap_or_default()
            .into_iter()
            .map(|episode| PartMetadata {
                season: Some(episode.season_number),
                number: Some(episode.episode_number),
                name: non_empty(episode.title).filter(|name| name != "TBA"),
                release_dates: ReleaseDates {
                    air: episode.air_date.as_deref().and_then(day),
                    ..ReleaseDates::default()
                },
                running_minutes: episode.runtime.filter(|m| *m > 0).or(usual),
                absolute: episode.absolute_episode_number.filter(|n| *n > 0),
                tvdb_id: episode.tvdb_id.filter(|id| *id > 0),
            })
            .collect();
        parts.sort_by_key(|part| (part.season, part.number));
        parts.dedup_by_key(|part| (part.season, part.number));
        let genres = self.genres.unwrap_or_default();
        let show_type = codes::show_type(&genres);
        let poster = self
            .images
            .unwrap_or_default()
            .into_iter()
            .find(|image| image.cover_type.eq_ignore_ascii_case("poster"))
            .map(|image| image.url);
        let others = self
            .alternative_titles
            .unwrap_or_default()
            .into_iter()
            .map(|t| t.title);
        let original_language = self
            .original_language
            .as_deref()
            .and_then(Language::two_letter)
            .map(str::to_owned);
        let countries = self
            .original_country
            .as_deref()
            .and_then(codes::country)
            .map(str::to_owned)
            .into_iter()
            .collect();
        TitleMetadata {
            kind,
            // Skyhook names a show in English; its original name is not given.
            original_name: None,
            overview: non_empty(self.overview),
            aliases: aliases(&self.title, others),
            year: self.first_aired.as_deref().and_then(year),
            name: self.title,
            ids: ExternalIds {
                tvdb_id: Some(self.tvdb_id),
                tmdb_id: self.tmdb_id.filter(|id| *id > 0),
                imdb_id: non_empty(self.imdb_id),
            },
            parts,
            poster,
            status: self.status.as_deref().and_then(show_status),
            facts: TitleFacts {
                genres,
                keywords: Vec::new(),
                studios: non_empty(self.network).into_iter().collect(),
                original_language,
                countries,
                show_type,
                rating: self.rating.as_ref().and_then(Rating::from_votes),
                votes: (self.rating.as_ref()).and_then(|rating| rating.get("count")?.as_u64()),
                name_languages: None,
            },
            orders: Vec::new(),
        }
    }
}

fn show_status(status: &str) -> Option<ShowStatus> {
    match status {
        "Ended" => Some(ShowStatus::Ended),
        "Continuing" | "Upcoming" => Some(ShowStatus::Continuing),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bowerbird_core::plugin::ShowType;

    fn recorded(name: &str) -> Show {
        let path = format!(
            "{}/tests/fixtures/recorded/{name}",
            env!("CARGO_MANIFEST_DIR")
        );
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap()
    }

    #[test]
    fn friends_has_236_episodes_as_thetvdb_airs_them() {
        let friends = recorded("show_79168.json").into_metadata(Kind::Show);
        let aired: Vec<&PartMetadata> = friends
            .parts
            .iter()
            .filter(|part| part.season != Some(0))
            .collect();
        assert_eq!(aired.len(), 236);
        assert_eq!(friends.ids.tvdb_id, Some(79168));
        assert_eq!(friends.ids.tmdb_id, Some(1668));
        assert_eq!(friends.ids.imdb_id.as_deref(), Some("tt0108778"));
        assert_eq!(friends.year, Some(1994));
        assert_eq!(friends.status, Some(ShowStatus::Ended));
        assert_eq!(friends.facts.studios, ["NBC"]);
        assert_eq!(friends.facts.original_language.as_deref(), Some("en"));
        assert_eq!(friends.facts.countries, ["US"]);
        assert_eq!(friends.aliases, ["Six of One"]);
        assert!(
            friends
                .poster
                .as_deref()
                .is_some_and(|p| p.contains("posters"))
        );
        let first = aired[0];
        assert_eq!((first.season, first.number), (Some(1), Some(1)));
        assert_eq!(first.release_dates.air.as_deref(), Some("1994-09-22"));
        assert!(first.name.is_some());
        assert!(first.running_minutes.is_some());
        assert_eq!(first.absolute, Some(1));
    }

    /// The recorded answers were trimmed of `rating`; these are made up in Sonarr's shape.
    #[test]
    fn a_show_has_its_genre_and_rating_and_none_without_votes() {
        let show = |rating: serde_json::Value| -> TitleMetadata {
            serde_json::from_value::<Show>(serde_json::json!({
                "tvdbId": 900001,
                "title": "Harbor Lights",
                "genres": ["Drama", "Mini-Series"],
                "rating": rating,
            }))
            .unwrap()
            .into_metadata(Kind::Show)
        };
        let rated = show(serde_json::json!({"count": 1200, "value": "8.6"}));
        assert_eq!(rated.facts.genre().as_deref(), Some("Drama"));
        assert_eq!(rated.facts.rating.map(Rating::score), Some(8.6));
        assert_eq!(rated.facts.votes, Some(1200));
        let number = show(serde_json::json!({"count": 3, "value": 7.25}));
        assert_eq!(number.facts.rating.map(Rating::score), Some(7.3));
        let unrated = show(serde_json::json!({"count": 0, "value": 0}));
        assert_eq!(unrated.facts.rating, None, "no votes is no score");
        let odd = show(serde_json::json!("8.6"));
        assert_eq!(odd.facts.rating, None, "another shape is no rating");
    }

    /// The recorded answers were trimmed of `tvdbId`; this one is made up in their shape.
    #[test]
    fn an_episode_keeps_its_tvdb_id() {
        let show: Show = serde_json::from_value(serde_json::json!({
            "tvdbId": 900001,
            "title": "Harbor Lights",
            "episodes": [
                {"seasonNumber": 1, "episodeNumber": 1, "tvdbId": 9100101},
                {"seasonNumber": 1, "episodeNumber": 2},
            ],
        }))
        .unwrap();
        let ids: Vec<Option<u64>> = show
            .into_metadata(Kind::Show)
            .parts
            .iter()
            .map(|part| part.tvdb_id)
            .collect();
        assert_eq!(ids, [Some(9100101), None]);
    }

    #[test]
    fn an_anime_keeps_its_absolute_numbers() {
        let titan = recorded("show_267440.json").into_metadata(Kind::Show);
        let last = titan.parts.last().unwrap();
        assert_eq!((last.season, last.number), (Some(4), Some(30)));
        assert_eq!(last.absolute, Some(89));
        assert_eq!(titan.facts.original_language.as_deref(), Some("ja"));
        assert_eq!(titan.facts.countries, ["JP"]);
    }

    #[test]
    fn genres_tell_a_talk_show_and_nothing_else_is_guessed() {
        let daily = recorded("show_71256.json").into_metadata(Kind::Show);
        assert_eq!(daily.facts.show_type, Some(ShowType::TalkShow));
        let severance = recorded("show_371980.json").into_metadata(Kind::Show);
        assert_eq!(severance.facts.show_type, None, "scripted is not told");
        assert!(
            daily
                .parts
                .iter()
                .all(|part| part.name.as_deref() != Some("TBA")),
            "a placeholder name is no name"
        );
    }

    #[test]
    fn a_show_thetvdb_alone_knows_has_only_its_tvdb_id() {
        let looney = recorded("show_72514.json").into_metadata(Kind::Show);
        assert_eq!(
            looney.ids,
            ExternalIds {
                tvdb_id: Some(72514),
                ..ExternalIds::default()
            }
        );
        assert!(looney.parts.len() > 1000);
    }

    #[test]
    fn skyhook_codes_the_old_map_lacked_keep_their_language() {
        let mut lost = Vec::new();
        for code in [
            "mal", "vie", "hrv", "lit", "bul", "cat", "slk", "srp", "ben", "urd",
        ] {
            let mut show = recorded("show_79168.json");
            show.original_language = Some(code.into());
            if show
                .into_metadata(Kind::Show)
                .facts
                .original_language
                .is_none()
            {
                lost.push(code);
            }
        }
        assert!(lost.is_empty(), "no language for {lost:?}");
    }
}
