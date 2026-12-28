use bowerbird_core::condition::{Condition, RuleFact, RuleMatch, TagFact};
use bowerbird_core::config::{ConfigKind, ValidationError};
use bowerbird_core::id::AutomationId;
use bowerbird_core::{Tag, text_enum};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::webhook::Webhook;
use crate::{code, run, samples};

text_enum! {
    /// The step an Automation runs at.
    pub enum Trigger ("trigger") {
        /// A Title is new or updated: at its add, its match, each metadata refresh, a new file and
        /// a change of the Lists it is on.
        TitleChanged = "title.changed",
        /// A new Want was asked for. Only its name, kind, year, Lists and the Tags picked for it
        /// are known.
        TitleRequested = "title.requested",
        /// A new Want has its metadata. Nothing is searched yet.
        TitleIdentified = "title.identified",
        /// A Release is chosen. The download client does not have it yet.
        TitleMatched = "title.matched",
        /// The download client has the Release.
        TitleDownloadStarted = "title.download_started",
        /// A Download got no data for 10 minutes.
        TitleDownloadStalled = "title.download_stalled",
    }
}

impl Trigger {
    /// Whether an Automation can change Tags there.
    pub fn tags(self) -> bool {
        self == Self::TitleChanged
    }

    /// Whether its event carries `fact`. `factsAt` in `ui/src/automations.ts` is the same.
    pub fn knows(self, fact: RuleFact) -> bool {
        use RuleFact::{Kind, List, Tag, Year};
        self != Self::TitleRequested || matches!(fact, Kind | Year | List | Tag)
    }
}

/// At a trigger, a script says what Bowerbird does. It has a `form`, a `code`, or both: then
/// the code runs, and the form is what it was made from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(extend("x-order" = ["name", "enabled", "priority", "trigger", "form", "description", "webhook", "code"]))]
pub struct Automation {
    /// What people call it.
    #[schemars(example = "Family films")]
    pub name: String,
    /// If it runs.
    #[serde(default = "enabled")]
    pub enabled: bool,
    /// The lowest runs first of those on its trigger.
    #[serde(default)]
    pub priority: u32,
    /// When it runs.
    pub trigger: Trigger,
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
#[schemars(extend("x-order" = ["match", "conditions", "add", "add_facts", "remove", "webhook"]))]
pub struct AutomationForm {
    /// If all conditions must hold, or any one.
    #[serde(rename = "match", default)]
    pub combine: Combine,
    /// What to test.
    ///
    /// With none, it always holds.
    #[serde(default)]
    pub conditions: Vec<Condition>,
    /// Tags to add, at `title.changed`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[schemars(example = ["family"])]
    pub add: Vec<Tag>,
    /// Facts to add as Tags, at `title.changed`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub add_facts: Vec<TagFact>,
    /// Tags to remove, at `title.changed`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[schemars(example = ["animation"])]
    pub remove: Vec<Tag>,
    /// Send the webhook, at any trigger.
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
    fn validate(&self, trigger: Trigger) -> Vec<ValidationError> {
        let mut errors = Vec::new();
        let mut refuse = |field: &str, message: &str| {
            errors.push(ValidationError::new(format!("form.{field}"), message));
        };
        let tags = !(self.add.is_empty() && self.add_facts.is_empty() && self.remove.is_empty());
        if tags && !trigger.tags() {
            refuse("add", "Tags only at title.changed");
        } else if !tags && !self.webhook {
            let field = if trigger.tags() { "add" } else { "webhook" };
            refuse(field, "an action");
        }
        if self.add.iter().any(|tag| self.remove.contains(tag)) {
            refuse("remove", "a Tag it does not add");
        }
        for (field, tags) in [("add", &self.add), ("remove", &self.remove)] {
            if let Err(error) = Tag::check_added(tags) {
                refuse(field, &error.message);
            }
        }
        errors.extend(self.refused_conditions(trigger));
        errors
    }

    /// Why a save refuses its conditions at `trigger`.
    pub fn refused_conditions(&self, trigger: Trigger) -> Vec<ValidationError> {
        let mut errors = Vec::new();
        for (i, condition) in self.conditions.iter().enumerate() {
            let at = format!("form.conditions.{i}");
            if trigger.knows(condition.fact) {
                errors.extend(condition.validate(&at));
            } else {
                let known: Vec<&str> = (RuleFact::ALL.iter())
                    .filter(|fact| trigger.knows(**fact))
                    .map(|fact| fact.as_str())
                    .collect();
                let message = format!("at {trigger}, one of {}", known.join(", "));
                errors.push(ValidationError::new(format!("{at}.fact"), message));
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
        // Beside code, the form is only what Reset goes back to.
        if let (Some(form), None) = (&self.form, &self.code) {
            errors.extend(form.validate(self.trigger));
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
        let failed = match run::compile(&self.source()) {
            Err(error) => Some(error),
            Ok(script) => (samples::samples(self.trigger).iter())
                .find_map(|sample| run::run(&script, self, &sample.event).err()),
        };
        errors.extend(failed.map(|error| ValidationError::new("code", error.to_string())));
        errors
    }
}
