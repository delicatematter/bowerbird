use std::borrow::Cow;

use futures::future::BoxFuture;
use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::date;
use crate::frequency::Frequency;
use crate::operation::{ErrorKind, OperationError};
use crate::text_enum;
use crate::title::{ExternalIds, Kind};

/// Title to Parts and release dates.
pub trait MetadataSource: Send + Sync {
    /// Best match first.
    fn search<'a>(
        &'a self,
        query: &'a TitleQuery,
    ) -> BoxFuture<'a, Result<Vec<TitleMetadata>, OperationError>>;

    /// `not_found` when no Title of this Kind has these ids. The Kind picks the
    /// catalog: a source may number films and shows separately.
    fn lookup<'a>(
        &'a self,
        kind: Kind,
        ids: &'a ExternalIds,
    ) -> BoxFuture<'a, Result<TitleMetadata, OperationError>>;

    /// TheTVDB's id of the show its site links by `slug` (`thetvdb.com/series/<slug>`).
    /// `not_found` when no show has it; with no call from a source that reads no slug.
    fn tvdb_id_by_slug<'a>(&'a self, slug: &'a str) -> BoxFuture<'a, Result<u64, OperationError>> {
        let refused = OperationError::new(
            ErrorKind::NotFound,
            format!("this source reads no TheTVDB slug: {slug}"),
        );
        Box::pin(std::future::ready(Err(refused)))
    }

    /// Requests sent past the cache since start: what the Call budget spends.
    fn requests_sent(&self) -> u64;

    /// Whether a search result for `kind` is the same Title `lookup` returns, so `find` keeps
    /// the one it picked.
    fn searches_whole(&self, _kind: Kind) -> bool {
        false
    }

    /// The refusal every call would get before asking anyone, such as a missing key.
    fn unusable(&self) -> Option<OperationError> {
        None
    }

    /// Its Rate limit's `calls` now; `None` without one.
    fn calls_allowed(&self) -> Option<Frequency> {
        None
    }

    /// Every address of a relay refuses this Bowerbird as too old. Its own Warning,
    /// `relay_too_old`, says so, in place of `metadata_unavailable`. Only `Relay` says yes.
    fn too_old(&self) -> bool {
        false
    }
}

tokio::task_local! {
    static PAST_THE_CACHE: ();
}

/// Runs `call` with every Metadata source asking its service, never its File cache; what
/// comes back is still cached. A task-local, so no trait or layer between carries a flag;
/// a task spawned inside drops it.
pub async fn past_the_cache<F: Future>(call: F) -> F::Output {
    PAST_THE_CACHE.scope((), call).await
}

/// Whether the running call is inside [`past_the_cache`].
pub fn is_past_the_cache() -> bool {
    PAST_THE_CACHE.try_with(|()| ()).is_ok()
}

text_enum! {
    /// Which service a Metadata source asks.
    pub enum MetadataSourceName ("metadata source") {
        /// The Movie Database: films and shows.
        Tmdb = "tmdb",
        /// Sonarr's Skyhook, TheTVDB's data: shows.
        Skyhook = "skyhook",
        /// Radarr's metadata service: films.
        RadarrMetadata = "radarr_metadata",
        /// TheTVDB, read with the user's key: shows.
        Tvdb = "tvdb",
        /// A relay: TMDB for films, TheTVDB for shows.
        Relay = "relay",
    }
}

impl MetadataSourceName {
    /// As people call it.
    pub fn label(self) -> &'static str {
        match self {
            Self::Tmdb => "TMDB",
            Self::Skyhook => "Skyhook",
            Self::RadarrMetadata => "Radarr's metadata service",
            Self::Tvdb => "TheTVDB",
            Self::Relay => "Relay",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TitleQuery {
    pub kind: Kind,
    pub name: String,
    pub year: Option<u16>,
}

/// What a metadata source knows about a Title.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TitleMetadata {
    pub kind: Kind,
    pub name: String,
    pub year: Option<u16>,
    pub ids: ExternalIds,
    /// A film has exactly one; a show one per episode.
    pub parts: Vec<PartMetadata>,
    /// An image URL.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub poster: Option<String>,
    /// See [`Title::aliases`](crate::Title::aliases).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub aliases: Vec<String>,
    /// The name in its original language and script, when it differs from `name`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub original_name: Option<String>,
    /// The source's synopsis, to tell same-named Titles apart.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overview: Option<String>,
    /// A show's; `None` for a film or when the source does not say.
    #[serde(default)]
    pub status: Option<ShowStatus>,
    #[serde(default)]
    pub facts: TitleFacts,
    /// A show's other Episode orders; empty when the source gives none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub orders: Vec<EpisodeOrder>,
}

text_enum! {
    /// One of TheTVDB's episode orders besides the aired one, which numbers the Parts.
    pub enum EpisodeOrderName ("episode order") {
        Dvd = "dvd",
        Absolute = "absolute",
        Alternate = "alternate",
        Regional = "regional",
        AlternateDvd = "alternate_dvd",
        AlternateTwo = "alternate_two",
    }
}

/// A show's episodes numbered another way, joined to its Parts by TheTVDB's episode id.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct EpisodeOrder {
    pub order: EpisodeOrderName,
    pub episodes: Vec<OrderedEpisode>,
}

/// Where one episode sits in an Episode order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct OrderedEpisode {
    pub tvdb_id: u64,
    pub season: u32,
    pub number: u32,
}

/// What the source says a Title is, as it words it. The Classifier reads genres, keywords,
/// `original_language` and `show_type`, never studios or countries (#1947); search ranks by
/// `votes`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct TitleFacts {
    /// In the source's order: the first is the Title's genre.
    pub genres: Vec<String>,
    /// Finer than genres: `stand-up comedy`, `based on novel`.
    pub keywords: Vec<String>,
    /// A film's production companies, a show's networks.
    pub studios: Vec<String>,
    /// ISO 639-1, e.g. `en`.
    pub original_language: Option<String>,
    /// ISO 3166-1, e.g. `US`.
    pub countries: Vec<String>,
    /// A show's; see ShowType.
    pub show_type: Option<ShowType>,
    pub rating: Option<Rating>,
    /// How many people rated it at the source: how well known it is. Search ranks by it.
    pub votes: Option<u64>,
    /// How many languages the source names it in. Search reads it where `votes` is absent.
    pub name_languages: Option<u32>,
}

impl TitleFacts {
    /// The Title's genre: the source's first.
    pub fn genre(&self) -> Option<String> {
        self.genres
            .iter()
            .find(|genre| !genre.trim().is_empty())
            .cloned()
    }
}

/// A source's users' score out of 10, to a tenth: `7.8`. Every built-in source that gives
/// one scores out of 10, so no scale is stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Rating(u8);

impl Rating {
    /// `None` with no votes: a source reads 0 then, which is no score.
    pub fn out_of_ten(score: f64, votes: u64) -> Option<Self> {
        if votes == 0 || !(0.0..=10.0).contains(&score) {
            return None;
        }
        // 0 to 100 after the check above.
        Some(Self((score * 10.0).round() as u8))
    }

    /// `None` when the score is text that is not a number.
    pub fn from_source(rating: &SourceRating) -> Option<Self> {
        let score = match &rating.value {
            Score::Number(number) => *number,
            Score::Text(text) => text.trim().parse().ok()?,
        };
        Self::out_of_ten(score, rating.count)
    }

    pub fn score(self) -> f64 {
        f64::from(self.0) / 10.0
    }

    /// The score in tenths: 78 is 7.8.
    pub fn tenths(self) -> u8 {
        self.0
    }

    /// `None` above 100, which is past 10.
    pub fn from_tenths(tenths: u8) -> Option<Self> {
        (tenths <= 100).then_some(Self(tenths))
    }
}

/// A users' score, a number or text, and how many voted: `count` and `value` from Skyhook,
/// `Count` and `Value` from Radarr's metadata service. Any other shape fails the whole
/// answer: neither service sends one.
#[derive(Debug, Deserialize)]
pub struct SourceRating {
    #[serde(alias = "Count")]
    pub count: u64,
    #[serde(alias = "Value")]
    value: Score,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum Score {
    Number(f64),
    Text(String),
}

impl Serialize for Rating {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_f64(self.score())
    }
}

impl<'de> Deserialize<'de> for Rating {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let score = f64::deserialize(deserializer)?;
        Self::out_of_ten(score, 1)
            .ok_or_else(|| serde::de::Error::custom(format!("rating {score} is not 0 to 10")))
    }
}

impl JsonSchema for Rating {
    fn inline_schema() -> bool {
        true
    }

    fn schema_name() -> Cow<'static, str> {
        "Rating".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({
            "type": "number",
            "minimum": 0,
            "maximum": 10,
            "description": "The metadata source's users' score out of 10, to a tenth.",
        })
    }
}

text_enum! {
    /// What sort of show the source says a show is. Tags only, apart from `tag::suggested`:
    /// a miniseries is placed and numbered like any show.
    pub enum ShowType ("show type") {
        Scripted = "scripted",
        Miniseries = "miniseries",
        TalkShow = "talk_show",
        News = "news",
        Reality = "reality",
        Documentary = "documentary",
    }
}

impl ShowType {
    /// The Classifier's Tag for it: none for a scripted show, the common case.
    pub fn tag(self) -> Option<&'static str> {
        match self {
            Self::Miniseries => Some("miniseries"),
            Self::TalkShow => Some("talk-show"),
            Self::News => Some("news"),
            Self::Reality => Some("reality"),
            Self::Documentary => Some("documentary"),
            Self::Scripted => None,
        }
    }
}

text_enum! {
    /// Whether a show may still announce episodes.
    pub enum ShowStatus ("show status") {
        Continuing = "continuing",
        /// Ended or canceled.
        Ended = "ended",
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PartMetadata {
    /// `None` for a film, as on `Part`.
    pub season: Option<u32>,
    pub number: Option<u32>,
    pub name: Option<String>,
    pub release_dates: ReleaseDates,
    /// What a Level's sizes per hour are measured against.
    #[serde(default)]
    pub running_minutes: Option<u32>,
    /// The episode's number counted across seasons, when the source gives one (Skyhook).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub absolute: Option<u32>,
    /// TheTVDB's id of the episode, when the source gives one (TheTVDB, Skyhook).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tvdb_id: Option<u64>,
}

/// `YYYY-MM-DD`, `None` when not announced. A fresh cinema date alone means only cams
/// exist; see [`ReleaseDates::out_day`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ReleaseDates {
    pub cinema: Option<String>,
    pub digital: Option<String>,
    pub physical: Option<String>,
    /// An episode's first broadcast or stream: rips appear that day.
    pub air: Option<String>,
}

/// With neither a digital nor a physical date on record, a film counts as out this long
/// after its cinema date: older films often have only that one.
const CINEMA_ONLY_OUT_AFTER_DAYS: i64 = 90;

impl ReleaseDates {
    /// The first UTC day, in days since 1970-01-01, on which the Part is out.
    ///
    /// An air date alone counts from the end of that day in UTC, the next day's start: it
    /// is the broadcaster's local day with no time, and most broadcasts are in the
    /// evening, so its start would search hours before anything exists. A metadata
    /// source that gives an air time would replace that day here.
    pub fn out_day(&self) -> Option<i64> {
        let day = |date: &Option<String>| date.as_deref().and_then(date::days);
        let announced = [
            day(&self.digital),
            day(&self.physical),
            day(&self.air).map(|day| day + 1),
        ];
        if let Some(first) = announced.into_iter().flatten().min() {
            return Some(first);
        }
        day(&self.cinema).map(|day| day + CINEMA_ONLY_OUT_AFTER_DAYS)
    }

    /// [`Self::out_day`] as `YYYY-MM-DD`.
    pub fn out_date(&self) -> Option<String> {
        self.out_day().map(date::date)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dates(cinema: Option<&str>, digital: Option<&str>, physical: Option<&str>) -> ReleaseDates {
        ReleaseDates {
            cinema: cinema.map(str::to_owned),
            digital: digital.map(str::to_owned),
            physical: physical.map(str::to_owned),
            air: None,
        }
    }

    #[test]
    fn out_at_the_digital_or_physical_date() {
        let film = dates(Some("2021-09-15"), Some("2021-11-23"), Some("2022-01-11"));
        assert_eq!(film.out_day(), date::days("2021-11-23"), "digital day");
        let physical_only = dates(Some("2021-09-15"), None, Some("2022-01-11"));
        assert_eq!(physical_only.out_day(), date::days("2022-01-11"));
    }

    #[test]
    fn an_announced_date_beats_the_cinema_rule() {
        let film = dates(Some("2020-01-01"), Some("2030-01-01"), None);
        assert_eq!(film.out_day(), date::days("2030-01-01"));
    }

    #[test]
    fn cinema_only_is_out_after_ninety_days() {
        let film = dates(Some("2021-01-01"), None, None);
        assert_eq!(film.out_day(), date::days("2021-04-01"), "day 90");
    }

    #[test]
    fn an_episode_is_out_the_day_after_it_airs() {
        let episode = ReleaseDates {
            air: Some("2025-01-17".to_owned()),
            ..ReleaseDates::default()
        };
        assert_eq!(
            episode.out_day(),
            date::days("2025-01-18"),
            "airs the evening before"
        );
        assert_eq!(episode.out_date().as_deref(), Some("2025-01-18"));
    }

    #[test]
    fn no_dates_is_not_out() {
        assert_eq!(ReleaseDates::default().out_day(), None, "nothing known");
        assert_eq!(dates(None, Some("2021"), None).out_day(), None, "bad date");
    }

    #[test]
    fn a_rating_is_stored_and_served_as_its_score() {
        let rating = Rating::out_of_ten(7.83, 12).unwrap();
        assert_eq!(
            serde_json::to_value(rating).unwrap(),
            serde_json::json!(7.8)
        );
        let back: Rating = serde_json::from_value(serde_json::json!(7.8)).unwrap();
        assert_eq!(back, rating);
        assert!(serde_json::from_value::<Rating>(serde_json::json!(11)).is_err());
        assert_eq!(Rating::out_of_ten(10.4, 5), None, "past the scale");
    }
}
