use std::collections::BTreeMap;
use std::sync::LazyLock;

use bowerbird_core::condition::Known;
use bowerbird_core::id::AutomationId;
use bowerbird_core::title::comparable;
use bowerbird_core::{Tag, TagOrigin};
use bowerbird_script::{Script, ScriptError, ScriptErrorKind, ScriptHost, ScriptLimits};
use rhai::{Array, Dynamic, Map};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::automation::{Automation, Trigger};
use crate::event::AutomationEvent;
use crate::webhook::{WebhookRequest, refused_in_code};

/// What a script answered that Bowerbird does.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Action {
    TagAdd { tag: Tag },
    TagRemove { tag: Tag },
    WebhookSend { request: Box<WebhookRequest> },
}

/// An action as a script hands it over, not checked yet.
#[derive(Debug, Deserialize)]
struct Answered {
    action: String,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default)]
    headers: BTreeMap<String, String>,
}

/// What a script can call.
pub const FUNCTIONS: [&str; 10] = [
    "matches(fact, [values])",
    "no_match(fact, [values])",
    "has_part(fact, [values])",
    "has_tag(title.tags, [tags])",
    "tag_has(title.tags, [parts])",
    "on_list(title.list, [ids])",
    "tag_add(tag or fact)",
    "tag_remove(tag or fact)",
    "webhook_send()",
    "webhook_send(#{header: value})",
];

static HOST: LazyLock<ScriptHost> = LazyLock::new(|| {
    let mut host = ScriptHost::new(ScriptLimits::default());
    let on_tags = |action: &str, tags: &Dynamic| {
        let several = tags.is_array();
        let tags: Array = (texts(tags).into_iter())
            // A fact can hold text that is no Tag; one written out is refused.
            .filter(|tag| !several || Tag::new(tag).is_some())
            .map(Into::into)
            .collect();
        let mut map = Map::new();
        map.insert("action".into(), action.to_owned().into());
        map.insert("tags".into(), tags.into());
        Dynamic::from_map(map)
    };
    let any = |facts: &Dynamic, values: &Array, test: fn(&str, &str) -> bool| {
        let values = texts(&values.clone().into());
        (texts(facts).iter()).any(|fact| values.iter().any(|value| test(fact, value)))
    };
    let key = |tag: &str| Tag::new(tag).map(|tag| tag.key().collect::<String>());
    (host.engine_mut())
        // A wrong variable name fails when the code is read, not when its line runs.
        .set_strict_variables(true)
        .register_fn("tag_add", move |tags: Dynamic| on_tags("tag_add", &tags))
        .register_fn("tag_remove", move |tags: Dynamic| {
            on_tags("tag_remove", &tags)
        })
        .register_fn("webhook_send", || {
            let mut map = Map::new();
            map.insert("action".into(), "webhook_send".into());
            Dynamic::from_map(map)
        })
        .register_fn("webhook_send", |headers: Map| {
            let headers: Map = (headers.into_iter())
                .map(|(name, value)| {
                    let name = name.to_ascii_lowercase();
                    (name.into(), texts(&value).join(", ").into())
                })
                .collect();
            let mut map = Map::new();
            map.insert("action".into(), "webhook_send".into());
            map.insert("headers".into(), headers.into());
            Dynamic::from_map(map)
        })
        .register_fn("matches", move |facts: Dynamic, values: Array| {
            any(&facts, &values, same)
        })
        .register_fn("no_match", move |facts: Dynamic, values: Array| {
            !facts.is_unit() && !any(&facts, &values, same)
        })
        .register_fn("has_part", move |facts: Dynamic, values: Array| {
            any(&facts, &values, |fact, value| {
                comparable(fact).contains(&comparable(value))
            })
        })
        .register_fn("on_list", move |facts: Dynamic, values: Array| {
            any(&facts, &values, |fact, value| fact == value)
        })
        .register_fn("has_tag", move |tags: Array, values: Array| {
            let tags: Vec<_> = texts(&tags.into())
                .iter()
                .filter_map(|tag| key(tag))
                .collect();
            (texts(&values.into()).iter())
                .filter_map(|value| key(value))
                .any(|value| tags.contains(&value))
        })
        .register_fn("tag_has", move |tags: Array, values: Array| {
            let tags: Vec<_> = texts(&tags.into())
                .iter()
                .filter_map(|tag| key(tag))
                .collect();
            (texts(&values.into()).iter())
                .filter_map(|value| key(value))
                .any(|value| tags.iter().any(|tag| tag.contains(&value)))
        });
    host
});

/// By letters and digits, whatever the case or accents. A fact that is not given is no value.
fn same(fact: &str, value: &str) -> bool {
    if let (Ok(fact), Ok(value)) = (fact.parse::<f64>(), value.parse::<f64>()) {
        return (fact - value).abs() < f64::EPSILON;
    }
    let fact = comparable(fact);
    !fact.is_empty() && fact == comparable(value)
}

/// A fact's values: one, a list's, or none.
fn texts(facts: &Dynamic) -> Vec<String> {
    if facts.is_unit() {
        return Vec::new();
    }
    if let Ok(array) = facts.as_array_ref() {
        return array.iter().map(ToString::to_string).collect();
    }
    Some(facts.to_string())
        .filter(|text| !text.is_empty())
        .into_iter()
        .collect()
}

/// Compiles `source`, which must have `fn run(event)`.
pub(crate) fn compile(source: &str) -> Result<Script, ScriptError> {
    let script = HOST.compile(source)?;
    let has_run = (script.functions().iter())
        .any(|function| function.name == "run" && function.params.len() == 1);
    if !has_run {
        return Err(ScriptError::new(
            ScriptErrorKind::MissingFunction,
            "no fn run(event)",
        ));
    }
    Ok(script)
}

/// Runs a script for `event` and checks what it answers. Nothing is done.
pub fn run(
    script: &Script,
    automation: &Automation,
    event: &AutomationEvent,
) -> Result<Vec<Action>, ScriptError> {
    let answered: Vec<Answered> = HOST.call(script, "run", event)?;
    let wrong = |message: String| ScriptError::new(ScriptErrorKind::Output, message);
    let mut actions = Vec::new();
    for answered in answered {
        let tag = |raw: &str| {
            (Tag::new(raw))
                .filter(|tag| Tag::check_added([tag]).is_ok())
                .ok_or_else(|| wrong(format!("{raw:?} is no Tag")))
        };
        let name = answered.action.as_str();
        match name {
            "tag_add" | "tag_remove" => {
                for raw in &answered.tags {
                    let tag = tag(raw)?;
                    actions.push(match name {
                        "tag_add" => Action::TagAdd { tag },
                        _ => Action::TagRemove { tag },
                    });
                }
            }
            "webhook_send" => {
                if automation.webhook.is_none() {
                    return Err(wrong("webhook_send() has no URL".to_owned()));
                }
                if (actions.iter()).any(|one| matches!(one, Action::WebhookSend { .. })) {
                    return Err(wrong("webhook_send() twice for one event".to_owned()));
                }
                for (name, value) in &answered.headers {
                    if let Some(why) = refused_in_code(name, value) {
                        return Err(wrong(format!("header {name} {why}")));
                    }
                }
                let request = WebhookRequest::new(&automation.name, event, answered.headers);
                let request = Box::new(request);
                actions.push(Action::WebhookSend { request });
            }
            other => return Err(wrong(format!("{other:?} is no action"))),
        }
    }
    Ok(actions)
}

/// Does to `tags` what `actions` say, and leaves out those that change nothing: a Tag that is there
/// already, one that is not, or one a person added or removed.
pub(crate) fn done_to(
    tags: &mut BTreeMap<Tag, TagOrigin>,
    mut actions: Vec<Action>,
) -> Vec<Action> {
    actions.retain(|action| match action {
        Action::TagAdd { tag } => {
            let new = !tags.contains_key(tag);
            if new {
                tags.insert(tag.clone(), TagOrigin::Automation);
            }
            new
        }
        Action::TagRemove { tag } => {
            let own = tags.get(tag).is_some_and(|origin| !origin.is_by_hand());
            own && tags.remove(tag).is_some()
        }
        Action::WebhookSend { .. } => true,
    });
    actions
}

/// One Automation ran for real, for its last run and its Warning.
#[derive(Debug, Clone, PartialEq)]
pub struct Run {
    pub id: AutomationId,
    pub name: String,
    pub error: Option<ScriptError>,
    /// Asked for, and sent by nobody yet.
    pub webhook: Option<WebhookRequest>,
}

/// The enabled Automations of one trigger, in the order they run.
#[derive(Debug)]
pub struct Step {
    trigger: Trigger,
    automations: Vec<(AutomationId, Automation, Result<Script, ScriptError>)>,
}

impl Step {
    /// `automations` in the order they run; those of other triggers are left out.
    pub fn new(automations: Vec<(AutomationId, Automation)>, trigger: Trigger) -> Self {
        let automations = (automations.into_iter())
            .filter(|(_, one)| one.enabled && one.triggers.contains(&trigger))
            .map(|(id, one)| {
                let script = compile(&one.source());
                (id, one, script)
            })
            .collect();
        Self {
            trigger,
            automations,
        }
    }

    pub fn trigger(&self) -> Trigger {
        self.trigger
    }

    pub fn is_empty(&self) -> bool {
        self.automations.is_empty()
    }

    /// Runs each once, with `tags` as they stand then, and changes them by what it answers. One
    /// that fails does nothing, and the next one runs, with the whole time of a script to itself.
    pub fn run(&self, mut event: AutomationEvent, tags: &mut BTreeMap<Tag, TagOrigin>) -> Vec<Run> {
        let mut runs = Vec::new();
        for (id, automation, script) in &self.automations {
            event.title.tags = shown(tags);
            let done = (script.as_ref().map_err(Clone::clone))
                .and_then(|script| run(script, automation, &event));
            let (actions, error) = match done {
                Ok(actions) => (actions, None),
                Err(error) => (Vec::new(), Some(error)),
            };
            let mut webhook = None;
            for action in done_to(tags, actions) {
                if let Action::WebhookSend { request } = action {
                    webhook = Some(*request);
                }
            }
            runs.push(Run {
                id: id.clone(),
                name: automation.name.clone(),
                error,
                webhook,
            });
        }
        runs
    }
}

/// What runs for a Title that is added: as it is asked for, then once it has its details.
#[derive(Debug)]
pub struct AddSteps([Step; 2]);

impl AddSteps {
    pub fn new(automations: Vec<(AutomationId, Automation)>) -> Self {
        Self([
            Step::new(automations.clone(), Trigger::TitleRequested),
            Step::new(automations, Trigger::TitleMetadataRefreshed),
        ])
    }

    /// The Tags a Title gets that Bowerbird does not have yet. Nothing else is done.
    pub fn tags(&self, name: &str, known: &Known<'_>) -> Vec<Tag> {
        let mut tags = BTreeMap::new();
        for step in &self.0 {
            let title = known.values(name, Vec::new());
            step.run(AutomationEvent::new(step.trigger, title, None), &mut tags);
        }
        tags.into_keys().collect()
    }
}

/// The Tags a Title has, as a script reads them: not those a person took away.
pub fn shown(tags: &BTreeMap<Tag, TagOrigin>) -> Vec<String> {
    (tags.iter())
        .filter(|(_, origin)| **origin != TagOrigin::Removed)
        .map(|(tag, _)| tag.to_string())
        .collect()
}
