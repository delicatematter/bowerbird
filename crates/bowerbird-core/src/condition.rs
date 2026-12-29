//! What a condition tests of a Title, and what an Automation's code reads of it.

use std::collections::BTreeSet;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::config::ValidationError;
use crate::id::{ConfigItemId, ListId};
use crate::language::Language;
use crate::plugin::{Rating, ShowStatus, ShowType, TitleFacts, TitleMetadata};
use crate::tag::Tag;
use crate::text_enum;
use crate::title::{Kind, comparable};

/// One test of one fact. Text is compared by its letters and digits, whatever the case or
/// accents.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(extend("x-order" = ["fact", "test", "values"]))]
pub struct Condition {
    /// What to read of the Title.
    ///
    /// `studio` is a film's, `network` a show's. `list` is a List the Title is or was on, by its
    /// id.
    pub fact: RuleFact,
    /// How the fact is compared with the values.
    ///
    /// `is`: a value is the fact. `is_not`: none is, also when the source does not say.
    /// `contains`: a value is part of the fact, for text such as a genre or a studio. `from`
    /// and `to`: at least and at most the one value, for a number. No test holds on a fact of
    /// the `enumerated` triggers that is not known.
    pub test: RuleTest,
    /// What to compare it with: any one is enough.
    ///
    /// A kind, show_type or status takes its word, a country its two-letter code, a language its
    /// code or English name, `ongoing`, `wanted` and `new_episodes` `yes` or `no`.
    #[schemars(example = ["Anime"])]
    pub values: Vec<String>,
}

text_enum! {
    pub enum RuleMatch ("way to match") {
        All = "all",
        Any = "any",
    }
}

text_enum! {
    pub enum RuleFact ("fact") {
        Kind = "kind",
        Genre = "genre",
        Keyword = "keyword",
        GenreOrKeyword = "genre_or_keyword",
        Studio = "studio",
        Network = "network",
        OriginalLanguage = "original_language",
        Country = "country",
        ShowType = "show_type",
        Status = "status",
        Year = "year",
        Rating = "rating",
        Votes = "votes",
        List = "list",
        Tag = "tag",
        /// A season's: more episodes of it may still come.
        Ongoing = "ongoing",
        /// Any of it is wanted.
        Wanted = "wanted",
        /// A show's: episodes announced later are wanted.
        NewEpisodes = "new_episodes",
        /// A film counts as one.
        EpisodesInLibrary = "episodes_in_library",
        /// Every one listed, Specials and those not out yet included.
        EpisodesTotal = "episodes_total",
        /// Held ones, empty unless a player lists it; a film counts as one.
        EpisodesPlayed = "episodes_played",
        EpisodesUnplayed = "episodes_unplayed",
        /// Since its latest play, empty when none has a date.
        DaysSincePlayed = "days_since_played",
        /// Since its newest file came.
        DaysSinceAdded = "days_since_added",
        SizeGb = "size_gb",
    }
}

text_enum! {
    /// A fact an action can add as Tags.
    pub enum TagFact ("fact to add") {
        Kind = "kind",
        Genre = "genre",
        Keyword = "keyword",
        Studio = "studio",
        Network = "network",
        /// By its English name.
        OriginalLanguage = "original_language",
        Country = "country",
        ShowType = "show_type",
        /// `1990s`.
        Decade = "decade",
    }
}

text_enum! {
    pub enum RuleTest ("test") {
        Is = "is",
        IsNot = "is_not",
        Contains = "contains",
        From = "from",
        To = "to",
    }
}

impl RuleMatch {
    /// Whether `conditions`, all of them on the fact `tag`, hold for a Title with `tags`.
    pub fn holds_by_tags(self, conditions: &[Condition], tags: &[Tag]) -> bool {
        let mut each = conditions.iter();
        match self {
            Self::All => each.all(|condition| condition.holds_by_tags(tags)),
            Self::Any => conditions.is_empty() || each.any(|one| one.holds_by_tags(tags)),
        }
    }
}

impl RuleFact {
    /// Whether it is yes or no.
    pub fn is_yes_or_no(self) -> bool {
        matches!(self, Self::Ongoing | Self::Wanted | Self::NewEpisodes)
    }

    /// Whether only the `enumerated` triggers know it.
    pub fn is_of_what_is_held(self) -> bool {
        self.is_yes_or_no() || self.is_count_of_held()
    }

    fn is_count_of_held(self) -> bool {
        matches!(
            self,
            Self::EpisodesInLibrary
                | Self::EpisodesTotal
                | Self::EpisodesPlayed
                | Self::EpisodesUnplayed
                | Self::DaysSincePlayed
                | Self::DaysSinceAdded
                | Self::SizeGb
        )
    }

    /// `testsOf` in `ui/src/conditions.ts` is the same.
    fn takes(self, test: RuleTest) -> bool {
        match test {
            RuleTest::Is => true,
            // It would hold on a fact not known, and mark what nobody watched.
            RuleTest::IsNot => !self.is_of_what_is_held(),
            RuleTest::Contains => matches!(
                self,
                Self::Genre
                    | Self::Keyword
                    | Self::GenreOrKeyword
                    | Self::Studio
                    | Self::Network
                    | Self::Tag
            ),
            RuleTest::From | RuleTest::To => {
                matches!(self, Self::Year | Self::Rating | Self::Votes) || self.is_count_of_held()
            }
        }
    }

    /// Why `raw` is no value of this fact: what it takes.
    fn refuses(self, raw: &str) -> Option<String> {
        let raw = raw.trim();
        let (reads, takes) = match self {
            Self::Kind => return word(raw, Kind::ALL.iter().map(|kind| kind.as_str())),
            Self::ShowType => return word(raw, ShowType::ALL.iter().map(|word| word.as_str())),
            Self::Status => return word(raw, ShowStatus::ALL.iter().map(|word| word.as_str())),
            Self::Ongoing | Self::Wanted | Self::NewEpisodes => {
                return word(raw, ["yes", "no"].into_iter());
            }
            Self::Tag => (Tag::new(raw).is_some(), "a Tag"),
            Self::Genre | Self::Keyword | Self::GenreOrKeyword | Self::Studio | Self::Network => {
                (!comparable(raw).is_empty(), "text with a letter or digit")
            }
            Self::List => (ConfigItemId::try_new(raw).is_ok(), "a List's name"),
            Self::OriginalLanguage => (
                language(raw).is_some(),
                "a language's code or English name, like ja or japanese",
            ),
            Self::Country => (
                raw.len() == 2 && raw.bytes().all(|b| b.is_ascii_alphabetic()),
                "a two-letter country code, like JP",
            ),
            Self::Year
            | Self::Votes
            | Self::EpisodesInLibrary
            | Self::EpisodesTotal
            | Self::EpisodesPlayed
            | Self::EpisodesUnplayed
            | Self::DaysSincePlayed
            | Self::DaysSinceAdded => (raw.parse::<u32>().is_ok(), "a whole number"),
            Self::SizeGb => (is_decimal(raw), "a number, like 40 or 2.5"),
            Self::Rating => (
                (raw.parse::<f64>().ok())
                    .and_then(|score| Rating::out_of_ten(score, 1))
                    .is_some(),
                "a number from 0 to 10",
            ),
        };
        (!reads).then(|| takes.to_owned())
    }
}

/// Digits, with a point between them at most: what a script can hold as it is typed.
fn is_decimal(raw: &str) -> bool {
    let digits = |part: &str| !part.is_empty() && part.bytes().all(|c| c.is_ascii_digit());
    raw.len() <= 15
        && raw.split_once('.').map_or_else(
            || digits(raw),
            |(whole, rest)| digits(whole) && digits(rest),
        )
}

/// Refuses `raw` unless it is one of `words`: names them, never what was typed.
fn word(raw: &str, words: impl Iterator<Item = &'static str> + Clone) -> Option<String> {
    (!words.clone().any(|word| word == raw))
        .then(|| format!("one of {}", words.collect::<Vec<_>>().join(", ")))
}

/// A Language's English name, or a code Bowerbird has no name for.
fn language(raw: &str) -> Option<String> {
    let raw = raw.to_lowercase();
    let known = Language::named(&raw);
    match known {
        Some(language) => Some(language.as_str().to_owned()),
        None => (matches!(raw.len(), 2 | 3) && raw.bytes().all(|b| b.is_ascii_lowercase()))
            .then_some(raw),
    }
}

/// What Bowerbird knows of a Title.
#[derive(Debug, Clone, Copy)]
pub struct Known<'a> {
    pub kind: Kind,
    pub year: Option<u16>,
    pub status: Option<ShowStatus>,
    /// The Lists it is or was on; `None` for a Title Bowerbird does not have.
    pub lists: Option<&'a BTreeSet<ListId>>,
    /// `None` before a source was asked.
    pub facts: Option<&'a TitleFacts>,
    /// A show's seasons.
    pub seasons: &'a [SeasonYear],
}

/// A season and the year its first episode aired.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SeasonYear {
    pub number: u32,
    pub year: Option<u16>,
}

/// What an Automation's code reads of a Title. A fact the source does not give is an empty
/// text or list; before a source was asked it is `null`, and only `kind`, `year`, `list`,
/// `tags` and `name` can hold.
#[derive(Debug, Clone, Default, PartialEq, Serialize, JsonSchema)]
pub struct TitleValues {
    pub name: String,
    pub kind: String,
    pub year: serde_json::Value,
    pub decade: String,
    pub genre: Option<Vec<String>>,
    pub keyword: Option<Vec<String>>,
    pub studio: Option<Vec<String>>,
    pub network: Option<Vec<String>>,
    /// Its English name.
    pub original_language: Option<String>,
    /// Two-letter codes.
    pub country: Option<Vec<String>>,
    pub show_type: Option<String>,
    pub status: Option<String>,
    pub rating: serde_json::Value,
    pub votes: serde_json::Value,
    /// The ids of the Lists it is or was on.
    pub list: Vec<String>,
    pub tags: Vec<String>,
    pub seasons: Vec<SeasonYear>,
    /// Its files in the Library.
    pub files: Vec<HeldFile>,
    /// A show's: episodes announced later are wanted. `null` but at the `enumerated` triggers.
    pub new_episodes: Option<bool>,
    #[serde(flatten)]
    pub held: HeldValues,
}

/// One season, as an Automation's code reads it.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct SeasonValues {
    pub number: u32,
    /// More episodes of it may still come: the show has not ended, and no later season is listed.
    pub ongoing: bool,
    #[serde(flatten)]
    pub held: HeldValues,
}

/// What is held and wanted of a film, a show or a season; each `null` but at the `enumerated`
/// triggers.
#[derive(Debug, Clone, Default, PartialEq, Serialize, JsonSchema)]
pub struct HeldValues {
    /// Any of it is.
    pub wanted: Option<bool>,
    /// 1 for a film held.
    pub episodes_in_library: Option<u32>,
    /// Every one listed, Specials and those not out yet included; 1 for a film.
    pub episodes_total: Option<u32>,
    /// Held ones; 1 for a film played. `null` unless a player lists it.
    pub episodes_played: Option<u32>,
    /// Held ones; 1 for a film not played. `null` unless a player lists it.
    pub episodes_unplayed: Option<u32>,
    /// Whole days; `null` when no play has a date.
    pub days_since_played: Option<u32>,
    /// Whole days since its newest file came; `null` with no file.
    pub days_since_added: Option<u32>,
    pub size_gb: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct HeldFile {
    pub name: String,
    pub size_gb: f64,
}

impl HeldFile {
    pub fn new(name: String, bytes: u64) -> Self {
        let size_gb = gigabytes(bytes);
        Self { name, size_gb }
    }
}

/// To one decimal, as the pages show it.
#[expect(clippy::cast_precision_loss, reason = "a file is far below 2^53 bytes")]
pub fn gigabytes(bytes: u64) -> f64 {
    (bytes as f64 / 100_000_000.0).round() / 10.0
}

impl<'a> From<&'a TitleMetadata> for Known<'a> {
    fn from(metadata: &'a TitleMetadata) -> Self {
        Self {
            kind: metadata.kind,
            year: metadata.year,
            status: metadata.status,
            lists: None,
            facts: Some(&metadata.facts),
            seasons: &[],
        }
    }
}

impl Known<'_> {
    /// The facts as an Automation's code reads them, in the form [`Condition::canonical`]
    /// writes a value to compare with.
    pub fn values(&self, name: &str, tags: Vec<String>) -> TitleValues {
        let unknown = || serde_json::Value::from("");
        let said = self.facts;
        let word = |word: Option<&'static str>| said.map(|_| word.unwrap_or_default().to_owned());
        TitleValues {
            name: name.to_owned(),
            kind: self.kind.as_str().to_owned(),
            year: self.year.map_or_else(unknown, Into::into),
            decade: (self.year).map_or_else(String::new, |year| format!("{}s", year / 10 * 10)),
            genre: said.map(|facts| facts.genres.clone()),
            keyword: said.map(|facts| facts.keywords.clone()),
            studio: said.map(|facts| self.made_by(facts, false).to_vec()),
            network: said.map(|facts| self.made_by(facts, true).to_vec()),
            original_language: said.map(|facts| {
                (facts.original_language.as_ref())
                    .map(|code| language(code).unwrap_or_else(|| code.clone()))
                    .unwrap_or_default()
            }),
            country: said.map(|facts| {
                (facts.countries.iter())
                    .map(|code| code.to_ascii_uppercase())
                    .collect()
            }),
            show_type: word(
                said.and_then(|facts| facts.show_type)
                    .map(|word| word.as_str()),
            ),
            status: word(self.status.map(|word| word.as_str())),
            rating: said.map_or(serde_json::Value::Null, |facts| {
                facts
                    .rating
                    .map_or_else(unknown, |rating| (f64::from(rating.tenths()) / 10.0).into())
            }),
            votes: said.map_or(serde_json::Value::Null, |facts| {
                facts.votes.map_or_else(unknown, Into::into)
            }),
            list: (self.lists.into_iter().flatten())
                .map(|list| list.as_str().to_owned())
                .collect(),
            tags,
            seasons: self.seasons.to_vec(),
            files: Vec::new(),
            new_episodes: None,
            held: HeldValues::default(),
        }
    }

    /// The source's one list: a show's networks, a film's studios.
    fn made_by<'f>(&self, facts: &'f TitleFacts, networks: bool) -> &'f [String] {
        if self.kind.is_show() == networks {
            &facts.studios
        } else {
            &[]
        }
    }
}

impl Condition {
    fn holds_by_tags(&self, tags: &[Tag]) -> bool {
        let values: Vec<Tag> = (self.values.iter())
            .filter_map(|value| Tag::new(value))
            .collect();
        match self.test {
            RuleTest::Is => values.iter().any(|value| tags.contains(value)),
            RuleTest::IsNot => !values.iter().any(|value| tags.contains(value)),
            RuleTest::Contains => {
                let keys = |of: &[Tag]| -> Vec<String> {
                    of.iter().map(|tag| tag.key().collect()).collect()
                };
                let (tags, values) = (keys(tags), keys(&values));
                (tags.iter()).any(|tag| values.iter().any(|value| tag.contains(value)))
            }
            RuleTest::From | RuleTest::To => false,
        }
    }

    /// Its values in the form [`Known::values`] gives the fact in.
    pub fn canonical(&self) -> Vec<String> {
        (self.values.iter())
            .map(|value| {
                let value = value.trim();
                match self.fact {
                    RuleFact::OriginalLanguage => {
                        language(value).unwrap_or_else(|| value.to_owned())
                    }
                    RuleFact::Country => value.to_ascii_uppercase(),
                    _ => value.to_owned(),
                }
            })
            .collect()
    }

    /// What a save refuses of it, by the field below `at`.
    pub fn validate(&self, at: &str) -> Vec<ValidationError> {
        let (fact, test) = (self.fact, self.test);
        if !fact.takes(test) {
            let takes: Vec<&str> = (RuleTest::ALL.iter())
                .filter(|test| fact.takes(**test))
                .map(|test| test.as_str())
                .collect();
            let message = format!("for {fact}, one of {}", takes.join(", "));
            return vec![ValidationError::new(format!("{at}.test"), message)];
        }
        let field = format!("{at}.values");
        let one = matches!(test, RuleTest::From | RuleTest::To);
        if one && self.values.len() != 1 {
            return vec![ValidationError::new(field, format!("one value for {test}"))];
        }
        if self.values.is_empty() {
            return vec![ValidationError::new(field, "at least one value")];
        }
        (self.values.iter().enumerate())
            .filter_map(|(i, value)| {
                let takes = fact.refuses(value)?;
                Some(ValidationError::new(format!("{field}.{i}"), takes))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conditions_on_tags_hold_by_letters_and_digits() {
        let tags = ["stand-up", "sci-fi"].map(|raw| Tag::new(raw).unwrap());
        let on = |test, values: &[&str]| Condition {
            fact: RuleFact::Tag,
            test,
            values: values.iter().map(|&value| value.to_owned()).collect(),
        };
        let yes = on(RuleTest::Is, &["kids", "Standup"]);
        let no = on(RuleTest::Is, &["kids"]);
        for (case, combine, conditions, holds) in [
            ("one value", RuleMatch::All, vec![yes.clone()], true),
            ("none", RuleMatch::All, vec![no.clone()], false),
            (
                "is not",
                RuleMatch::All,
                vec![on(RuleTest::IsNot, &["kids"])],
                true,
            ),
            (
                "is not, had",
                RuleMatch::All,
                vec![on(RuleTest::IsNot, &["standup"])],
                false,
            ),
            (
                "part",
                RuleMatch::All,
                vec![on(RuleTest::Contains, &["dup"])],
                true,
            ),
            (
                "no part",
                RuleMatch::All,
                vec![on(RuleTest::Contains, &["kid"])],
                false,
            ),
            ("all", RuleMatch::All, vec![yes.clone(), no.clone()], false),
            ("any", RuleMatch::Any, vec![yes, no], true),
            ("no condition", RuleMatch::Any, vec![], true),
        ] {
            assert_eq!(combine.holds_by_tags(&conditions, &tags), holds, "{case}");
        }
    }
}
