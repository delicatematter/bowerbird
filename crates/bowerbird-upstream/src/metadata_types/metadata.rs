//! What a metadata source knows about a Title.

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::metadata_types::date;
use crate::metadata_types::language::Language;
use crate::metadata_types::title::{ExternalIds, Kind, LanguageName, title_name};
use crate::text_enum;

/// What a metadata source knows about a title.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
pub struct TitleMetadata {
    pub kind: Kind,
    pub name: String,
    pub year: Option<u16>,
    pub ids: ExternalIds,
    /// A film has exactly one; a show one per episode; a search row none.
    pub parts: Vec<PartMetadata>,
    /// An image URL.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub poster: Option<String>,
    /// See `Title::aliases` in bowerbird-core.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub aliases: Vec<String>,
    /// See `Title::language_names` in bowerbird-core.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub language_names: Vec<LanguageName>,
    /// The name in its original language and script, when it differs from `name`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub original_name: Option<String>,
    /// The source's synopsis of the title. A search row has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overview: Option<String>,
    /// A show's; `None` for a film or when the source does not say.
    #[serde(default)]
    pub status: Option<ShowStatus>,
    #[serde(default)]
    pub facts: TitleFacts,
    /// A show's other episode orders; empty when the source gives none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub orders: Vec<EpisodeOrder>,
    /// TMDB's episodes of a show TheTVDB lists, asked for when the Library holds a special
    /// TheTVDB has no number for. Never sent or stored.
    #[serde(skip)]
    pub tmdb_parts: Vec<PartMetadata>,
}

impl TitleMetadata {
    /// Known by kind, name and year only; the rest is empty, for a struct update to fill.
    pub fn new(kind: Kind, name: impl Into<String>, year: Option<u16>) -> Self {
        Self {
            kind,
            name: name.into(),
            year,
            ids: ExternalIds::default(),
            parts: Vec::new(),
            poster: None,
            aliases: Vec::new(),
            language_names: Vec::new(),
            original_name: None,
            overview: None,
            status: None,
            facts: TitleFacts::default(),
            orders: Vec::new(),
            tmdb_parts: Vec::new(),
        }
    }

    /// Every name in it as Bowerbird keeps one ([`title_name`]).
    #[must_use]
    pub fn with_clean_names(mut self) -> Self {
        let names = std::iter::once(&mut self.name)
            .chain(&mut self.aliases)
            .chain(&mut self.original_name)
            .chain(self.language_names.iter_mut().map(|named| &mut named.name))
            .chain((self.parts.iter_mut()).filter_map(|part| part.name.as_mut()));
        for name in names {
            *name = title_name(name);
        }
        self
    }
}

/// A Title as a search by name lists it: what the search bar shows (poster, name,
/// year, and a show's network beside a namesake), the other names the folder-name matcher
/// reads, and what ranking reads (`votes`, else `name_languages`). The rest is the Title's
/// own lookup.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchRow {
    pub kind: Kind,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub year: Option<u16>,
    pub ids: ExternalIds,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub poster: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub aliases: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub original_name: Option<String>,
    /// A show's first studio.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub network: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub votes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name_languages: Option<u32>,
}

impl From<TitleMetadata> for SearchRow {
    fn from(title: TitleMetadata) -> Self {
        Self {
            kind: title.kind,
            name: title.name,
            year: title.year,
            ids: title.ids,
            poster: title.poster,
            aliases: title.aliases,
            original_name: title.original_name,
            network: (title.kind.is_show())
                .then(|| title.facts.studios.into_iter().next())
                .flatten(),
            votes: title.facts.votes,
            name_languages: title.facts.name_languages,
        }
    }
}

impl From<SearchRow> for TitleMetadata {
    fn from(row: SearchRow) -> Self {
        Self {
            kind: row.kind,
            name: row.name,
            year: row.year,
            ids: row.ids,
            parts: Vec::new(),
            poster: row.poster,
            aliases: row.aliases,
            language_names: Vec::new(),
            original_name: row.original_name,
            overview: None,
            status: None,
            facts: TitleFacts {
                studios: row.network.into_iter().collect(),
                votes: row.votes,
                name_languages: row.name_languages,
                ..TitleFacts::default()
            },
            orders: Vec::new(),
            tmdb_parts: Vec::new(),
        }
    }
}

text_enum! {
    /// One of TheTVDB's episode orders besides the aired one, which numbers the parts.
    pub enum EpisodeOrderName ("episode order") {
        Dvd = "dvd",
        Absolute = "absolute",
        Alternate = "alternate",
        Regional = "regional",
        AlternateDvd = "alternate_dvd",
        AlternateTwo = "alternate_two",
    }
}

/// A show's episodes numbered another way, joined to its parts by TheTVDB's episode id.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
pub struct EpisodeOrder {
    pub order: EpisodeOrderName,
    pub episodes: Vec<OrderedEpisode>,
}

/// Where one episode sits in an episode order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
pub struct OrderedEpisode {
    pub tvdb_id: u64,
    pub season: u32,
    pub number: u32,
}

/// What the source says a title is, as it words it. Automations read it; search ranks by
/// `votes`.

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[serde(default)]
pub struct TitleFacts {
    /// In the source's order: the first is the title's genre.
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
    /// A film's, when its first festival screening was in an earlier year than its own: some
    /// releases are named by it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub premiere_year: Option<u16>,
}

impl TitleFacts {
    /// `original_language` as a Language; none for one Bowerbird does not know.
    pub fn own_language(&self) -> Option<Language> {
        (self.original_language.as_deref()).and_then(Language::named)
    }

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

    pub fn score(self) -> f64 {
        f64::from(self.0) / 10.0
    }

    /// The score in tenths: 78 is 7.8.
    pub fn tenths(self) -> u8 {
        self.0
    }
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

#[cfg(feature = "schemars")]
impl schemars::JsonSchema for Rating {
    fn inline_schema() -> bool {
        true
    }

    fn schema_name() -> std::borrow::Cow<'static, str> {
        "Rating".into()
    }

    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "type": "number",
            "minimum": 0,
            "maximum": 10,
            "description": "The metadata source's users' score out of 10, to a tenth.",
        })
    }
}

text_enum! {
    /// What sort of show the source says a show is. Tags only:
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

text_enum! {
    /// Whether a show may still announce episodes.
    pub enum ShowStatus ("show status") {
        Continuing = "continuing",
        /// Ended or canceled.
        Ended = "ended",
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
pub struct PartMetadata {
    /// `None` for a film, as on `Part`.
    pub season: Option<u32>,
    pub number: Option<u32>,
    pub name: Option<String>,
    pub release_dates: ReleaseDates,
    /// What a level's sizes per hour are measured against.
    #[serde(default)]
    pub running_minutes: Option<u32>,
    /// The episode's number counted across seasons, when the source gives one (TheTVDB).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub absolute: Option<u32>,
    /// TheTVDB's id of the episode, when the source gives one (TheTVDB).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tvdb_id: Option<u64>,
}

/// `YYYY-MM-DD`, `None` when not announced.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
pub struct ReleaseDates {
    pub cinema: Option<String>,
    pub digital: Option<String>,
    pub physical: Option<String>,
    /// An episode's first broadcast or stream: rips appear that day.
    pub air: Option<String>,
}

impl ReleaseDates {
    /// The first UTC day, in days since 1970-01-01, on which the Part is out: its earliest
    /// date.
    ///
    /// An air date alone counts from the end of that day in UTC, the next day's start: it
    /// is the broadcaster's local day with no time, and most broadcasts are in the
    /// evening, so its start would search hours before anything exists. A metadata
    /// source that gives an air time would replace that day here.
    ///
    /// `film_year` is [`Self::film_year`]. A film with no date at all is out from 1 January
    /// after its year: some sources give an old film only its year.
    pub fn out_day(&self, film_year: Option<u16>) -> Option<i64> {
        let day = |date: &Option<String>| date.as_deref().and_then(date::days);
        let announced = [
            day(&self.cinema),
            day(&self.digital),
            day(&self.physical),
            day(&self.air).map(|day| day + 1),
        ];
        if let Some(first) = announced.into_iter().flatten().min() {
            return Some(first);
        }
        film_year.and_then(|year| date::days(&format!("{:04}-01-01", u32::from(year) + 1)))
    }

    /// [`Self::out_day`] as `YYYY-MM-DD`.
    pub fn out_date(&self, film_year: Option<u16>) -> Option<String> {
        self.out_day(film_year).map(date::date)
    }

    /// The year [`Self::out_day`] reads for a Title's Part: a film's, never a show's.
    pub fn film_year(kind: Kind, year: Option<u16>) -> Option<u16> {
        year.filter(|_| kind == Kind::Film)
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

    /// 6.1.
    #[test]
    fn a_film_is_out_at_its_earliest_date() {
        let film = dates(Some("2021-09-15"), Some("2021-11-23"), Some("2022-01-11"));
        assert_eq!(film.out_day(None), date::days("2021-09-15"), "cinema day");
        let physical_only = dates(None, None, Some("2022-01-11"));
        assert_eq!(physical_only.out_day(None), date::days("2022-01-11"));
    }

    #[test]
    fn an_episode_is_out_the_day_after_it_airs() {
        let episode = ReleaseDates {
            air: Some("2025-01-17".to_owned()),
            ..ReleaseDates::default()
        };
        assert_eq!(
            episode.out_day(None),
            date::days("2025-01-18"),
            "airs the evening before"
        );
        assert_eq!(episode.out_date(None).as_deref(), Some("2025-01-18"));
    }

    #[test]
    fn no_dates_is_not_out() {
        assert_eq!(ReleaseDates::default().out_day(None), None, "nothing known");
        assert_eq!(
            dates(None, Some("2021"), None).out_day(None),
            None,
            "bad date"
        );
    }

    /// 6.1.
    #[test]
    fn a_film_with_no_dates_is_out_once_its_year_ends() {
        let none = ReleaseDates::default();
        assert_eq!(none.out_day(Some(2004)), date::days("2005-01-01"));
        let cinema = dates(Some("2004-03-01"), None, None);
        assert_eq!(
            cinema.out_day(Some(2004)),
            cinema.out_day(None),
            "a date wins"
        );
        assert_eq!(ReleaseDates::film_year(Kind::Show, Some(2004)), None);
        assert_eq!(ReleaseDates::film_year(Kind::Film, Some(2004)), Some(2004));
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
