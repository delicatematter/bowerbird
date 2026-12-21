use std::sync::Arc;

use bowerbird_core::{
    Frequency, Language, MinIncrease, Points, Span, ValidationError, language_words,
};
use bowerbird_rules::{
    ChainSettings, ChainSettingsOf, LanguagesOf, MinIncreaseOf, PointsOf, WhenDone,
};
use bowerbird_settings::{Live, SettingsSection};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::matching_settings::MatchingSettings;
use crate::pacing::{Backoff, CallBudget, Pacer};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
#[schemars(extend("x-order" = ["delete_files_of_removed_titles", "take_files_it_cannot_check", "languages", "upgrade_language_when_done", "points", "min_increase"]))]
pub struct EngineSettings {
    /// Constant: how often the worker looks at unfinished Jobs when nothing wakes it.
    #[serde(skip)]
    pub poll_interval_seconds: u64,
    /// Constant: the first wait before a Want or adopted Title that failed to match is tried
    /// again; it doubles with every failed try.
    #[serde(skip)]
    pub match_interval_minutes: u64,
    /// Constant: the longest that wait grows to.
    #[serde(skip)]
    pub match_max_interval_minutes: u64,
    /// Constant: the least time between two searches for missing Parts, and between two
    /// matches of new Wants, so many Wants never burst at the Indexers or the metadata source.
    #[serde(skip)]
    pub start_spacing_seconds: u64,
    /// Constant: metadata source calls spent matching adopted Titles, apart from Wants;
    /// capped at each round to the source's Rate limit.
    #[serde(skip)]
    pub adopted_calls: Frequency,
    /// Delete the video files when removing a film or show.
    ///
    /// Subtitles, artwork and folders stay. On by default. When off, its files stay on disk.
    pub delete_files_of_removed_titles: bool,
    /// Also take videos it cannot look inside, like ISOs.
    ///
    /// Disc images (ISO, `VIDEO_TS`, `BDMV`), WMV or FLV, judged by size alone. When off, such
    /// releases are refused.
    pub take_files_it_cannot_check: bool,
    /// Audio languages to take, best first.
    ///
    /// `original` is the film's or show's own. A release is in the first language its name
    /// states, or in `original` when it states none. Inside one Level, earlier wins.
    #[schemars(schema_with = "chosen_languages")]
    pub languages: Vec<Language>,
    /// Let a done film or show upgrade to a better language.
    ///
    /// A copy from a Feed at the same Level replaces the file when its language is earlier on
    /// `languages`, or the same one alone where the file holds it beside another. When off, a
    /// done Want takes only a higher Level. An open Want is the same either way.
    pub upgrade_language_when_done: bool,
    /// Points that rank Releases inside a Level and language.
    ///
    /// A Release's score is the sum of those that apply to it. A higher Level always wins first.
    pub points: Points,
    /// Points a copy must score above the held file to replace it.
    ///
    /// One number per kind. A higher Level always replaces.
    pub min_increase: MinIncrease,
}

/// Every Language but `not_english`: only a Tracker Category says it (#1795), and a person
/// listing it would take a dub of every English Title. Out of the choices, a save refuses it.
/// Each choice's `title` is its [`language_words`], so a page names it as a reason does.
fn chosen_languages(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    let choices: Vec<serde_json::Value> = (Language::ALL.iter().copied())
        .filter(|language| *language != Language::NotEnglish)
        .map(|language| {
            serde_json::json!({ "const": language.as_str(), "title": language_words(language) })
        })
        .collect();
    schemars::json_schema!({ "type": "array", "items": { "type": "string", "oneOf": choices } })
}

impl Default for EngineSettings {
    fn default() -> Self {
        Self {
            poll_interval_seconds: 30,
            match_interval_minutes: 60,
            match_max_interval_minutes: 24 * 60,
            start_spacing_seconds: 60,
            adopted_calls: Frequency::new(100, Span::minutes(1)),
            delete_files_of_removed_titles: true,
            take_files_it_cannot_check: false,
            languages: vec![Language::Original],
            upgrade_language_when_done: true,
            points: Points::default(),
            min_increase: MinIncrease::default(),
        }
    }
}

impl EngineSettings {
    /// What a done Want takes, by `upgrade_language_when_done`.
    pub fn when_done(&self) -> WhenDone {
        if self.upgrade_language_when_done {
            WhenDone::LevelOrLanguage
        } else {
            WhenDone::LevelOnly
        }
    }

    pub(crate) fn match_backoff(&self) -> Backoff {
        backoff(self.match_interval_minutes, self.match_max_interval_minutes)
    }

    /// Spaced starts, as many per poll as the spacing allows.
    pub(crate) fn pacer(&self) -> Pacer {
        let spacing = self.start_spacing_seconds.max(1);
        let per_tick = self.poll_interval_seconds.max(1).div_ceil(spacing);
        Pacer::new(
            seconds(spacing),
            usize::try_from(per_tick).unwrap_or(usize::MAX),
        )
    }

    /// A few calls at once at most: the source's own burst is for Wants.
    pub(crate) fn adopted_budget(&self) -> CallBudget {
        CallBudget::new(self.adopted_calls, 10)
    }
}

fn seconds(value: u64) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}

fn backoff(first_minutes: u64, max_minutes: u64) -> Backoff {
    Backoff {
        first: seconds(first_minutes.saturating_mul(60)).max(1),
        max: seconds(max_minutes.saturating_mul(60)),
    }
}

/// `languages` as saved now, for the areas that rank Releases outside the engine.
pub fn languages_of(settings: Live<EngineSettings>) -> LanguagesOf {
    Arc::new(move || settings.get().languages.clone())
}

/// What the Rule chain reads of `engine` and `matching` as saved now, `take_files_it_cannot_check` as
/// placement does.
pub fn chain_settings_of(
    settings: Live<EngineSettings>,
    matching: Live<MatchingSettings>,
) -> ChainSettingsOf {
    Arc::new(move || {
        let saved = settings.get();
        ChainSettings {
            languages: saved.languages.clone(),
            take_files_it_cannot_check: saved.take_files_it_cannot_check,
            names: matching.get().names(),
        }
    })
}

/// `points` as saved now, for `Profiles` to score by.
pub fn points_of(settings: Live<EngineSettings>) -> PointsOf {
    Arc::new(move || settings.get().points)
}

/// `min_increase` as saved now, as [`points_of`].
pub fn min_increase_of(settings: Live<EngineSettings>) -> MinIncreaseOf {
    Arc::new(move || settings.get().min_increase)
}

impl SettingsSection for EngineSettings {
    const KEY: &'static str = "engine";

    fn validate(&self) -> Vec<ValidationError> {
        let key = format!("{}.languages", Self::KEY);
        let mut errors = Vec::new();
        if self.languages.is_empty() {
            errors.push(ValidationError::new(&key, "at least one language"));
        }
        for (index, language) in self.languages.iter().enumerate() {
            if self.languages[..index].contains(language) {
                errors.push(ValidationError::new(
                    format!("{key}.{index}"),
                    format!("{} is listed twice", language_words(*language)),
                ));
            }
        }
        errors
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn languages_must_list_one_and_each_once() {
        let with = |languages: Vec<Language>| EngineSettings {
            languages,
            ..EngineSettings::default()
        };
        let fields = |settings: EngineSettings| -> Vec<String> {
            settings.validate().into_iter().map(|e| e.field).collect()
        };
        assert!(fields(EngineSettings::default()).is_empty());
        assert_eq!(fields(with(Vec::new())), ["engine.languages"]);
        let twice = vec![Language::Original, Language::Hungarian, Language::Original];
        assert_eq!(fields(with(twice)), ["engine.languages.2"]);
    }

    /// #1795: `not_english` is no choice, and a save listing it is refused.
    #[test]
    fn not_english_is_no_language_a_person_lists() {
        let schema = schemars::schema_for!(EngineSettings).to_value();
        let fields = bowerbird_settings::fields_of(&schema, &serde_json::Map::new(), "", None);
        let field = fields.iter().find(|f| f.key == "languages").unwrap();
        let choices = &field.item.as_ref().unwrap().choices;
        assert!(choices.iter().any(|c| c == "original"), "{choices:?}");
        assert!(!choices.iter().any(|c| c == "not_english"), "{choices:?}");
        let refused = field.errors("engine.languages", &serde_json::json!(["not_english"]));
        assert_eq!(refused.len(), 1, "{refused:?}");
    }
}
