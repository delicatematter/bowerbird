use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use bowerbird_core::condition::Known;
use bowerbird_core::id::AutomationId;
use bowerbird_core::title::comparable;
use bowerbird_core::{Tag, TagOrigin};
use bowerbird_script::{Script, ScriptError, ScriptErrorKind, ScriptHost, ScriptLimits};
use rhai::{Array, Dynamic, Map};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::automation_config::{Automation, Trigger};
use crate::event::AutomationEvent;
use crate::webhook::{WebhookRequest, refused_in_code};

/// What a script answered that Bowerbird does, and what it leaves out.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Action {
    TagAdd {
        tag: Tag,
    },
    TagRemove {
        tag: Tag,
    },
    /// Of a fact's tags to add, one past `Tag::MAX_CHARS`: not added.
    TagTooLong {
        tag: Tag,
    },
    /// The film, show or season of the event.
    CleanupMark,
    WebhookSend {
        request: Box<WebhookRequest>,
    },
}

/// An action as a script hands it over, not checked yet.
#[derive(Debug, Deserialize)]
struct Answered {
    action: String,
    #[serde(default)]
    tags: Vec<String>,
    /// `tags` came as a list, as a fact's do.
    #[serde(default)]
    several: bool,
    #[serde(default)]
    headers: BTreeMap<String, String>,
}

/// What a script can call.
pub const FUNCTIONS: [&str; 11] = [
    "matches(fact, [values])",
    "no_match(fact, [values])",
    "has_part(fact, [values])",
    "has_tag(title.tags, [tags])",
    "tag_has(title.tags, [parts])",
    "on_list(title.list, [ids])",
    "tag_add(tag or fact)",
    "tag_remove(tag or fact)",
    "cleanup_mark()",
    "webhook_send()",
    "webhook_send(#{header: value})",
];

/// Which triggers an Automation that marks may have.
pub(crate) const MARKS_AT: &str = "only at title.enumerated and season.enumerated";

/// Compiles only code with no `cleanup_mark()`: there it is an operator, so a call is no syntax.
static NO_MARK: LazyLock<ScriptHost> = LazyLock::new(|| {
    let mut host = ScriptHost::new(ScriptLimits::default());
    // Refused only for a word of the language.
    (host.engine_mut())
        .register_custom_operator("cleanup_mark", 1)
        .ok();
    host
});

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
        map.insert("several".into(), several.into());
        Dynamic::from_map(map)
    };
    let bare = |action: &str| {
        let mut map = Map::new();
        map.insert("action".into(), action.to_owned().into());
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
        // Else a misspelled field reads as an empty one.
        .set_fail_on_invalid_map_property(true)
        .register_fn("tag_add", move |tags: Dynamic| on_tags("tag_add", &tags))
        .register_fn("tag_remove", move |tags: Dynamic| {
            on_tags("tag_remove", &tags)
        })
        .register_fn("cleanup_mark", move || bare("cleanup_mark"))
        .register_fn("webhook_send", move || bare("webhook_send"))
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

/// Compiles its code, which must have `fn run(event)`.
pub(crate) fn compile(automation: &Automation) -> Result<Script, ScriptError> {
    let source = automation.source();
    let script = HOST.compile(&source)?;
    if !automation.triggers.iter().all(|one| one.is_enumerated())
        && NO_MARK.compile(&source).is_err()
    {
        return Err(marks_elsewhere());
    }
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

/// Whether the code can mark: only code that has the word does ([`run`]).
pub(crate) fn can_mark(source: &str) -> bool {
    source.contains("cleanup_mark")
}

fn marks_elsewhere() -> ScriptError {
    ScriptError::new(
        ScriptErrorKind::Output,
        format!("cleanup_mark() {MARKS_AT}"),
    )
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
        let name = answered.action.as_str();
        match name {
            "tag_add" | "tag_remove" => {
                for raw in &answered.tags {
                    let no_tag = || wrong(format!("{raw:?} is no tag"));
                    let tag = Tag::new(raw).ok_or_else(no_tag)?;
                    let fits = Tag::check_added([&tag]).is_ok();
                    if !fits && !answered.several {
                        return Err(no_tag());
                    }
                    actions.push(match name {
                        "tag_add" if fits => Action::TagAdd { tag },
                        "tag_add" => Action::TagTooLong { tag },
                        _ => Action::TagRemove { tag },
                    });
                }
            }
            // A call by its name in a text compiles anywhere.
            "cleanup_mark" if !event.trigger.is_enumerated() => return Err(marks_elsewhere()),
            // A name put together, as `"cleanup" + "_mark"`, would hide the mark from a save.
            "cleanup_mark" if !can_mark(&automation.source()) => {
                return Err(wrong("cleanup_mark is written as one word".to_owned()));
            }
            "cleanup_mark" => actions.push(Action::CleanupMark),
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
/// already, one that is not, or one a person added or removed. `can_mark`: a mark would change
/// something, once.
pub(crate) fn done_to(
    tags: &mut BTreeMap<Tag, TagOrigin>,
    mut can_mark: bool,
    mut actions: Vec<Action>,
) -> Vec<Action> {
    let mut left_out = BTreeSet::new();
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
        Action::TagTooLong { tag } => !tags.contains_key(tag) && left_out.insert(tag.clone()),
        Action::CleanupMark => std::mem::take(&mut can_mark),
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
    /// The Tags it added and removed.
    pub changed_tags: BTreeSet<Tag>,
    /// It marks the film, show or season of the event.
    pub cleanup_mark: bool,
    /// Of a fact's Tags, those not added.
    pub too_long: Vec<Tag>,
    /// Asked for, and sent by nobody yet.
    pub webhook: Option<WebhookRequest>,
}

/// The Tags that `runs` left out as too long.
pub fn too_long(runs: &[Run]) -> BTreeSet<Tag> {
    (runs.iter())
        .flat_map(|run| run.too_long.iter().cloned())
        .collect()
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
                let script = compile(&one);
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
            let (mut webhook, mut cleanup_mark, mut too_long) = (None, false, Vec::new());
            let mut changed_tags = BTreeSet::new();
            for action in done_to(tags, true, actions) {
                match action {
                    Action::WebhookSend { request } => webhook = Some(*request),
                    Action::CleanupMark => cleanup_mark = true,
                    Action::TagTooLong { tag } => too_long.push(tag),
                    Action::TagAdd { tag } | Action::TagRemove { tag } => {
                        changed_tags.insert(tag);
                    }
                }
            }
            runs.push(Run {
                id: id.clone(),
                name: automation.name.clone(),
                error,
                changed_tags,
                cleanup_mark,
                too_long,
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
