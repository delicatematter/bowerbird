use std::collections::BTreeSet;

use bowerbird_core::condition::{Condition, RuleFact, RuleMatch, TagFact};
use bowerbird_core::config::{ConfigKind, ValidationError};
use bowerbird_core::id::AutomationId;
use bowerbird_core::{Tag, text_enum};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::webhook::Webhook;
use crate::{code, run, samples};

text_enum! {
    /// A step an Automation runs at.
    #[derive(PartialOrd, Ord)]
    pub enum Trigger ("trigger") {
        /// A new Want was asked for. Only its name, kind, year, Lists and Tags are known.
        TitleRequested = "title.requested",
        /// A person or agent picked the Title's match.
        TitleIdentified = "title.identified",
        /// The metadata source answered for the Title, the first time or again.
        TitleMetadataRefreshed = "title.metadata_refreshed",
        /// A Release is chosen. The download client does not have it yet.
        TitleMatched = "title.matched",
        /// The download client has the Release.
        TitleDownloadStarted = "title.download_started",
        /// A Download got no data for 10 minutes.
        TitleDownloadStalled = "title.download_stalled",
        /// Bowerbird placed the Release's files in the Library.
        TitlePlaced = "title.placed",
        /// The `enumerate` Schedule came to the Title: each film and show in turn.
        TitleEnumerated = "title.enumerated",
        /// The `enumerate` Schedule came to one season of a show: each in turn.
        SeasonEnumerated = "season.enumerated",
    }
}

impl Trigger {
    /// Whether its event carries `fact`. `factsAt` in `ui/src/automations.ts` is the same.
    pub fn knows(self, fact: RuleFact) -> bool {
        use RuleFact::{FinishedAiring, Kind, List, NewEpisodes, Tag, Year};
        match (self, fact) {
            (Self::TitleRequested, _) => matches!(fact, Kind | Year | List | Tag),
            (_, FinishedAiring) => self == Self::SeasonEnumerated,
            (_, NewEpisodes) => self == Self::TitleEnumerated,
            _ => self.is_enumerated() || !fact.is_of_what_is_held(),
        }
    }

    /// Whether its event is of one film, show or season that is held, which `cleanup_mark()` marks.
    pub fn is_enumerated(self) -> bool {
        matches!(self, Self::TitleEnumerated | Self::SeasonEnumerated)
    }
}

/// At its triggers, a script says what Bowerbird does. It has a `form`, a `code`, or both: then
/// the code runs, and the form is what it was made from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(extend("x-order" = ["name", "enabled", "priority", "triggers", "form", "description", "webhook", "code"]))]
pub struct Automation {
    /// What people call it.
    #[schemars(example = "Family films")]
    pub name: String,
    /// If it runs.
    #[serde(default = "enabled")]
    pub enabled: bool,
    /// The lowest runs first of those on one trigger.
    #[serde(default)]
    pub priority: u32,
    /// When it runs: at each of these.
    pub triggers: BTreeSet<Trigger>,
    /// What its code is made from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub form: Option<AutomationForm>,
    /// What it does, for people.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(example = "Tags films from the fifties")]
    pub description: Option<String>,
    /// Where `webhook_send()` goes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub webhook: Option<Webhook>,
    /// Rhai with `fn run(event)`, which answers a list of actions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(example = "fn run(event) { [tag_add(\"family\")] }")]
    pub code: Option<String>,
}

/// What a person fills in. Bowerbird makes the script from it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(extend("x-order" = ["match", "conditions", "add", "add_facts", "remove", "cleanup_mark", "webhook"]))]
pub struct AutomationForm {
    /// If all conditions must hold, or any one.
    #[serde(rename = "match", default)]
    pub combine: Combine,
    /// What to test.
    ///
    /// With none, it always holds.
    #[serde(default)]
    pub conditions: Vec<Condition>,
    /// Tags to add.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[schemars(example = ["family"])]
    pub add: Vec<Tag>,
    /// Facts to add as Tags.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub add_facts: Vec<TagFact>,
    /// Tags to remove.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[schemars(example = ["animation"])]
    pub remove: Vec<Tag>,
    /// Mark the film, show or season for cleanup.
    ///
    /// Only at `title.enumerated` and `season.enumerated`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub cleanup_mark: bool,
    /// Send the webhook.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub webhook: bool,
}

/// [`RuleMatch`], all unless said.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct Combine(pub RuleMatch);

impl Default for Combine {
    fn default() -> Self {
        Self(RuleMatch::All)
    }
}

fn enabled() -> bool {
    true
}

impl Automation {
    /// `DESCRIPTION_CHARS` in `ui/src/automations.ts` is the same.
    const DESCRIPTION_CHARS: usize = 200;

    /// What runs: its code, else what its form makes.
    pub fn source(&self) -> String {
        match (&self.code, &self.form) {
            (Some(code), _) => code.clone(),
            (None, Some(form)) => code::generate(form),
            (None, None) => String::new(),
        }
    }
}

impl AutomationForm {
    fn validate(&self, triggers: &BTreeSet<Trigger>) -> Vec<ValidationError> {
        let mut errors = Vec::new();
        let mut refuse = |field: &str, message: &str| {
            errors.push(ValidationError::new(format!("form.{field}"), message));
        };
        let tags = !(self.add.is_empty() && self.add_facts.is_empty() && self.remove.is_empty());
        if !tags && !self.webhook && !self.cleanup_mark {
            refuse("add", "an action");
        }
        if self.cleanup_mark && !triggers.iter().all(|one| one.is_enumerated()) {
            refuse("cleanup_mark", run::MARKS_AT);
        }
        if self.add.iter().any(|tag| self.remove.contains(tag)) {
            refuse("remove", "a Tag it does not add");
        }
        for (field, tags) in [("add", &self.add), ("remove", &self.remove)] {
            if let Err(error) = Tag::check_added(tags) {
                refuse(field, &error.message);
            }
        }
        errors.extend(self.refused_conditions(triggers));
        errors
    }

    /// Why a save refuses its conditions: each of `triggers` has to know what they test.
    pub fn refused_conditions(&self, triggers: &BTreeSet<Trigger>) -> Vec<ValidationError> {
        let mut errors = Vec::new();
        for (i, condition) in self.conditions.iter().enumerate() {
            let at = format!("form.conditions.{i}");
            let unknown_at = triggers.iter().find(|one| !one.knows(condition.fact));
            if let Some(trigger) = unknown_at {
                let known: Vec<&str> = (RuleFact::ALL.iter())
                    .filter(|fact| trigger.knows(**fact))
                    .map(|fact| fact.as_str())
                    .collect();
                let message = format!("at {trigger}, one of {}", known.join(", "));
                errors.push(ValidationError::new(format!("{at}.fact"), message));
            } else {
                errors.extend(condition.validate(&at));
            }
        }
        errors
    }
}

impl ConfigKind for Automation {
    const KEY: &'static str = "automation";
    const FOLDER: &'static str = "automations";
    type Id = AutomationId;

    /// The code must compile and answer every test event.
    fn validate(&self) -> Vec<ValidationError> {
        let mut errors = Vec::new();
        if self.name.trim().is_empty() {
            errors.push(ValidationError::new("name", "a name"));
        }
        let description = self.description.as_deref().unwrap_or_default();
        if description.chars().count() > Self::DESCRIPTION_CHARS
            || description.contains(char::is_control)
        {
            let message = format!("one line of at most {} characters", Self::DESCRIPTION_CHARS);
            errors.push(ValidationError::new("description", message));
        }
        if self.triggers.is_empty() {
            errors.push(ValidationError::new("triggers", "at least one"));
        }
        // Beside code, the form is only what Reset goes back to.
        if let (Some(form), None) = (&self.form, &self.code) {
            errors.extend(form.validate(&self.triggers));
            if form.webhook && self.webhook.is_none() {
                errors.push(ValidationError::new("webhook.url", "required"));
            }
        }
        errors.extend(self.webhook.iter().flat_map(Webhook::validate));
        if self.form.is_none() && self.code.is_none() {
            errors.push(ValidationError::new("code", "a form or code"));
        }
        if !errors.is_empty() {
            return errors;
        }
        let failed = match run::compile(self) {
            Err(error) => Some(error),
            Ok(script) => (samples::samples(&self.triggers).iter())
                .find_map(|sample| run::run(&script, self, &sample.event).err()),
        };
        errors.extend(failed.map(|error| ValidationError::new("code", error.to_string())));
        errors
    }
}
