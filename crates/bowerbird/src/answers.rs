//! An answer holds constants and values (docs/engineering-principles.md, E17). A string with no
//! type of its own can hold a sentence, so each one is named here: in [`TEXTS`] with what it
//! holds, in [`ERRORS`], or in [`BREAKS`], the sentences still to replace. `ui/scripts/free-text.test.ts`
//! fails when a name joins `BREAKS`.
//!
//! A name is `Type.field`, `Type[tag].field` in a tagged variant, or `Type` for a type that
//! is a string. But for a break, a field's name alone stands for it in every type.

use std::collections::BTreeSet;

use bowerbird_core::{FreeText, Registry, Timestamp};
use serde::Deserialize;
use serde_json::{Map, Value};

const BREAKS: &str = include_str!("../../../ui/scripts/text-breaks.json");

/// The names still to replace.
#[derive(Deserialize)]
struct Breaks {
    /// Each holds a sentence, or values in one. `types.ts` makes it a [`FreeText`], so no page
    /// starts to read it.
    sentences: BTreeSet<String>,
    /// Each holds one constant of a fixed list, as a string with no enum.
    constants: BTreeSet<String>,
}

fn breaks() -> Breaks {
    serde_json::from_str(BREAKS).expect("text-breaks.json parses")
}

/// What an answer's strings hold, by what they are. None of them is a reason, a result or a
/// state: those are an enum.
const TEXTS: &[(&str, &[&str])] = &[
    (
        "an id, a token or a key of its own",
        &[
            "AdapterId",
            "AutomationCheckOutput.functions",
            "AutomationId",
            "CacheClearOutput.cleared",
            "ClientDownloadId",
            "ConfigItemId",
            "EventId",
            "FeedbackId",
            "FixtureName",
            "HeldBack.id",
            "InfoHash",
            "JobId",
            "ListingReport.read",
            "LoggedEvent[token.refused].operation",
            "MediaFileId",
            "MediaPathId",
            "PartId",
            "ProfileId",
            "RecentResponse.function",
            "RefusalId",
            "ReleaseId",
            "ScheduleId",
            "ScheduleRunId",
            "SecretName",
            "SiteText",
            "TaskId",
            "TitleId",
            "TitleValues.list",
            "TokenAddOutput.value",
            "TokenId",
            "TrackerId",
            "TurnedDownBy",
            "UserId",
            "WantId",
            "WarningId",
            "WarningItem.id",
            "WebhookId",
            "alg",
            "automation",
            "beaten_by",
            "blocked_by",
            "by",
            "changed",
            "crv",
            "field",
            "held",
            "hosts_added",
            "ids_tried",
            "imdb_id",
            "info_hash",
            "install_id",
            "key",
            "keys",
            "kid",
            "kty",
            "media_file_id",
            "other_ids",
            "pem",
            "pending",
            "required",
            "secret",
            "session",
            "settings",
            "site_id",
            "title_id",
            "token",
            "use",
            "user",
            "variables",
            "x",
            "y",
        ],
    ),
    (
        "a name that a person, a site, a file or a metadata source gave",
        &[
            "Email",
            "Tag",
            "TitleValues.kind",
            "TitleValues.status",
            "aliases",
            "automation_name",
            "best",
            "category",
            "countries",
            "country",
            "decade",
            "display_name",
            "dropped",
            "edition",
            "episode_name",
            "genre",
            "genres",
            "group",
            "indexer",
            "keyword",
            "keywords",
            "language",
            "name",
            "network",
            "oidc",
            "original_language",
            "original_name",
            "proxy",
            "release",
            "release_name",
            "release_names",
            "replacement",
            "replaces",
            "running_release",
            "saved_best",
            "show_type",
            "studio",
            "studios",
            "tagged",
            "tags",
            "title_name",
            "titles",
            "torrent_name",
            "tracker",
            "user_name",
            "username",
        ],
    ),
    (
        "a file, a folder or what a file holds",
        &[
            "FolderListOutput.items",
            "LibraryPath",
            "code",
            "default",
            "deletes_folder",
            "download_folder",
            "file",
            "files",
            "folder",
            "from_folder",
            "outside",
            "path",
            "paths",
            "poster",
            "radarr",
            "root_folder",
            "sonarr",
            "to_folder",
        ],
    ),
    (
        "an address, or a part of one",
        &[
            "DownloadLink",
            "address",
            "host",
            "hosts",
            "info_url",
            "link",
            "link_access",
            "mcp_url",
            "next",
            "plain_params",
            "proxy_address",
            "redirect",
            "redirect_host",
            "relay_url",
            "session_cookie",
            "url",
        ],
    ),
    (
        "a day, `YYYY-MM-DD`",
        &[
            "air",
            "air_date",
            "aired",
            "cinema",
            "day_from",
            "digital",
            "first_out_date",
            "last_out_date",
            "out_date",
            "out_dates",
            "physical",
            "released",
        ],
    ),
    (
        "a value in its one written form",
        &[
            "Condition.values",
            "Frequency",
            "Percent",
            "Rate",
            "Size",
            "SizePer",
            "Span",
            "choices",
            "commit",
            "example",
            "pattern",
            "version",
            "written_by",
        ],
    ),
    (
        "a name format, and the values in it",
        &[
            "SourceName.fixed",
            "SourceName.format",
            "SourceName.theirs",
            "SourceName.without",
        ],
    ),
    (
        "what a person wrote",
        &[
            "Automation.description",
            "AutomationRow.description",
            "FeedbackSent.expected",
            "Profile.description",
            "ProfileSummary.description",
            "about",
            "doing",
            "feedback",
            "happened",
        ],
    ),
    (
        "what a metadata source or a site wrote",
        &["attribution", "overview", "terms"],
    ),
    (
        "a tracker's request and answer, as sent",
        &[
            "AdapterProblem.line",
            "ListingDrop.value",
            "Yield.found",
            "body",
            "form",
            "headers",
            "query",
        ],
    ),
    (
        "documentation: of a setting, a variable or the adapter contract",
        &[
            "AdapterContractOutput.text",
            "Field.description",
            "called",
            "choice_names",
            "guide",
            "help",
            "label",
            "meaning",
            "other_errors",
            "reads",
            "signature",
            "source",
            "when",
        ],
    ),
    (
        "any JSON: a config item, a script's value or a schema",
        &[
            "AdapterContractFunction.input",
            "AdapterContractFunction.output",
            "AdapterContractOutput.header",
            "ChangedValue.from",
            "ChangedValue.to",
            "ConfigChange.item",
            "ConfigSchemaOutput.kinds",
            "Field.default",
            "Item.item",
            "SaveFieldError.problems",
            "SettingsGetOutput.values",
            "SiteRequest.json",
            "SiteRequest.state",
            "SiteResponse.state",
            "TitleValues.rating",
            "TitleValues.votes",
            "TitleValues.year",
            "WarningDetail.ours",
            "WarningDetail.yours",
            "WarningGetOutput.ours",
            "WarningGetOutput.yours",
            "Written.problems",
            "Yield.next",
            "Yield.request",
        ],
    ),
];

/// The [`FreeText`] of answers: errors, and what a download client or an adapter said.
const ERRORS: &[&str] = &[
    "AdapterProblem.expected",
    "AdapterProblem.got",
    "AdapterProblem.hint",
    "AdapterProblem.message",
    "DownloadProgress.message",
    "DownloadProgress.reported_state",
    "DownloadSummary.message",
    "DownloadSummary.reported_state",
    "LastRun.webhook_error",
    "LoggedEvent[sink.failed].reason",
    "OperationError.hint",
    "OperationError.message",
    "SaveFieldError.message",
    "ScriptError.hint",
    "ScriptError.message",
    "SinkStatus.failing",
    "Stuck.reason",
    "TestedResponse.message",
    "ValidationError.message",
    "error",
];

/// Names that say a sentence follows, so none is listed alone.
const SENTENCES: [&str; 12] = [
    "change", "detail", "kind", "message", "note", "outcome", "reason", "result", "state", "text",
    "why", "words",
];

/// Calls `then` with the name and the schema of each place in `schema` that takes any text.
fn each_text(at: &str, schema: &mut Value, then: &mut dyn FnMut(&str, &mut Map<String, Value>)) {
    let object = match schema {
        Value::Object(object) => object,
        // `true`: any JSON.
        Value::Bool(true) => return then(at, &mut Map::new()),
        _ => return,
    };
    let properties = object.get_mut("properties").and_then(Value::as_object_mut);
    let mut at = at.to_owned();
    if let Some(properties) = properties {
        let tags = properties.values().filter_map(|field| field.get("const"));
        let tag: String = tags
            .filter_map(Value::as_str)
            .map(|tag| format!("[{tag}]"))
            .collect();
        at.push_str(&tag);
        for (name, field) in properties {
            each_text(&format!("{at}.{name}"), field, then);
        }
    }
    for key in ["oneOf", "anyOf"] {
        if let Some(Value::Array(variants)) = object.get_mut(key) {
            for variant in variants {
                each_text(&at, variant, then);
            }
            return;
        }
    }
    if ["$ref", "enum", "const"]
        .iter()
        .any(|key| object.contains_key(*key))
    {
        return;
    }
    let text = match object.get("type") {
        Some(Value::String(kind)) => kind == "string",
        Some(Value::Array(kinds)) => kinds.contains(&Value::from("string")),
        _ => true,
    };
    if text {
        then(&at, object);
    }
    for key in ["items", "additionalProperties"] {
        if let Some(inner) = object.get_mut(key) {
            each_text(&at, inner, then);
        }
    }
    if let Some(Value::Object(patterns)) = object.get_mut("patternProperties") {
        for inner in patterns.values_mut() {
            each_text(&at, inner, then);
        }
    }
}

/// [`each_text`] of an answer named `name` and of each type it names.
fn each_answer_text(
    name: &str,
    schema: &mut Value,
    then: &mut dyn FnMut(&str, &mut Map<String, Value>),
) {
    each_text(name, schema, then);
    if let Some(Value::Object(defs)) = schema.get_mut("$defs") {
        for (name, def) in defs {
            each_text(name, def, then);
        }
    }
}

/// `schema` with each sentence as the [`FreeText`] a page sees.
pub(crate) fn with_breaks(name: &str, mut schema: Value) -> Value {
    let breaks = breaks().sentences;
    each_answer_text(name, &mut schema, &mut |at, text| {
        if breaks.contains(at) {
            text.insert("format".to_owned(), FreeText::FORMAT.into());
        }
    });
    schema
}

/// Every text in `answers`, each by its name, and whether it is an error or another
/// program's words. A time is none.
fn texts_of(answers: Vec<(String, Value)>) -> BTreeSet<(String, bool)> {
    let mut found = BTreeSet::new();
    for (name, mut schema) in answers {
        each_answer_text(&name, &mut schema, &mut |at, text| {
            let format = text.get("format").and_then(Value::as_str);
            if format != Some(Timestamp::FORMAT) {
                found.insert((at.to_owned(), format == Some(FreeText::FORMAT)));
            }
        });
    }
    found
}

fn answers(registry: &Registry) -> Vec<(String, Value)> {
    let outputs = registry.iter().map(|spec| {
        let name = crate::ui_types::output_name(spec.name);
        (name, Value::Object((*spec.output_schema).clone()))
    });
    outputs.chain(crate::ui_types::served()).collect()
}

/// What is wrong with `found`, against `texts` and `breaks`.
fn faults(
    found: &BTreeSet<(String, bool)>,
    texts: &[&'static str],
    errors: &[&'static str],
    breaks: &BTreeSet<String>,
) -> Vec<String> {
    let mut faults = Vec::new();
    let mut used = BTreeSet::new();
    for (name, free) in found {
        let field = name
            .rsplit_once('.')
            .map_or(name.as_str(), |(_, field)| field);
        if breaks.contains(name) {
            used.insert(name.as_str());
            continue;
        }
        let listed = if *free { errors } else { texts };
        let named = |name: &str| listed.iter().find(|listed| **listed == name);
        match named(name).or_else(|| named(field)) {
            Some(listed) => {
                used.insert(listed);
            }
            None => faults.push(format!(
                "{name} can hold a sentence: answer a constant with its values, or for an error \
                 `FreeText`"
            )),
        }
    }
    let listed = texts.iter().chain(errors).copied();
    for name in listed.chain(breaks.iter().map(String::as_str)) {
        if !used.contains(name) {
            faults.push(format!("{name} is listed, and no answer has it as text"));
        }
        if SENTENCES.contains(&name) {
            faults.push(format!(
                "{name} is listed for every type: name the type too"
            ));
        }
    }
    faults
}

#[test]
fn no_answer_holds_a_new_sentence() {
    let (_dir, app) = crate::test_app();
    let texts: Vec<&str> = TEXTS
        .iter()
        .flat_map(|(_, names)| *names)
        .copied()
        .collect();
    let Breaks {
        sentences,
        constants,
    } = breaks();
    let breaks = sentences.union(&constants).cloned().collect();
    let faults = faults(&texts_of(answers(&app.registry)), &texts, ERRORS, &breaks);
    assert!(
        faults.is_empty(),
        "docs/engineering-principles.md, E17: {faults:#?}"
    );
}
