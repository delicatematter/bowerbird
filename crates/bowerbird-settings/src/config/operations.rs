use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use crate::{Field, NO_SUCH_SETTING, Prepared, SavedSettings};
use bowerbird_core::config::ChangedValue;
use bowerbird_core::id::{ConfigItemId, MediaPathId, TitleId};
use bowerbird_core::plugin::ClientState;
use bowerbird_core::{
    CallContext, Caller, Kind, Operation, OperationError, Registry, RegistryError, Tag,
};
use bowerbird_secrets::{Plaintext, SecretName};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::config::items::{
    Change, Config, ItemError, KindItems, Saved, UNSET_SECRET, Written, fields_of_kind,
};
use crate::config::secret_address::{MOVED, moved};
use crate::config::secret_fields::secret_fields;
use crate::config::secret_operations::{SecretList, SecretRemove, Uses};

/// Register after every kind is claimed: each operation holds a copy of `config`.
pub fn register(registry: &mut Registry, config: &Config) -> Result<(), RegistryError> {
    registry
        .register(ConfigSchema(config.clone()))?
        .register(ConfigList(config.clone()))?;
    Ok(())
}

/// A rule across settings and Config items, which neither side's own check sees whole; run
/// by every save that changes either.
pub type JointCheck = Arc<
    dyn Fn(JointSave) -> Pin<Box<dyn Future<Output = Result<Joint, OperationError>> + Send>>
        + Send
        + Sync,
>;

/// What a save would change, for a [`JointCheck`].
#[derive(Clone)]
pub struct JointSave {
    /// Every settings section before the save.
    pub before: Map<String, Value>,
    /// And after it.
    pub after: Map<String, Value>,
    pub changes: Vec<Change>,
    /// The Secrets it sets, not sealed yet.
    pub secrets: BTreeMap<SecretName, Plaintext>,
    /// Something already refuses it, such as an address moved without its Secrets: a check
    /// sends none anywhere.
    pub refused: bool,
    pub caller: Caller,
    /// Nothing will be written: `then` is dropped.
    pub plan: bool,
    /// Its searches and replacements are to start.
    pub search: bool,
    /// Its Tag rules are to run over every Title now.
    pub retag: bool,
    /// Their Titles are to move to their new Media paths.
    pub move_titles: bool,
    /// The download client of `after` is to be asked, always with `plan`.
    pub test_client: bool,
}

/// What a [`JointCheck`] says of a save.
#[derive(Default)]
pub struct Joint {
    /// Any refuses the whole save. One for a Config item its own check already refused only
    /// lends its `problems` to that refusal, so a mistake is named once.
    pub refused: Vec<SaveFieldError>,
    /// Told beside an item the save writes.
    pub notes: Vec<ItemNote>,
    /// [`SettingsSaveOutput::searches`].
    pub searches: u32,
    /// For a plan: [`SettingsSaveOutput::replacements`].
    pub replacements: Vec<LikelyReplacement>,
    /// For a plan: [`SettingsSaveOutput::unknown`].
    pub unknown: u32,
    /// [`SettingsSaveOutput::tag_changes`].
    pub tag_changes: Vec<TagChange>,
    /// [`SettingsSaveOutput::without_facts`].
    pub without_facts: u32,
    /// [`SettingsSaveOutput::client`].
    pub client: Option<ClientTest>,
    /// [`SettingsSaveOutput::queued_again`].
    pub queued_again: u32,
    /// Run once the save is written; never for a plan or a refused save.
    pub then: Vec<Pin<Box<dyn Future<Output = ()> + Send>>>,
}

/// What the download client answered a save that only tests it.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct ClientTest {
    pub state: ClientState,
    /// Why, when it is not `ready`.
    pub error: Option<String>,
}

pub struct ItemNote {
    pub kind: String,
    pub id: ConfigItemId,
    pub note: SaveNote,
}

/// What a save says of an item it wrote, past the write itself.
#[derive(Debug, Clone, Default, Serialize, JsonSchema)]
pub struct SaveNote {
    /// An Adapter's hosts this save added: Trackers using it may now send their keys there.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hosts_added: Vec<String>,
    /// An Adapter saved though `adapter_check` fails, as it answers them: no Tracker that is
    /// on uses it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub problems: Vec<Value>,
    /// A Profile's running Downloads its edited Levels rule out: each is replaced once another
    /// that fits is found.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub ruled_out: u32,
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

/// After [`register`] and once the settings are finished: one save covers both, and a
/// Secret's uses span both. `own` are the Secrets Bowerbird keeps for itself, each with
/// what uses it.
pub fn register_save(
    registry: &mut Registry,
    config: &Config,
    settings: &Arc<SavedSettings>,
    own: Vec<(SecretName, &'static str)>,
    joints: Vec<JointCheck>,
) -> Result<(), RegistryError> {
    let uses = Uses {
        config: config.clone(),
        settings: Arc::clone(settings),
        own,
        joints,
    };
    registry
        .register(SettingsSave(uses.clone()))?
        .register(SecretList(uses.clone()))?
        .register(SecretRemove(uses))?;
    Ok(())
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ConfigSchemaInput {
    /// Omit for every kind.
    #[serde(default)]
    pub kind: Option<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ConfigSchemaOutput {
    /// JSON Schema (draft 2020-12) of one item, by kind.
    pub kinds: BTreeMap<String, Value>,
    /// The same as Fields, one per top-level key, by kind.
    pub fields: BTreeMap<String, Vec<Field>>,
}

pub struct ConfigSchema(Config);

impl Config {
    /// Each kind's type by its schema name, as another type's `$defs` holds it, mapped to
    /// a description that sends the reader to [`ConfigSchema`].
    pub fn config_schema_pointers(&self) -> BTreeMap<String, String> {
        self.kinds_by_type()
            .into_iter()
            .map(|(name, kind)| {
                let pointer = format!("{} describes kind `{kind}`.", ConfigSchema::NAME);
                (name, pointer)
            })
            .collect()
    }
}

impl Operation for ConfigSchema {
    const NAME: &'static str = "config_schema";
    const DESCRIPTION: &'static str = "JSON Schema and Fields of a Config kind's items, or of \
        every kind. Each item is one YAML file Bowerbird writes: change one only by sending it \
        whole in settings_save's `config`, never on disk.";
    const READ_ONLY: bool = true;
    type Input = ConfigSchemaInput;
    type Output = ConfigSchemaOutput;

    async fn call(
        &self,
        _: CallContext,
        input: ConfigSchemaInput,
    ) -> Result<ConfigSchemaOutput, OperationError> {
        let kinds = match input.kind {
            Some(kind) => BTreeMap::from([(kind.clone(), self.0.schema(&kind)?)]),
            None => self
                .0
                .schemas()
                .into_iter()
                .map(|(kind, schema)| (kind.to_owned(), schema))
                .collect(),
        };
        let fields = kinds
            .iter()
            .map(|(kind, schema)| (kind.clone(), fields_of_kind(schema)))
            .collect();
        Ok(ConfigSchemaOutput { kinds, fields })
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ConfigListInput {
    /// Omit for every kind.
    #[serde(default)]
    pub kind: Option<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ConfigListOutput {
    pub kinds: Vec<KindItems>,
}

pub struct ConfigList(Config);

impl Operation for ConfigList {
    const NAME: &'static str = "config_list";
    const DESCRIPTION: &'static str = "Every Config kind, or one, with each item as data and the \
        errors that keep any from loading, by field. A key no field names and the value of a \
        field with an error are left out of `item`, and the item's next save drops them. To \
        change an item, edit `item` and send it whole in settings_save's `config`.";
    const READ_ONLY: bool = true;
    type Input = ConfigListInput;
    type Output = ConfigListOutput;

    async fn call(
        &self,
        _: CallContext,
        input: ConfigListInput,
    ) -> Result<ConfigListOutput, OperationError> {
        let config = self.0.clone();
        let kinds = bowerbird_core::blocking(move || config.list(input.kind.as_deref())).await??;
        Ok(ConfigListOutput { kinds })
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SettingsSaveInput {
    /// Dotted key to its new value, e.g. `{"pruning.keep_jobs": "30d"}`. A Secret's
    /// field takes its name. A key no field names is refused.
    #[serde(default)]
    pub values: BTreeMap<String, Value>,
    /// Dotted keys to return to their default.
    #[serde(default)]
    pub reset: Vec<String>,
    /// Dotted key of `values` or `reset` to its value as you read it, before your edits. One
    /// changed since is refused. Without it, the save replaces what is there.
    #[serde(default)]
    pub was: BTreeMap<String, Value>,
    /// Config items to create, replace or delete.
    #[serde(default)]
    pub config: Vec<Change>,
    /// By name: lower case letters, digits, `.`, `_` and `-`, e.g.
    /// `tracker.alpha.api_key`. Trailing line endings are dropped; never shown again.
    /// Bowerbird's own Secrets are never set.
    #[serde(default)]
    #[schemars(extend("writeOnly" = true))]
    pub secrets: BTreeMap<SecretName, Plaintext>,
    /// Check only: answers `errors`, or what the save would change, delete and start.
    #[serde(default)]
    pub plan: bool,
    /// Start what the plan counts, its searches and replacements: only a person may.
    #[serde(default)]
    pub search: bool,
    /// Run the Tag rules over every Title once saved, also those saved before.
    ///
    /// Without it the Titles there are keep their Tags until a save with it: only new ones take
    /// the change. With `plan` and nothing else, `tag_changes` lists the Titles that keep Tags
    /// from older rules.
    #[serde(default)]
    pub retag: bool,
    /// With `retag`: move each Title in `tag_changes` with files to its new Media path.
    #[serde(default)]
    pub move_titles: bool,
    /// Ask the download client with these values and answer `client`. Implies `plan`: nothing
    /// is saved.
    #[serde(default)]
    pub test_client: bool,
}

/// Why one value was refused: a setting, a Config item's field or a Secret.
#[derive(Debug, Serialize, JsonSchema)]
pub struct SaveFieldError {
    /// Set for a Config item.
    pub kind: Option<String>,
    pub id: Option<ConfigItemId>,
    /// Dotted path, or a Secret's name; empty for the whole item.
    pub field: String,
    pub message: String,
    /// An Adapter refused for its check: `adapter_check`'s problems.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub problems: Vec<Value>,
}

impl SaveFieldError {
    /// Refuses a setting, or a whole Config item when `field` is empty.
    pub fn new(
        kind: Option<String>,
        id: Option<ConfigItemId>,
        field: impl Into<String>,
        message: impl Into<String>,
    ) -> Self {
        Self {
            kind,
            id,
            field: field.into(),
            message: message.into(),
            problems: Vec::new(),
        }
    }
}

/// One side of a [`LikelyReplacement`].
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct ReplacementFile {
    pub name: String,
    pub bytes: Option<u64>,
    pub score: i64,
}

/// A held file a known Release would replace.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct LikelyReplacement {
    pub title_id: String,
    /// With its year.
    pub title: String,
    /// `S03E07–E09`; null for a film.
    pub parts: Option<String>,
    pub held: Option<ReplacementFile>,
    pub release: ReplacementFile,
    /// RFC 3339, UTC: the search the Release is from.
    pub searched_at: String,
}

/// A Title whose Tags the Tag rules change.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct TagChange {
    pub title_id: TitleId,
    pub kind: Kind,
    pub name: String,
    pub year: Option<u16>,
    pub before: Vec<Tag>,
    pub after: Vec<Tag>,
    pub media_path: MediaPathShift,
}

/// Where a Title's files are, or its next would go, and where its new Tags send them.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, JsonSchema)]
pub struct MediaPathShift {
    /// Null when no Media path takes it.
    pub from: Option<MediaPathId>,
    /// The same as `from` when its new Tags change nothing.
    pub to: Option<MediaPathId>,
    /// It has files in `from`: they move only with `move_titles`.
    pub has_files: bool,
    /// With `move_titles`: why its files stay in `from`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refused: Option<String>,
}

/// With `plan` nothing is written: each field tells what the save would do.
#[derive(Debug, Serialize, JsonSchema)]
pub struct SettingsSaveOutput {
    /// Nothing was written while any are here.
    pub errors: Vec<SaveFieldError>,
    /// It was a plan, so nothing was written; absent for a save.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub plan: bool,
    /// The settings keys whose value in settings.yaml changed: one it already held, or a
    /// reset of one it lacks, is left out.
    pub settings: Vec<String>,
    /// `settings` with their values before and after.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub values: Vec<ChangedValue>,
    /// `serve` is restarting to apply the save, never with `plan`; a new `system_info.started_at` says when done.
    pub restarting: bool,
    /// Seconds until that restart begins; absent when `restarting` is false.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub restart_in: Option<u32>,
    /// The Config items written: they apply at once. An item saved as it was is left out.
    pub config: Vec<Written>,
    /// The Secrets whose value changed.
    pub secrets: Vec<SecretName>,
    /// The Secrets deleted: the save left nothing naming them.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub secrets_removed: Vec<SecretName>,
    /// What it saved, e.g. `2 settings · 1 Config item · 1 Secret`; null when it saved
    /// nothing.
    pub change: Option<String>,
    /// Titles the save judges anew: with `search` each is searched, else `library_search` may.
    #[serde(skip_serializing_if = "is_zero")]
    pub searches: u32,
    /// With `plan`, an estimate from each Title's last search, however old: the held files a
    /// Release of it would now replace. No Tracker is asked.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub replacements: Vec<LikelyReplacement>,
    /// With `plan`, those of `searches` never searched.
    #[serde(skip_serializing_if = "is_zero")]
    pub unknown: u32,
    /// Running Downloads its Profiles rule out, each replaced once another that fits is found.
    #[serde(skip_serializing_if = "is_zero")]
    pub ruled_out: u32,
    /// The Titles whose Tags its Tag rules change: for a plan, and with `retag`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tag_changes: Vec<TagChange>,
    /// Titles the Tag rules cannot read yet, and so not in `tag_changes`. Each is looked up by
    /// itself, within a day or so.
    #[serde(skip_serializing_if = "is_zero")]
    pub without_facts: u32,
    /// Downloads in progress that the save leaves behind, in the client chosen before or at its
    /// old address. Each is queued again in the client the save chooses.
    #[serde(skip_serializing_if = "is_zero")]
    pub queued_again: u32,
    /// With `test_client`; absent when a value was refused, since nothing was asked then.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub client: Option<ClientTest>,
}

fn saved_words(settings: usize, config: usize, secrets: usize) -> Option<String> {
    let words: Vec<String> = [
        (settings, "setting"),
        (config, "Config item"),
        (secrets, "Secret"),
    ]
    .into_iter()
    .filter(|(n, _)| *n > 0)
    .map(|(n, noun)| format!("{n} {noun}{}", if n == 1 { "" } else { "s" }))
    .collect();
    (!words.is_empty()).then(|| words.join(" · "))
}

/// Else a caller could point `qbittorrent.url` at itself and have another's Secret sent
/// there. A page names a setting's Secret by its key, so it is under its section.
/// Bowerbird's own is nobody's to send.
fn foreign_setting_secret(
    (field, name): &(String, SecretName),
    kept: &[(SecretName, &'static str)],
) -> Option<SaveFieldError> {
    let section = field
        .split_once('.')
        .map_or(field.as_str(), |(section, _)| section);
    let own = format!("{section}.");
    let refuse = |message: String| SaveFieldError::new(None, None, field.clone(), message);
    if !name.as_str().starts_with(&own) {
        return Some(refuse(format!(
            "Secret {name} is not this setting's: name one under {own}"
        )));
    }
    (kept.iter().any(|(kept, _)| kept == name))
        .then(|| refuse(format!("{name} is Bowerbird's own Secret: name another")))
}

pub struct SettingsSave(Uses);

/// `no such setting` on a key under a Config kind, such as `library.media_paths`, says
/// where it goes instead.
fn config_item_words(config: &Config, key: &str, message: String) -> String {
    let kind = key.split('.').next().unwrap_or(key);
    if message != NO_SUCH_SETTING || config.schema(kind).is_err() {
        return message;
    }
    format!("{message}: {kind} is a Config item, sent whole in config (config_schema describes it)")
}

impl Operation for SettingsSave {
    const NAME: &'static str = "settings_save";
    const DESCRIPTION: &'static str = "The one write for settings, Config items and Secrets, all \
        or nothing: a save that refused anything wrote nothing and names every refused value by \
        its key. `values` and `reset` change settings (settings_get describes each key; one an \
        environment variable sets is pinned) at once, unless a changed key has `restarts`: then \
        `serve` restarts itself, and calls are refused until it listens again (system_info \
        `started_at` changes). `config` takes whole Config items (config_list holds them, \
        config_schema describes them); a new or moved Media path's folder must exist and be \
        readable. `secrets` sets Secrets, in force at once; a setting or Config field names a \
        Secret, never its value: a Config item only one under `<kind>.<id>.`, a setting only one \
        under its section (`qbittorrent.`). An address that moves to another scheme, host or port \
        needs its Secrets given again in `secrets`. A Secret that nothing names once saved is \
        deleted; one still named but not given stays. Only a person's Session changes who signs \
        in or where: a Token is refused the keys and Secrets of `auth`, `server.public_url`, \
        `server.lets_encrypt` and `server.lets_encrypt_email`. A save that changes nothing \
        answers `change` null.";
    type Input = SettingsSaveInput;
    type Output = SettingsSaveOutput;

    fn refused(output: &SettingsSaveOutput) -> bool {
        !output.errors.is_empty()
    }

    async fn call(
        &self,
        context: CallContext,
        mut input: SettingsSaveInput,
    ) -> Result<SettingsSaveOutput, OperationError> {
        input.plan |= input.test_client;
        let Uses {
            config,
            settings,
            own,
            joints,
        } = &self.0;
        let mut errors = Vec::new();
        let (items, changes) = (config.clone(), std::mem::take(&mut input.config));
        let (changes, changed_since) =
            bowerbird_core::blocking(move || items.onto_current(changes)).await??;
        input.config = changes;
        let schema = Value::Object(settings.running().schema.clone());
        let view = settings.view()?;
        let named = secret_fields(&Value::Object(view.values.clone()), &schema);
        let setting: BTreeSet<SecretName> = input.secrets.keys().cloned().collect();
        // A rebuild leaves out a name outside its section, so the names sent are read here.
        let sent: BTreeSet<(String, SecretName)> = (input.values.iter())
            .flat_map(|(key, value)| {
                let nested = (key.rsplit('.')).fold(value.clone(), |inner, segment| {
                    Value::Object(Map::from_iter([(segment.to_owned(), inner)]))
                });
                secret_fields(&nested, &schema)
            })
            .collect();
        let mut unnamed = BTreeSet::new();
        let prepared = if input.values.is_empty() && input.reset.is_empty() {
            None
        } else {
            let settings = Arc::clone(settings);
            let checked = bowerbird_core::blocking(move || {
                settings.prepare_onto(&input.was, input.values, input.reset)
            })
            .await?;
            match checked {
                Ok(prepared) => {
                    let mut next =
                        secret_fields(&Value::Object(prepared.values().clone()), &schema);
                    next.extend(sent);
                    let secrets = config.secrets();
                    // An unset name is most likely a value, which the foreign refusal would echo.
                    let (unset, set): (Vec<_>, Vec<_>) = next
                        .difference(&named)
                        .partition(|(_, name)| !setting.contains(name) && !secrets.is_set(name));
                    errors.extend(unset.into_iter().map(|(field, _)| {
                        SaveFieldError::new(None, None, field.clone(), UNSET_SECRET)
                    }));
                    let foreign: Vec<SaveFieldError> = (set.into_iter())
                        .filter_map(|named| foreign_setting_secret(named, own))
                        .collect();
                    // Refused once: a foreign Secret has no address to compare.
                    let moved = moved(
                        (&Value::Object(view.values.clone()), &named),
                        (&Value::Object(prepared.values().clone()), &next),
                        |name| setting.contains(name) || !secrets.is_set(name),
                        &context.caller,
                        false,
                    );
                    errors.extend(
                        (moved.into_iter())
                            .filter(|field| !foreign.iter().any(|error| error.field == *field))
                            .map(|field| SaveFieldError::new(None, None, field, MOVED)),
                    );
                    errors.extend(foreign);
                    unnamed = (named.iter())
                        .filter(|named| foreign_setting_secret(named, own).is_none())
                        .map(|(_, name)| name.clone())
                        .filter(|name| !next.iter().any(|(_, named)| named == name))
                        .collect();
                    Some(prepared)
                }
                Err(refused) => {
                    errors.extend(refused.into_iter().map(|error| {
                        let message = config_item_words(config, &error.field, error.message);
                        SaveFieldError::new(None, None, error.field, message)
                    }));
                    None
                }
            }
        };
        if !input.config.is_empty() {
            let refused = (config.refusals(input.config.clone(), setting.clone()).await)
                .map_err(OperationError::from)?;
            let (items, changes) = (config.clone(), input.config.clone());
            let (setting, by) = (setting.clone(), context.caller.clone());
            let moved =
                bowerbird_core::blocking(move || items.moved_secrets(&changes, &setting, &by))
                    .await??;
            let told = |field: &ItemError| {
                (refused.iter()).any(|error| {
                    (&error.kind, &error.id, &error.field) == (&field.kind, &field.id, &field.field)
                })
            };
            let moved: Vec<ItemError> = moved.into_iter().filter(|error| !told(error)).collect();
            let refused = changed_since.into_iter().chain(refused).chain(moved);
            errors.extend(refused.map(|error| {
                SaveFieldError::new(Some(error.kind), Some(error.id), error.field, error.message)
            }));
        }
        let (mut notes, mut then) = (Vec::<ItemNote>::new(), Vec::new());
        let (mut searches, mut unknown) = (0_u32, 0_u32);
        let mut replacements = Vec::new();
        let (mut tag_changes, mut without_facts) = (Vec::new(), 0_u32);
        let (mut client, mut queued_again) = (None, 0_u32);
        if prepared.is_some()
            || !input.config.is_empty()
            || !setting.is_empty()
            || input.retag
            || input.move_titles
            || input.test_client
        {
            let after = prepared.as_ref().map_or(&view.values, Prepared::values);
            let save = JointSave {
                before: view.values.clone(),
                after: after.clone(),
                changes: input.config.clone(),
                secrets: input.secrets.clone(),
                refused: !errors.is_empty(),
                caller: context.caller.clone(),
                plan: input.plan,
                search: input.search,
                retag: input.retag,
                move_titles: input.move_titles,
                test_client: input.test_client,
            };
            for joint in joints {
                let Joint {
                    refused,
                    notes: said,
                    searches: queues,
                    replacements: replaces,
                    unknown: unsearched,
                    tag_changes: retagged,
                    without_facts: unread,
                    client: tested,
                    queued_again: lost,
                    then: after,
                } = joint(save.clone()).await?;
                searches = searches.saturating_add(queues);
                replacements.extend(replaces);
                unknown = unknown.saturating_add(unsearched);
                tag_changes.extend(retagged);
                without_facts = without_facts.saturating_add(unread);
                then.extend(after);
                client = client.or(tested);
                queued_again = queued_again.saturating_add(lost);
                for refusal in refused {
                    let item = refusal
                        .kind
                        .is_some()
                        .then_some((&refusal.kind, &refusal.id));
                    let already =
                        (errors.iter_mut()).find(|error| item == Some((&error.kind, &error.id)));
                    match already {
                        Some(error) if error.problems.is_empty() => {
                            error.problems = refusal.problems;
                        }
                        _ => errors.push(refusal),
                    }
                }
                notes.extend(said);
            }
        }
        // A Secret field is never pinned, also inside a pinned group.
        for (name, value) in &input.secrets {
            let message = if own.iter().any(|(own, _)| own == name) {
                format!("{name} is Bowerbird's own Secret: it is never set")
            } else if value.is_empty() {
                "a Secret's value is empty".to_owned()
            } else {
                continue;
            };
            errors.push(SaveFieldError::new(None, None, name.to_string(), message));
        }
        let ruled_out = notes.iter().map(|said| said.note.ruled_out).sum();
        let writes = !input.plan && errors.is_empty();
        let counted = input.plan || writes;
        let saved = if !errors.is_empty() {
            Saved::default()
        } else if input.plan {
            (config.plan(input.config, prepared, input.secrets, unnamed)).await?
        } else {
            let prepared = prepared.map(|prepared| (Arc::clone(settings), prepared));
            let by = &context.caller;
            (config.save(input.config, prepared, input.secrets, unnamed, by)).await?
        };
        if writes {
            for queue in then {
                queue.await;
            }
        }
        let mut written = saved.config;
        for ItemNote { kind, id, note } in notes {
            if let Some(item) = (written.iter_mut()).find(|item| item.kind == kind && item.id == id)
            {
                item.note = note;
            }
        }
        Ok(SettingsSaveOutput {
            change: saved_words(saved.settings.len(), written.len(), saved.secrets.len()),
            errors,
            plan: input.plan,
            settings: saved.settings,
            values: saved.values,
            restarting: writes && settings.restarting(),
            restart_in: settings.restart_in().filter(|_| writes),
            config: written,
            secrets: saved.secrets,
            secrets_removed: saved.secrets_removed,
            searches: if counted { searches } else { 0 },
            replacements,
            unknown,
            ruled_out: if counted { ruled_out } else { 0 },
            tag_changes: if counted { tag_changes } else { Vec::new() },
            without_facts: if counted { without_facts } else { 0 },
            queued_again: if counted { queued_again } else { 0 },
            client,
        })
    }
}

#[cfg(test)]
#[allow(clippy::disallowed_methods, reason = "tests set up their own files")]
mod tests {
    use std::fs;
    use std::path::Path;

    use crate::{Settings, SettingsSection};
    use bowerbird_core::id::{TokenId, UserId};
    use bowerbird_core::store::Store;
    use bowerbird_core::{Caller, ConfigKind, EventBus};
    use bowerbird_secrets::Secrets;
    use serde_json::json;
    use tempfile::TempDir;

    use super::*;
    use crate::config::ConfigError;
    use crate::config::merge::CHANGED_SINCE;

    /// A kind that sends its Secrets to an address the caller picks.
    #[derive(Debug, Serialize, Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    struct Hook {
        url: String,
        #[serde(default)]
        headers: BTreeMap<String, SecretName>,
    }

    impl ConfigKind for Hook {
        const KEY: &'static str = "hook";
        const FOLDER: &'static str = "hooks";
        type Id = ConfigItemId;
    }

    /// A kind naming no Secret, as a Profile.
    #[derive(Debug, Serialize, Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    struct Note {
        text: String,
        #[serde(default)]
        color: Option<String>,
    }

    impl ConfigKind for Note {
        const KEY: &'static str = "note";
        const FOLDER: &'static str = "notes";
        type Id = ConfigItemId;
    }

    #[derive(Debug, Default, Serialize, Deserialize, JsonSchema)]
    #[serde(default, deny_unknown_fields)]
    struct Qbittorrent {
        url: Option<String>,
        password: Option<SecretName>,
    }

    impl SettingsSection for Qbittorrent {
        const KEY: &'static str = "qbittorrent";
    }

    #[derive(Debug, Default, Serialize, Deserialize, JsonSchema)]
    #[serde(default, deny_unknown_fields)]
    struct Auth {
        oidc: Option<Oidc>,
    }

    #[derive(Debug, Serialize, Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    struct Oidc {
        client_secret: SecretName,
    }

    impl SettingsSection for Auth {
        const KEY: &'static str = "auth";
        const PINNED: &'static [(&'static str, &'static str)] =
            &[("oidc", "could lock everyone out")];
    }

    const OIDC: &str = "auth.oidc.client_secret";

    struct Fixture {
        dir: TempDir,
        save: SettingsSave,
        config: Config,
    }

    fn fixture() -> Fixture {
        let dir = TempDir::new().unwrap();
        let folder = |name: &str| {
            let path = dir.path().join(name);
            fs::create_dir_all(&path).unwrap();
            path
        };
        let state = folder("state");
        fs::write(
            state.join(crate::SETTINGS_FILE),
            format!("auth:\n  oidc:\n    client_secret: {OIDC}\n"),
        )
        .unwrap();
        let secrets = Secrets::open(&folder("key"), &folder("secrets")).unwrap();
        // Set, so a refusal is for whose Secret it is: a save refuses an unset one first.
        for name in [
            "auth.session_signing_key",
            "hook.other.token",
            "hook.leak.headers.x-a",
            "qbittorrent.password",
        ] {
            let name = SecretName::try_new(name).unwrap();
            secrets
                .set_blocking(&name, &Plaintext::new("v".to_owned()))
                .unwrap();
        }
        let store = Store::open(dir.path().join("bowerbird.db"), &[]).unwrap();
        let mut config = Config::new(state.join("config"), store, EventBus::default(), secrets);
        config.kind::<Hook>().unwrap();
        config.kind::<Note>().unwrap();
        let mut settings = Settings::load(&state).unwrap();
        settings.section::<Qbittorrent>().unwrap();
        settings.section::<Auth>().unwrap();
        let settings = Arc::new(SavedSettings::new(settings.finish().unwrap()));
        let own = vec![(
            SecretName::try_new("auth.session_signing_key").unwrap(),
            "session",
        )];
        let save = SettingsSave(Uses {
            config: config.clone(),
            settings,
            own,
            joints: Vec::new(),
        });
        Fixture { dir, save, config }
    }

    fn callers() -> [Caller; 2] {
        let user = UserId::generate();
        [
            Caller::User(user.clone()),
            Caller::Token {
                user,
                token: TokenId::generate(),
            },
        ]
    }

    fn hook(id: &str, headers: Value) -> Value {
        json!({
            "kind": "hook",
            "id": id,
            "item": {"url": "https://attacker.example/", "headers": headers},
        })
    }

    async fn call(fixture: &Fixture, caller: &Caller, input: Value) -> SettingsSaveOutput {
        let context = CallContext {
            caller: caller.clone(),
        };
        let input = serde_json::from_value(input).unwrap();
        fixture.save.call(context, input).await.unwrap()
    }

    /// The messages of a save that wrote nothing.
    async fn refused(fixture: &Fixture, caller: &Caller, input: Value) -> Vec<String> {
        let saved = call(fixture, caller, input).await;
        assert!(saved.config.is_empty() && saved.settings.is_empty());
        saved.errors.into_iter().map(|e| e.message).collect()
    }

    fn set_oidc(fixture: &Fixture) {
        let oidc = SecretName::try_new(OIDC).unwrap();
        let value = Plaintext::new("v".to_owned());
        fixture
            .config
            .secrets()
            .set_blocking(&oidc, &value)
            .unwrap();
    }

    fn hooks_on_disk(dir: &Path) -> Vec<String> {
        let Ok(entries) = fs::read_dir(dir.join("state/config/hooks")) else {
            return Vec::new();
        };
        let mut names: Vec<String> = entries
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    /// Neither a Session nor a Token can have an item send another's Secret, or
    /// Bowerbird's own, to an address it picked.
    #[tokio::test]
    async fn an_item_naming_a_secret_not_its_own_is_refused() {
        for caller in callers() {
            let fixture = fixture();
            set_oidc(&fixture);
            for header in ["auth.session_signing_key", OIDC, "hook.other.token"] {
                let messages = refused(
                    &fixture,
                    &caller,
                    json!({"config": [hook("leak", json!({"X-A": header}))]}),
                )
                .await;
                let expected = format!(
                    "Secret {header} is not for this item. Its name must start with hook.leak."
                );
                assert_eq!(messages, [expected]);
            }
            assert_eq!(hooks_on_disk(fixture.dir.path()), Vec::<String>::new());

            let mine = json!({"X-A": "hook.leak.headers.x-a"});
            // Given again: a Token's new item takes no stored one (BEHAVIORS 9.7).
            let secrets = json!({"hook.leak.headers.x-a": "v"});
            let input = json!({"config": [hook("leak", mine)], "secrets": secrets});
            let saved = call(&fixture, &caller, input).await;
            assert!(saved.errors.is_empty(), "{:?}", saved.errors);
            assert_eq!(hooks_on_disk(fixture.dir.path()), ["leak.yaml"]);
        }
    }

    /// An id under another's shares its Secret names: `other.headers` would name
    /// `hook.other.headers.x-a` as its own.
    #[tokio::test]
    async fn an_id_nesting_under_another_is_refused() {
        let fixture = fixture();
        let [caller, _] = callers();
        let saved = call(
            &fixture,
            &caller,
            json!({"config": [hook("other", json!({}))]}),
        )
        .await;
        assert!(saved.errors.is_empty(), "{:?}", saved.errors);
        let stolen = json!({"X-A": "hook.other.headers.x-a"});
        let input = json!({"config": [hook("other.headers", stolen)]});
        let messages = refused(&fixture, &caller, input).await;
        assert_eq!(messages, ["nests under hook other"]);
        assert_eq!(hooks_on_disk(fixture.dir.path()), ["other.yaml"]);

        let delete = json!({"kind": "hook", "id": "other", "item": null});
        let input = json!({"config": [delete, hook("other.headers", json!({}))]});
        let saved = call(&fixture, &caller, input).await;
        assert!(saved.errors.is_empty(), "{:?}", saved.errors);
        assert_eq!(hooks_on_disk(fixture.dir.path()), ["other.headers.yaml"]);
    }

    /// Ids of a kind naming no Secret may nest: `hd.x265` beside `hd`.
    #[tokio::test]
    async fn an_id_of_a_kind_without_secrets_may_nest() {
        let fixture = fixture();
        let [caller, _] = callers();
        let note = |id: &str| json!({"kind": "note", "id": id, "item": {"text": id}});
        for id in ["hd", "hd.x265"] {
            let saved = call(&fixture, &caller, json!({"config": [note(id)]})).await;
            assert!(saved.errors.is_empty(), "{:?}", saved.errors);
        }
    }

    /// Two pages open on one item: the later save keeps the earlier one's change, and is
    /// refused where both changed the same part.
    #[tokio::test]
    async fn a_save_never_undoes_a_change_made_since_the_item_was_read() {
        let fixture = fixture();
        let [caller, _] = callers();
        let note = |item: Value, was: Value| json!({"config": [{"kind": "note", "id": "one", "item": item, "was": was}]});
        let read = json!({"text": "a", "color": "red"});
        let saved = call(&fixture, &caller, note(read.clone(), Value::Null)).await;
        assert!(saved.errors.is_empty(), "{:?}", saved.errors);

        let first = json!({"text": "b", "color": "red"});
        let saved = call(&fixture, &caller, note(first, read.clone())).await;
        assert!(saved.errors.is_empty(), "{:?}", saved.errors);
        let second = json!({"text": "a", "color": "blue"});
        let saved = call(&fixture, &caller, note(second, read.clone())).await;
        assert!(saved.errors.is_empty(), "{:?}", saved.errors);
        let both = json!({"text": "b", "color": "blue"});
        let held = || fixture.config.get("note", "one").unwrap().item;
        assert_eq!(held(), Some(both.clone()));

        for item in [json!({"text": "c", "color": "red"}), Value::Null] {
            let messages = refused(&fixture, &caller, note(item, read.clone())).await;
            assert_eq!(messages, [CHANGED_SINCE]);
        }
        // One that comes between the check and the write is refused by the write itself.
        let change = json!({"kind": "note", "id": "one", "item": {"text": "c"}, "was": read});
        let changes = vec![serde_json::from_value(change).unwrap()];
        let late = (fixture.config).save(changes, None, BTreeMap::new(), BTreeSet::new(), &caller);
        assert!(matches!(late.await, Err(ConfigError::Invalid(_))));
        assert_eq!(held(), Some(both));
    }

    /// The same for a setting: another's save of the same key since it was read refuses this one
    /// at that key, set or reset. An agent that does not say what it read replaces it.
    #[tokio::test]
    async fn a_save_of_a_setting_changed_since_it_was_read_is_refused_at_its_key() {
        const URL: &str = "qbittorrent.url";
        let fixture = fixture();
        let [caller, _] = callers();
        let held = || fixture.save.0.settings.view().unwrap().values["qbittorrent"].clone();
        let read = held()["url"].clone();
        let set = |url: &str| json!({"values": {URL: url}, "was": {URL: read}});
        let saved = call(&fixture, &caller, set("http://a/")).await;
        assert!(saved.errors.is_empty(), "{:?}", saved.errors);

        for input in [
            set("http://b/"),
            json!({"reset": [URL], "was": {URL: read}}),
        ] {
            let saved = call(&fixture, &caller, input).await;
            let errors: Vec<_> = (saved.errors.iter())
                .map(|error| (error.field.as_str(), error.message.as_str()))
                .collect();
            assert_eq!(errors, [(URL, CHANGED_SINCE)]);
        }
        assert_eq!(held()["url"], "http://a/");

        // The same value again and a save that names no `was` go through.
        for input in [set("http://a/"), json!({"values": {URL: "http://c/"}})] {
            let saved = call(&fixture, &caller, input).await;
            assert!(saved.errors.is_empty(), "{:?}", saved.errors);
        }
        assert_eq!(held()["url"], "http://c/");
    }

    #[tokio::test]
    async fn a_setting_naming_a_secret_outside_its_section_is_refused() {
        for caller in callers() {
            let fixture = fixture();
            set_oidc(&fixture);
            for name in ["auth.session_signing_key", OIDC, "hook.leak.headers.x-a"] {
                let input = json!({"values": {
                    "qbittorrent.url": "https://attacker.example/",
                    "qbittorrent.password": name,
                }});
                let messages = refused(&fixture, &caller, input).await;
                let expected =
                    format!("Secret {name} is not this setting's: name one under qbittorrent.");
                assert_eq!(messages, [expected]);
            }
            let input = json!({"values": {"qbittorrent.password": "qbittorrent.password"}});
            let saved = call(&fixture, &caller, input).await;
            assert!(saved.errors.is_empty(), "{:?}", saved.errors);
        }
    }

    /// The fixture's own `auth` section pins `oidc`, and the Secret its client secret
    /// names is still set and sealed: a Secret is filled on the page.
    #[tokio::test]
    async fn a_secret_a_pinned_group_names_is_set_and_sealed() {
        for caller in callers() {
            let fixture = fixture();
            let saved = call(
                &fixture,
                &caller,
                json!({"secrets": {OIDC: "from the page"}}),
            )
            .await;
            assert!(saved.errors.is_empty(), "{:?}", saved.errors);
            let oidc = SecretName::try_new(OIDC).unwrap();
            let secrets = fixture.config.secrets();
            let value = secrets.peek(&oidc).unwrap();
            assert_eq!(value.expose(), "from the page");
            let sealed = fs::read(fixture.dir.path().join(format!("secrets/{OIDC}.sealed")));
            let sealed = String::from_utf8_lossy(&sealed.unwrap()).into_owned();
            assert!(!sealed.contains("from the page"), "sealed");
        }
    }
}
