//! Tag rules: what gives a Title its Tags. Bowerbird's own are the built-in rule set.

use std::collections::{BTreeMap, BTreeSet};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::config::{ConfigKind, ValidationError};
use crate::id::TagRuleSetId;
use crate::language::Language;
use crate::plugin::{Rating, ShowStatus, ShowType, TitleFacts, TitleMetadata};
use crate::size::Size;
use crate::tag::Tag;
use crate::text_enum;
use crate::title::{Kind, Numbering, comparable};

/// Rules that add and remove Tags by what the metadata source says of a Title. A Tag a person
/// added or removed on a Title stays whatever a rule says.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(extend("x-order" = ["name", "enabled", "priority", "rules"]))]
pub struct TagRuleSet {
    /// What people call it.
    #[schemars(example = "My rules")]
    pub name: String,
    /// If its rules run.
    #[serde(default = "enabled")]
    pub enabled: bool,
    /// The set with the highest number has the last word.
    ///
    /// Sets run from the lowest number to the highest. Two of one number run by id. The built-in set always runs first.
    #[serde(default = "after_built_in")]
    pub priority: u32,
    /// Run top to bottom.
    #[serde(default)]
    pub rules: Vec<TagRule>,
}

/// If its conditions hold for a Title, it adds and removes Tags.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(extend("x-order" = ["name", "match", "conditions", "add", "add_facts", "remove"]))]
pub struct TagRule {
    /// Its own in the set: each Tag it gives names it.
    #[schemars(example = "Anime by genre")]
    pub name: String,
    /// If all conditions must hold, or any one.
    #[serde(rename = "match", default = "all")]
    pub combine: RuleMatch,
    /// What to test.
    ///
    /// With none, the rule holds for every Title.
    #[serde(default)]
    pub conditions: Vec<TagCondition>,
    /// Tags to add.
    ///
    /// `anime` and `daily` change how a show is searched and numbered.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[schemars(example = ["anime"])]
    pub add: Vec<Tag>,
    /// Facts to add as Tags, such as each genre.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub add_facts: Vec<TagFact>,
    /// Tags to remove that an earlier rule gave.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[schemars(example = ["animation"])]
    pub remove: Vec<Tag>,
}

/// One test of one fact. Text is compared by its letters and digits, whatever the case or
/// accents.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(extend("x-order" = ["fact", "test", "values"]))]
pub struct TagCondition {
    /// What to read of the Title.
    ///
    /// `studio` is a film's, `network` a show's. `tag` is a Tag an earlier rule gave and none
    /// took away. `arrived`, `size`, `last_watched`, `watched` and `watched_by` are read in a Tidy
    /// rule alone.
    pub fact: RuleFact,
    /// How the fact is compared with the values.
    ///
    /// `is`: a value is the fact. `is_not`: none is, also when the source does not say.
    /// `contains`: a value is part of the fact, for text such as a genre or a studio. `from`
    /// and `to`: at least and at most the one value, for year, rating, votes and size. `over`: longer
    /// ago than the one value, for arrived and last_watched.
    pub test: RuleTest,
    /// What to compare it with: any one is enough.
    ///
    /// A kind, show_type or status takes its word, a country its two-letter code, a language its
    /// code or English name, a size its GB, a time its number and unit, as `6 months`.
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
        Tag = "tag",
        /// When its newest file came into the Library.
        Arrived = "arrived",
        /// Its files, in GB.
        Size = "size",
        /// The latest play by anyone.
        LastWatched = "last_watched",
        /// `never`, `part` or `all`.
        Watched = "watched",
        /// A user of a Jellyfin, by name.
        WatchedBy = "watched_by",
    }
}

text_enum! {
    /// How much of a Title was watched.
    pub enum Watched ("watched") {
        Never = "never",
        Part = "part",
        All = "all",
    }
}

text_enum! {
    /// A fact a rule can add as a Tag.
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
        Over = "over",
    }
}

impl RuleMatch {
    fn holds(self, conditions: &[TagCondition], title: &Known<'_>, tags: &Given) -> bool {
        let mut each = conditions.iter();
        match self {
            Self::All => each.all(|condition| condition.holds(title, tags)),
            Self::Any => {
                conditions.is_empty() || each.any(|condition| condition.holds(title, tags))
            }
        }
    }

    /// Whether `conditions` hold for a Title of `kind` by the Tags it has.
    pub fn holds_by_tags(self, conditions: &[TagCondition], kind: Kind, tags: &[Tag]) -> bool {
        let title = Known {
            kind,
            year: None,
            status: None,
            facts: None,
        };
        let tags = (tags.iter())
            .map(|tag| (tag.clone(), Ruled::default()))
            .collect();
        self.holds(conditions, &title, &tags)
    }
}

fn enabled() -> bool {
    true
}

fn after_built_in() -> u32 {
    1
}

fn all() -> RuleMatch {
    RuleMatch::All
}

impl RuleFact {
    /// Read from the Library and its players, not the metadata source: only a Tidy rule's.
    pub fn is_tidy(self) -> bool {
        matches!(
            self,
            Self::Arrived | Self::Size | Self::LastWatched | Self::Watched | Self::WatchedBy
        )
    }

    /// Read from a player's plays.
    pub fn is_play(self) -> bool {
        matches!(self, Self::LastWatched | Self::Watched | Self::WatchedBy)
    }

    fn takes(self, test: RuleTest) -> bool {
        match self {
            Self::Arrived | Self::LastWatched => return test == RuleTest::Over,
            Self::Size => return matches!(test, RuleTest::From | RuleTest::To),
            // Neither is known of every Title, and `is_not` would hold for one not known.
            Self::Watched | Self::WatchedBy => return test == RuleTest::Is,
            _ => {}
        }
        match test {
            RuleTest::Over => false,
            RuleTest::Is | RuleTest::IsNot => true,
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
                matches!(self, Self::Year | Self::Rating | Self::Votes)
            }
        }
    }

    /// `raw` as this fact's values are compared; the error is what it takes.
    fn read(self, raw: &str) -> Result<Said, String> {
        let raw = raw.trim();
        match self {
            Self::Kind => word(raw, Kind::ALL.iter().map(|kind| kind.as_str())),
            Self::Watched => word(raw, Watched::ALL.iter().map(|word| word.as_str())),
            Self::WatchedBy => (!raw.is_empty())
                .then(|| Said::Text(raw.to_lowercase()))
                .ok_or_else(|| "a user's name".to_owned()),
            Self::Arrived | Self::LastWatched => age_seconds(raw)
                .map(Said::Number)
                .ok_or_else(|| "a number and days, weeks, months or years".to_owned()),
            Self::Size => (raw.parse::<Size>().ok())
                .filter(|size| size.bytes() > 0)
                .map(|size| Said::Number(size.bytes()))
                .ok_or_else(|| Size::EXPECTS.to_owned()),
            Self::ShowType => word(raw, ShowType::ALL.iter().map(|word| word.as_str())),
            Self::Status => word(raw, ShowStatus::ALL.iter().map(|word| word.as_str())),
            Self::Tag => (Tag::new(raw).map(|tag| Said::Text(tag.key().collect())))
                .ok_or_else(|| "a Tag".to_owned()),
            Self::Genre | Self::Keyword | Self::GenreOrKeyword | Self::Studio | Self::Network => {
                Some(comparable(raw))
                    .filter(|text| !text.is_empty())
                    .map_or_else(
                        || Err("text with a letter or digit".to_owned()),
                        |text| Ok(Said::Text(text)),
                    )
            }
            Self::OriginalLanguage => language(raw)
                .map(Said::Text)
                .ok_or_else(|| "a language's code or English name, like ja or japanese".to_owned()),
            Self::Country => (raw.len() == 2 && raw.bytes().all(|b| b.is_ascii_alphabetic()))
                .then(|| Said::Text(raw.to_ascii_uppercase()))
                .ok_or_else(|| "a two-letter country code, like JP".to_owned()),
            Self::Year | Self::Votes => (raw.parse::<u32>())
                .map(|number| Said::Number(u64::from(number) * TENTHS))
                .map_err(|_| "a whole number".to_owned()),
            Self::Rating => (raw.parse::<f64>().ok())
                .and_then(|score| Rating::out_of_ten(score, 1))
                .map(|rating| Said::Number(u64::from(rating.tenths())))
                .ok_or_else(|| "a number from 0 to 10".to_owned()),
        }
    }
}

/// `6 months` in seconds: a month is 30 days and a year 365.
fn age_seconds(raw: &str) -> Option<u64> {
    let (count, unit) = raw.split_once(' ')?;
    let days = match unit.strip_suffix('s').unwrap_or(unit) {
        "day" => 1,
        "week" => 7,
        "month" => 30,
        "year" => 365,
        _ => return None,
    };
    let count = count.parse::<u32>().ok().filter(|count| *count > 0)?;
    Some(u64::from(count) * days * 86_400)
}

/// `raw` when it is one of `words`; the error names them, never what was typed.
fn word(raw: &str, words: impl Iterator<Item = &'static str> + Clone) -> Result<Said, String> {
    match words.clone().find(|word| *word == raw) {
        Some(word) => Ok(Said::Text(word.to_owned())),
        None => Err(format!("one of {}", words.collect::<Vec<_>>().join(", "))),
    }
}

/// A Language's English name, or a code Bowerbird has no name for.
fn language(raw: &str) -> Option<String> {
    let raw = raw.to_lowercase();
    let known = Language::from_code(&raw).or_else(|| raw.parse().ok());
    match known {
        Some(language) => Some(language.as_str().to_owned()),
        None => (matches!(raw.len(), 2 | 3) && raw.bytes().all(|b| b.is_ascii_lowercase()))
            .then_some(raw),
    }
}

/// A Rating holds one decimal, so every number is counted in tenths.
const TENTHS: u64 = 10;

/// A fact or a value to test it with, in the one form the two are compared in.
#[derive(Debug, PartialEq, Eq)]
enum Said {
    Text(String),
    Number(u64),
}

impl Said {
    fn number(&self) -> Option<u64> {
        match self {
            Self::Number(number) => Some(*number),
            Self::Text(_) => None,
        }
    }
}

/// What the rules read of a Title.
#[derive(Debug, Clone, Copy)]
pub struct Known<'a> {
    pub kind: Kind,
    pub year: Option<u16>,
    pub status: Option<ShowStatus>,
    /// `None` before a source was asked: then only a condition on kind, year or Tag can hold.
    pub facts: Option<&'a TitleFacts>,
}

impl<'a> From<&'a TitleMetadata> for Known<'a> {
    fn from(metadata: &'a TitleMetadata) -> Self {
        Self {
            kind: metadata.kind,
            year: metadata.year,
            status: metadata.status,
            facts: Some(&metadata.facts),
        }
    }
}

/// What a Tidy rule reads of a Title beside [`Known`]. A fact not known meets no test.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InLibrary {
    pub bytes: u64,
    /// Seconds since its newest file came.
    pub arrived_ago: Option<u64>,
    /// Seconds since the latest play.
    pub watched_ago: Option<u64>,
    /// `None` while no player holds it.
    pub watched: Option<Watched>,
    pub watched_by: BTreeSet<String>,
}

impl InLibrary {
    #[allow(
        clippy::cast_precision_loss,
        reason = "a size, rounded to tenths of a GB"
    )]
    fn all(&self, fact: RuleFact) -> Vec<Said> {
        let number = |number: Option<u64>| number.map(Said::Number).into_iter().collect();
        match fact {
            RuleFact::Arrived => number(self.arrived_ago),
            RuleFact::LastWatched => number(self.watched_ago),
            // As pages show it: a file shown as 60 GB is at least 60 GB.
            RuleFact::Size => number(Some(Size::measured(self.bytes).bytes())),
            RuleFact::Watched => (self.watched.iter())
                .map(|watched| Said::Text(watched.as_str().to_owned()))
                .collect(),
            RuleFact::WatchedBy => (self.watched_by.iter())
                .map(|name| Said::Text(name.to_lowercase()))
                .collect(),
            _ => Vec::new(),
        }
    }
}

/// Whether a Tidy rule's `conditions` hold for a Title with these Tags, whoever gave them.
pub(crate) fn holds_in_library(
    combine: RuleMatch,
    conditions: &[TagCondition],
    title: &Known<'_>,
    tags: &[Tag],
    in_library: &InLibrary,
) -> bool {
    let tags: Given = (tags.iter())
        .map(|tag| (tag.clone(), Ruled::default()))
        .collect();
    let holds = |condition: &TagCondition| {
        if condition.fact.is_tidy() {
            condition.tests(&in_library.all(condition.fact))
        } else {
            condition.holds(title, &tags)
        }
    };
    match combine {
        RuleMatch::All => conditions.iter().all(holds),
        RuleMatch::Any => conditions.iter().any(holds),
    }
}

impl Known<'_> {
    /// Every value of `fact`, none when the source does not say; `None` when no source was asked.
    fn all(&self, fact: RuleFact, tags: &Given) -> Option<Vec<Said>> {
        let word = |word: &str| Said::Text(word.to_owned());
        match fact {
            RuleFact::Kind => return Some(vec![word(self.kind.as_str())]),
            RuleFact::Year => {
                let year = self.year.map(|year| Said::Number(u64::from(year) * TENTHS));
                return Some(year.into_iter().collect());
            }
            RuleFact::Tag => {
                let tags = shown(tags).map(|tag| Said::Text(tag.key().collect()));
                return Some(tags.collect());
            }
            _ => {}
        }
        let facts = self.facts?;
        let texts = |texts: &[String]| -> Vec<Said> {
            (texts.iter())
                .map(|text| Said::Text(comparable(text)))
                .collect()
        };
        Some(match fact {
            RuleFact::Kind | RuleFact::Year | RuleFact::Tag => Vec::new(),
            // [`InLibrary::all`] has them.
            RuleFact::Arrived
            | RuleFact::Size
            | RuleFact::LastWatched
            | RuleFact::Watched
            | RuleFact::WatchedBy => return None,
            RuleFact::Genre => texts(&facts.genres),
            RuleFact::Keyword => texts(&facts.keywords),
            RuleFact::GenreOrKeyword => {
                let mut said = texts(&facts.genres);
                said.extend(texts(&facts.keywords));
                said
            }
            RuleFact::Studio => texts(self.made_by(facts, false)),
            RuleFact::Network => texts(self.made_by(facts, true)),
            RuleFact::OriginalLanguage => (facts.original_language.iter())
                .map(|code| Said::Text(language(code).unwrap_or_else(|| code.clone())))
                .collect(),
            RuleFact::Country => (facts.countries.iter())
                .map(|code| Said::Text(code.to_ascii_uppercase()))
                .collect(),
            RuleFact::ShowType => (facts.show_type.iter()).map(|t| word(t.as_str())).collect(),
            RuleFact::Status => self.status.iter().map(|s| word(s.as_str())).collect(),
            RuleFact::Votes => (facts.votes.into_iter())
                .map(|votes| Said::Number(votes.saturating_mul(TENTHS)))
                .collect(),
            RuleFact::Rating => (facts.rating.into_iter())
                .map(|rating| Said::Number(u64::from(rating.tenths())))
                .collect(),
        })
    }

    /// The source's one list: a show's networks, a film's studios.
    fn made_by<'f>(&self, facts: &'f TitleFacts, networks: bool) -> &'f [String] {
        if self.kind.is_show() == networks {
            &facts.studios
        } else {
            &[]
        }
    }

    /// `fact` as Tags.
    fn as_tags(&self, fact: TagFact) -> Vec<Tag> {
        let one = |raw: &str| Tag::new(raw).into_iter().collect();
        match fact {
            TagFact::Kind => return one(self.kind.as_str()),
            TagFact::Decade => {
                return (self.year.iter())
                    .filter_map(|year| Tag::new(&format!("{}s", year / 10 * 10)))
                    .collect();
            }
            _ => {}
        }
        let Some(facts) = self.facts else {
            return Vec::new();
        };
        let each = |texts: &[String]| texts.iter().filter_map(|text| Tag::new(text)).collect();
        match fact {
            TagFact::Kind | TagFact::Decade => Vec::new(),
            TagFact::Genre => each(&facts.genres),
            TagFact::Keyword => each(&facts.keywords),
            TagFact::Studio => each(self.made_by(facts, false)),
            TagFact::Network => each(self.made_by(facts, true)),
            TagFact::Country => each(&facts.countries),
            TagFact::OriginalLanguage => (facts.original_language.iter())
                .filter_map(|code| Tag::new(&language(code).unwrap_or_else(|| code.clone())))
                .collect(),
            TagFact::ShowType => (facts.show_type.iter())
                .filter_map(|show_type| Tag::new(show_type.as_str()))
                .collect(),
        }
    }
}

impl TagCondition {
    fn holds(&self, title: &Known<'_>, tags: &Given) -> bool {
        (title.all(self.fact, tags)).is_some_and(|facts| self.tests(&facts))
    }

    /// Whether the condition holds of one of `facts`.
    fn tests(&self, facts: &[Said]) -> bool {
        let values: Vec<Said> = (self.values.iter())
            .filter_map(|value| self.fact.read(value).ok())
            .collect();
        let any = |test: fn(&Said, &Said) -> bool| {
            (facts.iter()).any(|fact| values.iter().any(|value| test(fact, value)))
        };
        match self.test {
            RuleTest::Is => any(|fact, value| fact == value),
            RuleTest::IsNot => !any(|fact, value| fact == value),
            RuleTest::Contains => any(|fact, value| match (fact, value) {
                (Said::Text(fact), Said::Text(value)) => fact.contains(value.as_str()),
                _ => false,
            }),
            RuleTest::From => any(|fact, value| fact.number() >= value.number()),
            RuleTest::To => any(|fact, value| fact.number() <= value.number()),
            RuleTest::Over => any(|fact, value| fact.number() > value.number()),
        }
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
        let one = matches!(test, RuleTest::From | RuleTest::To | RuleTest::Over);
        if one && self.values.len() != 1 {
            return vec![ValidationError::new(field, format!("one value for {test}"))];
        }
        if self.values.is_empty() {
            return vec![ValidationError::new(field, "at least one value")];
        }
        (self.values.iter().enumerate())
            .filter_map(|(i, value)| {
                let takes = fact.read(value).err()?;
                Some(ValidationError::new(format!("{field}.{i}"), takes))
            })
            .collect()
    }
}

impl TagRule {
    fn holds(&self, title: &Known<'_>, tags: &Given) -> bool {
        self.combine.holds(&self.conditions, title, tags)
    }

    fn validate(&self, at: &str) -> Vec<ValidationError> {
        let mut errors = Vec::new();
        let mut refuse = |field: &str, message: &str| {
            errors.push(ValidationError::new(format!("{at}.{field}"), message));
        };
        if self.name.trim().is_empty() {
            refuse("name", "a name");
        }
        if self.add.is_empty() && self.add_facts.is_empty() && self.remove.is_empty() {
            refuse("add", "at least one Tag to add or remove");
        }
        if self.add.iter().any(|tag| self.remove.contains(tag)) {
            refuse("remove", "a Tag the rule does not add");
        }
        for (field, tags) in [("add", &self.add), ("remove", &self.remove)] {
            if let Err(error) = Tag::check_added(tags) {
                refuse(field, &error.message);
            }
        }
        for (i, condition) in self.conditions.iter().enumerate() {
            let at = format!("{at}.conditions.{i}");
            if condition.fact.is_tidy() {
                let message = format!("{} is read in a Tidy rule alone", condition.fact);
                errors.push(ValidationError::new(format!("{at}.fact"), message));
            }
            errors.extend(condition.validate(&at));
        }
        errors
    }
}

impl TagRuleSet {
    /// The id of [`TagRuleSet::built_in`].
    pub const BUILT_IN: &'static str = "built-in";

    /// The set this build ships. A person turns it off, and changes nothing else.
    pub fn built_in() -> Self {
        let rule = |name: &str, conditions: Vec<TagCondition>, add: &[&str]| TagRule {
            name: name.into(),
            combine: RuleMatch::All,
            conditions,
            add: add.iter().filter_map(|tag| Tag::new(tag)).collect(),
            add_facts: Vec::new(),
            remove: Vec::new(),
        };
        let own = |name: &str, conditions: Vec<TagCondition>, fact| TagRule {
            add_facts: vec![fact],
            ..rule(name, conditions, &[])
        };
        let when = |fact, test, values: &[&str]| TagCondition {
            fact,
            test,
            values: values.iter().map(|&value| value.into()).collect(),
        };
        let named = |words: &[&str]| when(RuleFact::GenreOrKeyword, RuleTest::Is, words);
        let numbered = |name, conditions, numbering: Numbering| TagRule {
            add: numbering.tag().into_iter().collect(),
            ..rule(name, conditions, &[])
        };
        let scripted = [ShowType::Scripted.as_str()];
        let dated = [ShowType::TalkShow.as_str(), ShowType::News.as_str()];
        Self {
            name: "Built-in rules".into(),
            enabled: true,
            priority: 0,
            rules: vec![
                own("Genres", vec![], TagFact::Genre),
                own("Language", vec![], TagFact::OriginalLanguage),
                own("Decade", vec![], TagFact::Decade),
                own(
                    "Show type",
                    vec![when(RuleFact::ShowType, RuleTest::IsNot, &scripted)],
                    TagFact::ShowType,
                ),
                rule(
                    "Stand-up",
                    vec![named(&["stand-up", "stand-up comedy", "stand-up special"])],
                    &["standup"],
                ),
                rule(
                    "Documentary",
                    vec![named(&["documentary", "docuseries"])],
                    &["documentary"],
                ),
                rule(
                    "Animation",
                    vec![named(&["animation", "animated", "anime"])],
                    &["animation"],
                ),
                rule(
                    "Kids",
                    vec![named(&["kids", "family", "children", "children's"])],
                    &["kids"],
                ),
                numbered(
                    "Daily",
                    vec![when(RuleFact::ShowType, RuleTest::Is, &dated)],
                    Numbering::AirDate,
                ),
                numbered(
                    "Anime",
                    vec![
                        when(RuleFact::Kind, RuleTest::Is, &[Kind::Show.as_str()]),
                        named(&["anime"]),
                    ],
                    Numbering::Absolute,
                ),
            ],
        }
    }

    /// Only the built-in set, as a new install has.
    pub fn built_in_alone() -> BTreeMap<TagRuleSetId, Self> {
        BTreeMap::from([(TagRuleSetId::new(Self::BUILT_IN), Self::built_in())])
    }
}

impl ConfigKind for TagRuleSet {
    const KEY: &'static str = "tag_rule_set";
    const FOLDER: &'static str = "tag_rule_sets";
    type Id = TagRuleSetId;

    fn validate(&self) -> Vec<ValidationError> {
        let mut names = BTreeSet::new();
        let mut errors = Vec::new();
        if self.name.trim().is_empty() {
            errors.push(ValidationError::new("name", "a name"));
        }
        for (i, rule) in self.rules.iter().enumerate() {
            let at = format!("rules.{i}");
            if !names.insert(rule.name.trim()) {
                let message = "a name no other rule of the set has";
                errors.push(ValidationError::new(format!("{at}.name"), message));
            }
            errors.extend(rule.validate(&at));
        }
        errors
    }
}

/// A rule, by its set and name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TagRuleRef {
    pub rule_set: TagRuleSetId,
    pub rule: String,
}

/// What the rules made of one Tag.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Ruled {
    /// The rules that gave it, in the order they ran.
    pub given_by: Vec<TagRuleRef>,
    /// The rule that then took it away.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub taken_by: Option<TagRuleRef>,
}

/// Each Tag a rule gave a Title, those another took away too.
pub type Given = BTreeMap<Tag, Ruled>;

/// Those no rule took away.
pub fn shown(tags: &Given) -> impl Iterator<Item = &Tag> {
    (tags.iter())
        .filter(|(_, ruled)| ruled.taken_by.is_none())
        .map(|(tag, _)| tag)
}

/// The enabled `sets` in the order they run: the built-in one, then by priority and id.
pub fn in_order(sets: &BTreeMap<TagRuleSetId, TagRuleSet>) -> Vec<(&TagRuleSetId, &TagRuleSet)> {
    let mut ordered: Vec<_> = sets.iter().filter(|(_, set)| set.enabled).collect();
    // Stable, so sets of one priority stay by id.
    ordered.sort_by_key(|(id, set)| (id.as_str() != TagRuleSet::BUILT_IN, set.priority));
    ordered
}

/// Runs each enabled set over a Title, so the last has the last word.
pub fn evaluate(title: &Known<'_>, sets: &BTreeMap<TagRuleSetId, TagRuleSet>) -> Given {
    let mut tags = Given::new();
    for (id, set) in in_order(sets) {
        for rule in &set.rules {
            if !rule.holds(title, &tags) {
                continue;
            }
            let by = TagRuleRef {
                rule_set: id.clone(),
                rule: rule.name.clone(),
            };
            for tag in &rule.remove {
                if let Some(ruled) = tags.get_mut(tag) {
                    ruled.taken_by.get_or_insert_with(|| by.clone());
                }
            }
            let own = rule.add_facts.iter().flat_map(|fact| title.as_tags(*fact));
            let given: BTreeSet<Tag> = rule.add.iter().cloned().chain(own).collect();
            for tag in given {
                let ruled = tags.entry(tag).or_default();
                if ruled.taken_by.is_some() {
                    *ruled = Ruled::default();
                }
                ruled.given_by.push(by.clone());
            }
        }
    }
    tags
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    fn facts() -> TitleFacts {
        TitleFacts {
            genres: vec!["Animation".into(), "Sci-Fi & Fantasy".into()],
            keywords: vec!["based on manga".into()],
            studios: vec!["Télé Nord".into()],
            original_language: Some("ja".into()),
            countries: vec!["JP".into(), "US".into()],
            show_type: Some(ShowType::Scripted),
            rating: Rating::out_of_ten(7.8, 120),
            votes: Some(120),
            name_languages: None,
        }
    }

    fn condition(fact: &str, test: &str, values: &[&str]) -> TagCondition {
        serde_json::from_value(json!({"fact": fact, "test": test, "values": values})).unwrap()
    }

    fn set(item: Value) -> TagRuleSet {
        serde_json::from_value(item).unwrap()
    }

    #[test]
    fn a_condition_reads_each_fact() {
        let said = facts();
        let show = Known {
            kind: Kind::Show,
            year: Some(2013),
            status: Some(ShowStatus::Ended),
            facts: Some(&said),
        };
        let film = Known {
            kind: Kind::Film,
            status: None,
            ..show
        };
        let nothing = TitleFacts::default();
        let unknown = Known {
            year: None,
            facts: Some(&nothing),
            ..film
        };
        let unasked = Known {
            facts: None,
            ..film
        };
        let by = TagRuleRef {
            rule_set: TagRuleSetId::new("s"),
            rule: "r".into(),
        };
        let given = Given::from([
            (Tag::new("stand-up").unwrap(), Ruled::default()),
            (
                Tag::new("kids").unwrap(),
                Ruled {
                    taken_by: Some(by),
                    ..Ruled::default()
                },
            ),
        ]);
        for (name, title, (fact, test, values), holds) in [
            ("kind", show, ("kind", "is", &["show"][..]), true),
            ("another kind", film, ("kind", "is", &["show"]), false),
            (
                "any value",
                show,
                ("genre", "is", &["Drama", "animation"]),
                true,
            ),
            ("not part of it", show, ("genre", "is", &["fantasy"]), false),
            (
                "part of it",
                show,
                ("genre", "contains", &["fantasy"]),
                true,
            ),
            (
                "marks",
                show,
                ("genre", "is", &["sci fi and fantasy"]),
                true,
            ),
            ("none of them", show, ("genre", "is_not", &["Drama"]), true),
            (
                "one of them",
                show,
                ("genre", "is_not", &["Drama", "Animation"]),
                false,
            ),
            ("keyword", show, ("keyword", "contains", &["Manga"]), true),
            (
                "a show's network",
                show,
                ("network", "is", &["tele nord"]),
                true,
            ),
            (
                "a show has no studio",
                show,
                ("studio", "is", &["tele nord"]),
                false,
            ),
            (
                "a film's studio",
                film,
                ("studio", "is", &["tele nord"]),
                true,
            ),
            (
                "a film has no network",
                film,
                ("network", "is", &["tele nord"]),
                false,
            ),
            (
                "language by code",
                show,
                ("original_language", "is", &["ja"]),
                true,
            ),
            (
                "by its long code",
                show,
                ("original_language", "is", &["jpn"]),
                true,
            ),
            (
                "by name",
                show,
                ("original_language", "is", &["Japanese"]),
                true,
            ),
            ("second country", show, ("country", "is", &["us"]), true),
            (
                "show type",
                show,
                ("show_type", "is", &["news", "scripted"]),
                true,
            ),
            ("status", show, ("status", "is", &["ended"]), true),
            (
                "a genre in either",
                show,
                ("genre_or_keyword", "is", &["animation"]),
                true,
            ),
            (
                "a keyword in either",
                show,
                ("genre_or_keyword", "is", &["based on manga"]),
                true,
            ),
            ("a Tag given", show, ("tag", "is", &["standup"]), true),
            ("a Tag taken away", show, ("tag", "is", &["kids"]), false),
            ("not asked: kind", unasked, ("kind", "is", &["film"]), true),
            (
                "not asked: is not",
                unasked,
                ("genre", "is_not", &["Drama"]),
                false,
            ),
            ("year from", show, ("year", "from", &["2013"]), true),
            ("year from later", show, ("year", "from", &["2014"]), false),
            ("year to", show, ("year", "to", &["2013"]), true),
            ("year to earlier", show, ("year", "to", &["2012"]), false),
            ("rating from", show, ("rating", "from", &["7.8"]), true),
            ("rating under", show, ("rating", "from", &["7.9"]), false),
            ("votes to", show, ("votes", "to", &["120"]), true),
            (
                "unknown is not",
                unknown,
                ("original_language", "is_not", &["en"]),
                true,
            ),
            ("unknown year to", unknown, ("year", "to", &["2050"]), false),
            (
                "unknown year from",
                unknown,
                ("year", "from", &["1900"]),
                false,
            ),
        ] {
            let condition = condition(fact, test, values);
            assert_eq!(condition.validate("c"), [], "{name}");
            assert_eq!(condition.holds(&title, &given), holds, "{name}");
        }
    }

    #[test]
    fn all_or_any_of_a_rules_conditions() {
        let said = facts();
        let title = Known {
            kind: Kind::Show,
            year: None,
            status: None,
            facts: Some(&said),
        };
        let (yes, no) = (
            json!({"fact": "country", "test": "is", "values": ["JP"]}),
            json!({"fact": "country", "test": "is", "values": ["FR"]}),
        );
        for (combine, conditions, holds) in [
            (json!("all"), json!([yes, yes]), true),
            (json!("all"), json!([yes, no]), false),
            (json!("any"), json!([no, yes]), true),
            (json!("any"), json!([no, no]), false),
            (json!("all"), json!([]), true),
            (json!("any"), json!([]), true),
        ] {
            let rule: TagRule = serde_json::from_value(
                json!({"name": "r", "match": combine, "conditions": conditions, "add": ["x"]}),
            )
            .unwrap();
            assert_eq!(
                rule.holds(&title, &Given::new()),
                holds,
                "{combine} {conditions}"
            );
        }
    }

    /// Every case runs over a Japanese show the built-in set tags `animation`.
    #[test]
    fn the_last_set_has_the_last_word() {
        let said = facts();
        let title = Known {
            kind: Kind::Show,
            year: Some(2013),
            status: None,
            facts: Some(&said),
        };
        let rule = |name: &str, add: &[&str], remove: &[&str]| json!({"name": name, "add": add, "remove": remove});
        let gives = json!({"name": "Mine", "priority": 1, "rules": [rule("gives", &["anime"], &["animation"])]});
        let takes = |priority: u32| json!({"name": "Other", "priority": priority, "rules": [rule("takes", &["animation"], &["anime"])]});
        let off = json!({"name": "Off", "enabled": false, "priority": 9, "rules": [rule("off", &["x"], &["animation"])]});
        let again =
            json!({"name": "Again", "priority": 2, "rules": [rule("again", &["anime"], &[])]});
        let own = ["built-in/Genres", "built-in/Animation"];
        type Said<'a> = (&'a [&'a str], Option<&'a str>);
        let nothing: Said<'_> = (&[], None);
        type Case<'a> = (&'a str, Vec<(&'a str, Value)>, Said<'a>, Said<'a>);
        let cases: Vec<Case<'_>> = vec![
            ("the built-in set alone", vec![], nothing, (&own, None)),
            (
                "a later set",
                vec![("b", gives.clone())],
                (&["b/gives"], None),
                (&own, Some("b/gives")),
            ),
            (
                "the one after it takes it back",
                vec![("b", gives.clone()), ("a", takes(2))],
                (&["b/gives"], Some("a/takes")),
                (&["a/takes"], None),
            ),
            (
                "one before it does not",
                vec![("b", gives.clone()), ("a", takes(0))],
                (&["b/gives"], None),
                (
                    &["built-in/Genres", "built-in/Animation", "a/takes"],
                    Some("b/gives"),
                ),
            ),
            (
                "one priority runs by id",
                vec![("b", gives.clone()), ("a", takes(1))],
                (&["b/gives"], None),
                (
                    &["built-in/Genres", "built-in/Animation", "a/takes"],
                    Some("b/gives"),
                ),
            ),
            (
                "a Tag given twice names both",
                vec![("b", gives.clone()), ("a", again)],
                (&["b/gives", "a/again"], None),
                (&own, Some("b/gives")),
            ),
            ("a disabled set", vec![("a", off)], nothing, (&own, None)),
        ];
        for (case, more, anime, animation) in cases {
            let mut sets = TagRuleSet::built_in_alone();
            sets.extend((more.into_iter()).map(|(id, item)| (TagRuleSetId::new(id), set(item))));
            let tags = evaluate(&title, &sets);
            for (tag, (given_by, taken_by)) in [("anime", anime), ("animation", animation)] {
                let ruled = tags
                    .get(&Tag::new(tag).unwrap())
                    .cloned()
                    .unwrap_or_default();
                let named = |by: &TagRuleRef| format!("{}/{}", by.rule_set, by.rule);
                let givers: Vec<String> = ruled.given_by.iter().map(named).collect();
                assert_eq!(givers, given_by, "{case}: {tag}");
                assert_eq!(
                    ruled.taken_by.as_ref().map(named).as_deref(),
                    taken_by,
                    "{case}: {tag}"
                );
            }
        }
    }

    #[test]
    fn a_fact_is_added_as_a_tag() {
        let said = facts();
        let show = Known {
            kind: Kind::Show,
            year: Some(2013),
            status: None,
            facts: Some(&said),
        };
        let film = Known {
            kind: Kind::Film,
            ..show
        };
        for (title, fact, tags) in [
            (show, TagFact::Kind, &["show"][..]),
            (show, TagFact::Genre, &["animation", "sci-fi-fantasy"]),
            (show, TagFact::Keyword, &["based-on-manga"]),
            (show, TagFact::Network, &["télé-nord"]),
            (show, TagFact::Studio, &[]),
            (film, TagFact::Studio, &["télé-nord"]),
            (show, TagFact::OriginalLanguage, &["japanese"]),
            (show, TagFact::Country, &["jp", "us"]),
            (show, TagFact::ShowType, &["scripted"]),
            (show, TagFact::Decade, &["2010s"]),
        ] {
            let given = title.as_tags(fact);
            let given: Vec<&str> = given.iter().map(Tag::as_str).collect();
            assert_eq!(given, tags, "{fact}");
        }
    }

    /// Made-up answers.
    #[test]
    fn the_built_in_set_tags_what_a_title_is() {
        let of = |genres: &[&str], keywords: &[&str]| TitleFacts {
            genres: genres.iter().map(|&g| g.into()).collect(),
            keywords: keywords.iter().map(|&k| k.into()).collect(),
            ..TitleFacts::default()
        };
        let typed = |show_type| TitleFacts {
            show_type: Some(show_type),
            ..TitleFacts::default()
        };
        let (film, show) = (Kind::Film, Kind::Show);
        type Case<'a> = (Kind, Option<u16>, Option<TitleFacts>, &'a [&'a str]);
        let cases: Vec<Case<'_>> = vec![
            (film, Some(1972), None, &["1970s"]),
            (film, None, Some(TitleFacts::default()), &[]),
            // No country and no studio is a Tag.
            (
                film,
                Some(2004),
                Some(TitleFacts {
                    studios: vec!["Copper Gate".into()],
                    countries: vec!["US".into()],
                    original_language: Some("en".into()),
                    ..of(&["Drama", "Music"], &["copper gate"])
                }),
                &["2000s", "drama", "english", "music"],
            ),
            (
                show,
                None,
                Some(TitleFacts {
                    original_language: Some("xx".into()),
                    ..TitleFacts::default()
                }),
                &["xx"],
            ),
            (
                film,
                None,
                Some(of(&[], &["stand-up comedy"])),
                &["standup"],
            ),
            (film, None, Some(of(&["Family"], &[])), &["family", "kids"]),
            (show, None, Some(of(&[], &["children's"])), &["kids"]),
            (show, None, Some(of(&[], &["docuseries"])), &["documentary"]),
            (
                show,
                None,
                Some(of(&[], &["anime"])),
                &["animation", "anime"],
            ),
            (film, None, Some(of(&[], &["anime"])), &["animation"]),
            (show, None, Some(typed(ShowType::Scripted)), &[]),
            (
                show,
                None,
                Some(typed(ShowType::Miniseries)),
                &["miniseries"],
            ),
            (
                show,
                None,
                Some(typed(ShowType::TalkShow)),
                &["daily", "talk-show"],
            ),
            (show, None, Some(typed(ShowType::News)), &["daily", "news"]),
        ];
        let sets = TagRuleSet::built_in_alone();
        assert_eq!(TagRuleSet::built_in().validate(), []);
        for (kind, year, facts, expected) in cases {
            let known = Known {
                kind,
                year,
                status: None,
                facts: facts.as_ref(),
            };
            let given = evaluate(&known, &sets);
            let tags: Vec<&str> = shown(&given).map(Tag::as_str).collect();
            assert_eq!(tags, expected, "{kind} {year:?} {facts:?}");
        }
    }

    #[test]
    fn a_set_is_refused_by_field() {
        let good = json!({"fact": "genre", "test": "is", "values": ["Drama"]});
        let bad = |fact: &str, test: &str, values: &[&str]| {
            let condition = json!({"fact": fact, "test": test, "values": values});
            json!([{"name": "r", "conditions": [condition], "add": ["x"]}])
        };
        for (rules, fields) in [
            (json!([]), &[][..]),
            (
                json!([{"name": "r", "conditions": [good], "remove": ["x"]}]),
                &[],
            ),
            (
                json!([{"name": " ", "conditions": [good], "add": ["x"]}]),
                &["rules.0.name"],
            ),
            (
                json!([
                    {"name": "r", "conditions": [good], "add": ["x"]},
                    {"name": "r", "conditions": [good], "add": ["y"]},
                ]),
                &["rules.1.name"],
            ),
            (json!([{"name": "r", "add": ["x"]}]), &[]),
            (json!([{"name": "r", "add_facts": ["genre"]}]), &[]),
            (bad("tag", "is", &["-"]), &["rules.0.conditions.0.values.0"]),
            (
                json!([{"name": "r", "conditions": [good]}]),
                &["rules.0.add"],
            ),
            (
                json!([{"name": "r", "conditions": [good], "add": ["stand-up"], "remove": ["standup"]}]),
                &["rules.0.remove"],
            ),
            (
                json!([{"name": "r", "conditions": [good], "add": ["a".repeat(41)]}]),
                &["rules.0.add"],
            ),
            (bad("genre", "from", &["a"]), &["rules.0.conditions.0.test"]),
            (
                bad("year", "contains", &["19"]),
                &["rules.0.conditions.0.test"],
            ),
            (
                bad("year", "from", &["1990", "2000"]),
                &["rules.0.conditions.0.values"],
            ),
            (bad("genre", "is", &[]), &["rules.0.conditions.0.values"]),
            (
                bad("genre", "is", &["Drama", "?"]),
                &["rules.0.conditions.0.values.1"],
            ),
            (
                bad("kind", "is", &["movie"]),
                &["rules.0.conditions.0.values.0"],
            ),
            (
                bad("country", "is", &["Japan"]),
                &["rules.0.conditions.0.values.0"],
            ),
            (
                bad("original_language", "is", &["klingon"]),
                &["rules.0.conditions.0.values.0"],
            ),
            (
                bad("year", "is", &["90s"]),
                &["rules.0.conditions.0.values.0"],
            ),
            (
                bad("rating", "from", &["11"]),
                &["rules.0.conditions.0.values.0"],
            ),
        ] {
            let errors = set(json!({"name": "Mine", "rules": rules})).validate();
            let refused: Vec<&str> = errors.iter().map(|error| error.field.as_str()).collect();
            assert_eq!(refused, fields, "{rules}");
        }
    }
}
