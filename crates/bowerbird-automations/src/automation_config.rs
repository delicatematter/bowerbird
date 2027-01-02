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
    /// A step an automation runs at.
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
        use RuleFact::{Kind, List, NewEpisodes, Ongoing, Tag, Year};
        match (self, fact) {
            (Self::TitleRequested, _) => matches!(fact, Kind | Year | List | Tag),
            (_, Ongoing) => self == Self::SeasonEnumerated,
            (_, NewEpisodes) => self == Self::TitleEnumerated,
            _ => self.is_enumerated() || !fact.is_of_what_is_held(),
        }
    }

    /// Whether its event is of one film, show or season that is held, which `cleanup_mark()` marks.
    pub fn is_enumerated(self) -> bool {
        matches!(self, Self::TitleEnumerated | Self::SeasonEnumerated)
    }
}

/// At its triggers, a script says what Bowerbird does. Its `conditions` and `actions` make the
/// script. Beside `code`, the code runs, and they are what it was made from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(extend("x-order" = ["name", "enabled", "priority", "triggers", "match", "conditions", "actions", "description", "webhook", "code"]))]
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
    /// If all conditions must hold, or any one.
    #[serde(rename = "match", default)]
    pub combine: Combine,
    /// What to test.
    ///
    /// With none, it always holds.
    #[serde(default)]
    pub conditions: Vec<Condition>,
    /// What it does when they hold.
    #[serde(default)]
    pub actions: Actions,
    /// What it does, for people.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(example = "Tags films from the fifties")]
    pub description: Option<String>,
    /// Where `webhook_send()` goes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub webhook: Option<Webhook>,
    /// Rhai with `fn run(event)`, which answers a list of actions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(example = "fn run(event) { [tag_add(\"family\")] }", extend("x-code" = true))]
    pub code: Option<String>,
}

/// Each key has the name of the script function it stands for.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(extend("x-order" = ["tag_add", "tag_add_facts", "tag_remove", "cleanup_mark", "webhook_send"]))]
pub struct Actions {
    /// Tags to add.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[schemars(example = ["family"])]
    pub tag_add: Vec<Tag>,
    /// Facts to add as tags.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tag_add_facts: Vec<TagFact>,
    /// Tags to remove.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[schemars(example = ["animation"])]
    pub tag_remove: Vec<Tag>,
    /// Mark the film, show or season for cleanup.
    ///
    /// Only at `title.enumerated` and `season.enumerated`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub cleanup_mark: bool,
    /// Send the webhook.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub webhook_send: bool,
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
    /// What runs: its code, else what its conditions and actions make.
    pub fn source(&self) -> String {
        (self.code.clone()).unwrap_or_else(|| code::generate(self))
    }

    fn refused_actions(&self) -> Vec<ValidationError> {
        let Actions {
            tag_add,
            tag_add_facts,
            tag_remove,
            cleanup_mark,
            webhook_send,
        } = &self.actions;
        let mut errors = Vec::new();
        let mut refuse = |field: &str, message: &str| {
            errors.push(ValidationError::new(field, message));
        };
        let tags = !(tag_add.is_empty() && tag_add_facts.is_empty() && tag_remove.is_empty());
        if !tags && !webhook_send && !cleanup_mark {
            refuse("actions", "an action");
        }
        if *cleanup_mark && !self.triggers.iter().all(|one| one.is_enumerated()) {
            refuse("actions.cleanup_mark", run::MARKS_AT);
        }
        if tag_add.iter().any(|tag| tag_remove.contains(tag)) {
            refuse("actions.tag_remove", "a tag it does not add");
        }
        for (field, tags) in [
            ("actions.tag_add", tag_add),
            ("actions.tag_remove", tag_remove),
        ] {
            if let Err(error) = Tag::check_added(tags) {
                refuse(field, &error.message);
            }
        }
        if *webhook_send && self.webhook.is_none() {
            refuse("webhook.url", "required");
        }
        errors
    }

    /// Why a save refuses its conditions: each trigger has to know what they test.
    pub fn refused_conditions(&self) -> Vec<ValidationError> {
        let mut errors = Vec::new();
        for (i, condition) in self.conditions.iter().enumerate() {
            let at = format!("conditions.{i}");
            let unknown_at = (self.triggers.iter()).find(|one| !one.knows(condition.fact));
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
    const FILE: &'static str = "automations";
    type Id = AutomationId;

    /// It can mark for cleanup.
    fn deletes_files(&self) -> bool {
        run::can_mark(&self.source())
    }

    /// The code must compile and answer every test event.
    fn validate(&self) -> Vec<ValidationError> {
        let mut errors = Vec::new();
        if self.name.trim().is_empty() {
            errors.push(ValidationError::new("name", "a name"));
        }
        let description = self.description.as_deref().unwrap_or_default();
        if description.contains(char::is_control) {
            errors.push(ValidationError::new("description", "one line of text"));
        }
        if self.triggers.is_empty() {
            errors.push(ValidationError::new("triggers", "at least one"));
        }
        // Beside code, they are only what Reset goes back to.
        if self.code.is_none() {
            errors.extend(self.refused_actions());
            errors.extend(self.refused_conditions());
        }
        errors.extend(self.webhook.iter().flat_map(Webhook::validate));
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
