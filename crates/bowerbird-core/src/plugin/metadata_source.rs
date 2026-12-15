use futures::future::BoxFuture;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::date;
use crate::frequency::Frequency;
use crate::operation::OperationError;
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

/// What the Classifier reads besides Kind and year, as the source words it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct TitleFacts {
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
/// exist; see [`ReleaseDates::is_out`].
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
    /// Whether a Part is out on `today` (`YYYY-MM-DD`), so Releases can exist.
    pub fn is_out(&self, today: &str) -> bool {
        let today = date::days(today);
        self.out_day()
            .zip(today)
            .is_some_and(|(out, today)| out <= today)
    }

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
        assert!(!film.is_out("2021-11-22"), "cinema only: cams");
        assert!(film.is_out("2021-11-23"), "digital day");
        let physical_only = dates(Some("2021-09-15"), None, Some("2022-01-11"));
        assert!(!physical_only.is_out("2022-01-10"), "before physical");
        assert!(physical_only.is_out("2022-01-11"), "physical day");
    }

    #[test]
    fn an_announced_date_beats_the_cinema_rule() {
        let film = dates(Some("2020-01-01"), Some("2030-01-01"), None);
        assert!(!film.is_out("2026-01-01"), "digital is announced for later");
    }

    #[test]
    fn cinema_only_is_out_after_ninety_days() {
        let film = dates(Some("2021-01-01"), None, None);
        assert!(!film.is_out("2021-03-31"), "day 89");
        assert!(film.is_out("2021-04-01"), "day 90");
    }

    #[test]
    fn an_episode_is_out_the_day_after_it_airs() {
        let episode = ReleaseDates {
            air: Some("2025-01-17".to_owned()),
            ..ReleaseDates::default()
        };
        assert!(!episode.is_out("2025-01-17"), "airs this evening");
        assert!(episode.is_out("2025-01-18"));
        assert_eq!(episode.out_day(), date::days("2025-01-18"));
        assert_eq!(episode.out_date().as_deref(), Some("2025-01-18"));
    }

    #[test]
    fn no_dates_is_not_out() {
        assert!(
            !ReleaseDates::default().is_out("2026-01-01"),
            "nothing known"
        );
        assert!(
            !dates(None, Some("2021"), None).is_out("2026-01-01"),
            "bad date"
        );
    }
}
