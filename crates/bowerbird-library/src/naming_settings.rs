use bowerbird_core::tag_rule::{RuleFact, RuleMatch, RuleTest, TagCondition};
use bowerbird_core::{Kind, Part, Title, ValidationError};
use bowerbird_settings::SettingsSection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::name_format::{self, NameFault, NameKind};
use crate::naming;

/// The names of the folders Bowerbird makes and the files it places. Values stand in braces; one
/// that is missing goes with the brackets around it. What is in the Library keeps its name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
#[schemars(extend("x-order" = [
    "film_folder", "show_folder", "season_folder", "specials_folder", "rules", "film_file", "episode_file",
]))]
pub struct NamingSettings {
    /// A new film's folder.
    ///
    /// Starts with `{title} ({year})`. After it: `{id}` as `[tmdbid-1]`, `{plex_id}` as `{tmdb-1}`.
    #[schemars(example = "{title} ({year}) {id}")]
    pub film_folder: String,
    /// A film's file, without its extension.
    ///
    /// Starts with `{title}` and `{year}`. Also `{quality}` `{hdr}` `{codec}` `{audio}`
    /// `{edition}` `{plex_edition}` `{group}` `{revision}` `{id}` `{plex_id}`.
    #[schemars(example = "{title} ({year}) {plex_edition} [{quality}][{hdr}]")]
    pub film_file: String,
    /// A new show's folder.
    ///
    /// As `film_folder`; the id is TheTVDB's.
    #[schemars(example = "{title} ({year}) {id}")]
    pub show_folder: String,
    /// A season's folder.
    ///
    /// `{season}` is `01`, `{season_short}` is `1`. A form a scan reads: `Season 01`, `Series 1`
    /// or `S01`.
    #[schemars(example = "Season {season_short}")]
    pub season_folder: String,
    /// The folder of season 0.
    ///
    /// A form a scan reads: `Season 00`, `S00` or `Specials`.
    #[schemars(example = &"Specials")]
    pub specials_folder: String,
    /// An episode's file, without its extension.
    ///
    /// Holds `S{season}E{episode}` or `{season_short}x{episode}`. Also `{title}` `{year}`
    /// `{episode_name}` `{air_date}` `{absolute}` `{quality}` `{hdr}` `{codec}` `{audio}`
    /// `{group}` `{revision}` `{id}` `{plex_id}`.
    #[schemars(example = "{title} - S{season}E{episode} - {episode_name} [{quality}][{hdr}]")]
    pub episode_file: String,
    /// Names for the files of films or shows with certain Tags.
    ///
    /// The first rule that holds names the file; with none, `film_file` or `episode_file` does.
    pub rules: Vec<NameRule>,
}

/// The name of the files of the films or shows its conditions hold for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(extend("x-order" = ["kind", "match", "conditions", "format"]))]
pub struct NameRule {
    /// Films or shows.
    pub kind: Kind,
    /// If all conditions must hold, or any one.
    #[serde(rename = "match", default = "all")]
    pub combine: RuleMatch,
    /// As a Tag rule's, by the fact `tag` alone.
    pub conditions: Vec<TagCondition>,
    /// The file's name, as in `film_file` or `episode_file`.
    ///
    /// A show's can hold `{air_date}`, or for shows tagged `anime` ` - {absolute}`, in place of the
    /// season and episode. A file a scan would not find by it, such as a special, takes the next
    /// name that fits.
    #[schemars(example = "{title} - {air_date} - {episode_name} {quality}")]
    pub format: String,
}

fn all() -> RuleMatch {
    RuleMatch::All
}

impl NameRule {
    /// For shows tagged `tag`.
    fn shows(tag: &str, format: &str) -> Self {
        Self {
            kind: Kind::Show,
            combine: RuleMatch::All,
            conditions: vec![TagCondition {
                fact: RuleFact::Tag,
                test: RuleTest::Is,
                values: vec![tag.to_owned()],
            }],
            format: format.to_owned(),
        }
    }

    fn file(&self) -> NameKind {
        if self.kind.is_show() {
            NameKind::EpisodeFile
        } else {
            NameKind::FilmFile
        }
    }

    /// Whether it names a file of `title` that holds `parts`: an air date finds one episode, never
    /// a special, and an absolute number only where the name `reads_back`.
    fn names(&self, title: &Title, parts: &[&Part], reads_back: impl Fn(&str) -> bool) -> bool {
        let is = |by: fn(&[name_format::Part<'_>]) -> bool| {
            name_format::parts(&self.format).is_some_and(|format| by(&format))
        };
        let dated = || match parts {
            [part] => part.season != Some(0) && part.release_dates.air.is_some(),
            _ => false,
        };
        self.kind == title.kind
            && (self.combine).holds_by_tags(&self.conditions, title.kind, &title.tags)
            && (!is(name_format::by_air_date) || dated())
            && (!is(name_format::by_absolute) || reads_back(&self.format))
    }

    fn validate(&self, at: &str) -> Vec<ValidationError> {
        let mut errors = Vec::new();
        if self.conditions.is_empty() {
            let field = format!("{at}.conditions");
            errors.push(ValidationError::new(field, "at least one condition"));
        }
        for (i, condition) in self.conditions.iter().enumerate() {
            let at = format!("{at}.conditions.{i}");
            if condition.fact == RuleFact::Tag {
                errors.extend(condition.validate(&at));
            } else {
                errors.push(ValidationError::new(format!("{at}.fact"), "`tag`"));
            }
        }
        if let Err(fault) = self.file().check_rule(&self.format) {
            let says = match fault {
                NameFault::NoEpisode => {
                    "it needs `S{season}E{episode}`, `{season_short}x{episode}` or `{air_date}`, \
                     with spaces, dots or dashes around it, or ` - {absolute}`"
                }
                fault => refusal(self.file(), fault),
            };
            errors.push(ValidationError::new(format!("{at}.format"), says));
        }
        errors
    }
}

impl Default for NamingSettings {
    fn default() -> Self {
        Self {
            film_folder: "{title} ({year})".to_owned(),
            film_file: "{title} ({year}) [{quality}][{hdr}]".to_owned(),
            show_folder: "{title} ({year})".to_owned(),
            season_folder: "Season {season}".to_owned(),
            specials_folder: "Season 00".to_owned(),
            episode_file: "{title} - S{season}E{episode} [{quality}][{hdr}]".to_owned(),
            rules: vec![
                NameRule::shows(
                    "daily",
                    "{title} - {air_date} - {episode_name} {quality} {revision}",
                ),
                NameRule::shows(
                    "anime",
                    "{title} - S{season}E{episode} - {episode_name} {quality} {revision}",
                ),
            ],
        }
    }
}

impl NamingSettings {
    /// Each rule new since `before` whose absolute number a scan does not read, by the field it is
    /// refused at. Asked at a save alone: a change to the Parser must never refuse a start.
    pub fn unread_absolutes(&self, before: &Self) -> Vec<ValidationError> {
        (self.rules.iter().enumerate())
            .filter(|(_, rule)| rule.kind.is_show() && !before.rules.contains(rule))
            .filter(|(_, rule)| !naming::absolute_reads_back(&rule.format))
            .map(|(i, _)| {
                let field = format!("{}.rules.{i}.format", Self::KEY);
                ValidationError::new(
                    field,
                    "a scan does not find an episode by it: write `{title} - {absolute}` or \
                     `[{group}] {title} {absolute}`",
                )
            })
            .collect()
    }

    /// The format of a file of `title` that holds `parts`: the first rule's that names it.
    /// `reads_back` says whether a scan finds `parts` by their absolute numbers in a format's name.
    pub(crate) fn file_format(
        &self,
        title: &Title,
        parts: &[&Part],
        reads_back: impl Fn(&str) -> bool,
    ) -> &str {
        // A show's video in no season is named as a film.
        let file = match parts.first().and_then(|part| part.season) {
            Some(_) => NameKind::EpisodeFile,
            None => NameKind::FilmFile,
        };
        (self.rules.iter())
            .find(|rule| rule.file() == file && rule.names(title, parts, &reads_back))
            .map_or_else(|| self.format(file), |rule| &rule.format)
    }

    pub fn format(&self, kind: NameKind) -> &str {
        match kind {
            NameKind::FilmFolder => &self.film_folder,
            NameKind::FilmFile => &self.film_file,
            NameKind::ShowFolder => &self.show_folder,
            NameKind::SeasonFolder => &self.season_folder,
            NameKind::SpecialsFolder => &self.specials_folder,
            NameKind::EpisodeFile => &self.episode_file,
        }
    }
}

/// What a save says of a refused format.
fn refusal(kind: NameKind, fault: NameFault) -> &'static str {
    match fault {
        NameFault::NoTitleYear if kind == NameKind::FilmFile => {
            "start it with `{title}` and `{year}`"
        }
        NameFault::NoTitleYear => {
            "start it with `{title} ({year})`; only `{id}` or `{plex_id}` can follow"
        }
        NameFault::NoEpisode => {
            "it needs `S{season}E{episode}` or `{season_short}x{episode}`, with spaces, dots or \
             dashes around it"
        }
        NameFault::NoSeason if kind == NameKind::SpecialsFolder => {
            "write it as `Season 00`, `S00` or `Specials`"
        }
        NameFault::NoSeason => "write it as `Season {season}`, `Series {season}` or `S{season}`",
        NameFault::Value => "a value in braces is not one this name has",
        NameFault::Character => r#"it cannot hold any of / \ : * ? " < > |"#,
    }
}

impl SettingsSection for NamingSettings {
    const KEY: &'static str = "naming";

    fn validate(&self) -> Vec<ValidationError> {
        let rules = (self.rules.iter().enumerate())
            .flat_map(|(i, rule)| rule.validate(&format!("{}.rules.{i}", Self::KEY)));
        (NameKind::ALL.iter())
            .filter_map(|&kind| {
                let fault = kind.check(self.format(kind)).err()?;
                let field = format!("{}.{}", Self::KEY, kind.as_str());
                Some(ValidationError::new(field, refusal(kind, fault)))
            })
            .chain(rules)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rule_is_refused_at_the_field_that_is_wrong() {
        let good = NameRule::shows("daily", "{title} - {air_date}");
        let tag = |fact, test, values: &[&str]| TagCondition {
            fact,
            test,
            values: values.iter().map(|value| (*value).to_owned()).collect(),
        };
        let with = |conditions| NameRule {
            conditions,
            ..good.clone()
        };
        let named = |kind, format: &str| NameRule {
            kind,
            format: format.to_owned(),
            ..good.clone()
        };
        let is = RuleTest::Is;
        for (rule, at) in [
            (good.clone(), None),
            (named(Kind::Film, "{title} ({year})"), None),
            (with(vec![]), Some("conditions")),
            (
                with(vec![tag(RuleFact::Tag, is, &[])]),
                Some("conditions.0.values"),
            ),
            (
                with(vec![tag(RuleFact::Genre, is, &["News"])]),
                Some("conditions.0.fact"),
            ),
            (
                named(Kind::Show, "{title} - {episode_name}"),
                Some("format"),
            ),
            (named(Kind::Show, "{title}{air_date}"), Some("format")),
            (
                named(Kind::Show, "{title} - {absolute} - {episode_name}"),
                None,
            ),
            (named(Kind::Film, "{title} - {air_date}"), Some("format")),
        ] {
            let naming = NamingSettings {
                rules: vec![rule.clone()],
                ..NamingSettings::default()
            };
            let fields: Vec<String> = (naming.validate().into_iter())
                .map(|error| error.field)
                .collect();
            let expected: Vec<String> =
                at.iter().map(|at| format!("naming.rules.0.{at}")).collect();
            assert_eq!(fields, expected, "{rule:?}");
        }
        assert_eq!(NamingSettings::default().validate(), []);
    }

    /// A number a scan reads as another episode's is refused at a save, not at a start.
    #[test]
    fn a_new_rule_by_a_number_a_scan_misreads_is_refused() {
        let naming = |formats: &[&str]| NamingSettings {
            rules: (formats.iter())
                .map(|format| NameRule::shows("anime", format))
                .collect(),
            ..NamingSettings::default()
        };
        let misread = "{title} {absolute}";
        let after = naming(&[
            "{title} - {absolute}",
            misread,
            "[{group}] {title} {absolute}",
            "{title} - S{season} - {absolute}",
            "{title} - {air_date}",
        ]);
        assert_eq!(after.validate(), []);
        let refused = |before: &NamingSettings| -> Vec<String> {
            (after.unread_absolutes(before).into_iter())
                .map(|error| error.field)
                .collect()
        };
        let [second, fourth] = [1, 3].map(|at| format!("naming.rules.{at}.format"));
        assert_eq!(refused(&naming(&[])), [second, fourth.clone()]);
        assert_eq!(refused(&naming(&[misread])), [fourth], "saved before");
    }
}
