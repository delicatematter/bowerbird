use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use crate::{Field, NO_SUCH_SETTING, Prepared, SavedSettings};
use bowerbird_core::config::ChangedValue;
use bowerbird_core::id::ConfigItemId;
use bowerbird_core::plugin::{ClientLeft, ClientState};
use bowerbird_core::{
    CallContext, Caller, FieldCause, Operation, OperationError, Registry, RegistryError, TokenScope,
};
use bowerbird_secrets::{Plaintext, SecretName};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::config::given_secret::{GivenSecret, NO_KEY_THERE, SecretSource, read_given};
use crate::config::items::{
    Change, Config, ConfigError, ItemError, KindItems, Saved, UNSET_SECRET, Written, fields_of_kind,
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
    /// [`SettingsSaveOutput::missing_searches`].
    pub missing_searches: u32,
    /// For a plan: [`SettingsSaveOutput::replacements`].
    pub replacements: Vec<LikelyReplacement>,
    /// For a plan: [`SettingsSaveOutput::unknown`].
    pub unknown: u32,
    /// [`SettingsSaveOutput::client`].
    pub client: Option<ClientTest>,
    /// [`SettingsSaveOutput::left_behind`].
    pub left_behind: Vec<ClientLeft>,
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
    /// An adapter's hosts this save added: trackers using it may now send their keys there.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hosts_added: Vec<String>,
    /// An adapter saved though `adapter_check` fails, as it answers them: no tracker that is
    /// on uses it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub problems: Vec<Value>,
    /// A profile's running downloads its edited levels rule out: each is replaced once another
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
    source: SecretSource,
) -> Result<(), RegistryError> {
    let uses = Uses {
        config: config.clone(),
        settings: Arc::clone(settings),
        own,
        joints,
        source,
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
    /// The same as fields, one per top-level key, by kind.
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
    const DESCRIPTION: &'static str = "JSON Schema and fields of a config kind's items, or of \
        every kind. Change an item only by sending it whole in settings_save's `config`.";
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
    const AS_WRITTEN: bool = true;
    const DESCRIPTION: &'static str = "Every config kind, or one, with each item as data and the \
        errors that keep any from loading, by field. A key no field names and the value of a \
        field with an error are left out of `item`, and the item's next save drops them. Send \
        an edited `item` whole in settings_save's `config`.";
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
    /// Dotted key to its new value, e.g. `{"pruning.keep_jobs": "30d"}`. A secret's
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
    /// By name, e.g. `tracker.alpha.api_key`. Trailing line endings are dropped; never shown
    /// again. Bowerbird's own are never set. `{"prowlarr": 4}`, only for a person: the key of
    /// site 4 in Prowlarr.
    #[serde(default)]
    #[schemars(extend("writeOnly" = true))]
    pub secrets: BTreeMap<SecretName, GivenSecret>,
    /// Check only: answers `errors`, or what the save would change, delete and start.
    #[serde(default)]
    pub plan: bool,
    /// Start what the plan counts, its searches and replacements: only a person may.
    #[serde(default)]
    pub search: bool,
    /// Ask the download client with these values and answer `client`. Implies `plan`: nothing
    /// is saved.
    #[serde(default)]
    pub test_client: bool,
}

/// Why one value was refused: a setting, a config item's field or a secret.
#[derive(Debug, Serialize, JsonSchema)]
pub struct SaveFieldError {
    /// Set for a config item.
    pub kind: Option<String>,
    pub id: Option<ConfigItemId>,
    /// Dotted path, or a secret's name; empty for the whole item.
    pub field: String,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cause: Option<FieldCause>,
    /// An adapter refused for its check: `adapter_check`'s problems.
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
            cause: None,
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

/// A held file a known release would replace.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct LikelyReplacement {
    pub title_id: String,
    /// With its year.
    pub title: String,
    /// `S03E07–E09`; null for a film.
    pub parts: Option<String>,
    pub held: Option<ReplacementFile>,
    pub release: ReplacementFile,
    /// RFC 3339, UTC: the search the release is from.
    pub searched_at: String,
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
    /// The config items written: they apply at once. An item saved as it was is left out.
    pub config: Vec<Written>,
    /// The secrets whose value changed.
    pub secrets: Vec<SecretName>,
    /// The secrets deleted: the save left nothing naming them.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub secrets_removed: Vec<SecretName>,
    /// What it saved, e.g. `2 settings · 1 config item · 1 secret`; null when it saved
    /// nothing.
    pub change: Option<String>,
    /// Titles the save judges anew: with `search` each is searched, else `library_search` may.
    #[serde(skip_serializing_if = "is_zero")]
    pub searches: u32,
    /// Searches for what is missing that start once the feed of a tracker it saves is read for the
    /// first time, one a minute.
    #[serde(skip_serializing_if = "is_zero")]
    pub missing_searches: u32,
    /// With `plan`, an estimate from each title's last search, however old: the held files a
    /// release of it would now replace. No tracker is asked.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub replacements: Vec<LikelyReplacement>,
    /// With `plan`, those of `searches` never searched.
    #[serde(skip_serializing_if = "is_zero")]
    pub unknown: u32,
    /// Running downloads its profiles rule out, each replaced once another that fits is found.
    #[serde(skip_serializing_if = "is_zero")]
    pub ruled_out: u32,
    /// With `plan`: downloads in progress in another client than the one the save chooses, or at
    /// another address. Each is queued again in the chosen one.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub left_behind: Vec<ClientLeft>,
    /// With `test_client`; absent when a value was refused, since nothing was asked then.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub client: Option<ClientTest>,
}

fn saved_words(settings: usize, config: usize, secrets: usize) -> Option<String> {
    let words: Vec<String> = [
        (settings, "setting"),
        (config, "config item"),
        (secrets, "secret"),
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
        .then(|| refuse(format!("{name} is Bowerbird's own secret: name another")))
}

/// Refuses the field `name` is for: `<kind>.<id>.<field>`.
fn no_key_there(name: &SecretName) -> SaveFieldError {
    let place = name.as_str().split_once('.').and_then(|(kind, rest)| {
        let (id, field) = rest.rsplit_once('.')?;
        Some((kind.to_owned(), ConfigItemId::try_new(id).ok()?, field))
    });
    match place {
        Some((kind, id, field)) => SaveFieldError::new(Some(kind), Some(id), field, NO_KEY_THERE),
        None => SaveFieldError::new(None, None, name.as_str(), NO_KEY_THERE),
    }
}

pub struct SettingsSave(Uses);

/// `no such setting` on a key under a Config kind, such as `library.media_paths`, says
/// where it goes instead.
fn config_item_words(config: &Config, key: &str, message: String) -> String {
    let kind = key.split('.').next().unwrap_or(key);
    if message != NO_SUCH_SETTING || config.schema(kind).is_err() {
        return message;
    }
    format!("{message}: {kind} is a config item, sent whole in config (config_schema describes it)")
}

impl Operation for SettingsSave {
    const NAME: &'static str = "settings_save";
    const DESCRIPTION: &'static str = "The one write for settings, config items and secrets, all \
        or nothing: a refusal names every refused value by its key. `values` and `reset` change \
        settings (settings_get describes each key) at once, unless a changed key has `restarts`: \
        then `serve` restarts itself, and calls are refused until it listens again (system_info \
        `started_at` changes). `config` takes whole config items (config_list holds them, \
        config_schema describes them); a new or moved media path's folder must exist and be \
        readable. `secrets` sets secrets, in force at once; a setting or config field names a \
        secret, never its value: a config item only one under `<kind>.<id>.`, a setting only one \
        under its section (`qbittorrent.`). An address that moves to another scheme, host or \
        port needs its secrets given again. A secret nothing names once saved is deleted; one \
        named but not given stays. A changed `naming` is for new files only. Only a person's \
        session changes the keys and secrets of `auth`, `server.public_url`, \
        `server.custom_certificate`.";
    type Input = SettingsSaveInput;
    type Output = SettingsSaveOutput;

    /// `cleanup` settings and Automations that mark decide which Library files are deleted.
    async fn also_needs(
        &self,
        input: &SettingsSaveInput,
    ) -> Result<Vec<TokenScope>, OperationError> {
        let cleanup = (input.values.keys().chain(&input.reset))
            .any(|key| key.split('.').next() == Some("cleanup"));
        let deletes = cleanup || {
            let (items, changes) = (self.0.config.clone(), input.config.clone());
            bowerbird_core::blocking(move || items.deletes_files(changes)).await??
        };
        Ok(deletes.then_some(TokenScope::Delete).into_iter().collect())
    }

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
            source,
        } = &self.0;
        // One without a value counts as given below: its field is refused once, with why.
        let setting: BTreeSet<SecretName> = input.secrets.keys().cloned().collect();
        let (secrets, without) = read_given(source, &context.caller, input.secrets).await?;
        let mut errors: Vec<SaveFieldError> = without.iter().map(no_key_there).collect();
        let (items, changes) = (config.clone(), std::mem::take(&mut input.config));
        let given = setting.clone();
        let (changes, changed_since) = bowerbird_core::blocking(move || {
            let (mut changes, clashes) = items.onto_current(changes)?;
            items.take_own_secrets(&mut changes, &given);
            Ok::<_, ConfigError>((changes, clashes))
        })
        .await??;
        input.config = changes;
        let schema = Value::Object(settings.running().schema.clone());
        let view = settings.view()?;
        let named = secret_fields(&Value::Object(view.values.clone()), &schema);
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
                    errors.extend(unset.into_iter().map(|(field, _)| SaveFieldError {
                        cause: Some(FieldCause::UnsetSecret),
                        ..SaveFieldError::new(None, None, field.clone(), UNSET_SECRET)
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
            errors.extend(refused.map(|error| SaveFieldError {
                cause: error.cause,
                ..SaveFieldError::new(Some(error.kind), Some(error.id), error.field, error.message)
            }));
        }
        let (mut notes, mut then) = (Vec::<ItemNote>::new(), Vec::new());
        let (mut searches, mut missing_searches, mut unknown) = (0_u32, 0_u32, 0_u32);
        let mut replacements = Vec::new();
        let (mut client, mut left_behind) = (None, Vec::new());
        if prepared.is_some()
            || !input.config.is_empty()
            || !setting.is_empty()
            || input.test_client
        {
            let after = prepared.as_ref().map_or(&view.values, Prepared::values);
            let save = JointSave {
                before: view.values.clone(),
                after: after.clone(),
                changes: input.config.clone(),
                secrets: secrets.clone(),
                refused: !errors.is_empty(),
                caller: context.caller.clone(),
                plan: input.plan,
                search: input.search,
                test_client: input.test_client,
            };
            for joint in joints {
                let Joint {
                    refused,
                    notes: said,
                    searches: queues,
                    missing_searches: missing,
                    replacements: replaces,
                    unknown: unsearched,
                    client: tested,
                    left_behind: left,
                    then: after,
                } = joint(save.clone()).await?;
                searches = searches.saturating_add(queues);
                missing_searches = missing_searches.saturating_add(missing);
                replacements.extend(replaces);
                unknown = unknown.saturating_add(unsearched);
                then.extend(after);
                client = client.or(tested);
                left_behind.extend(left);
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
        for (name, value) in &secrets {
            let message = if own.iter().any(|(own, _)| own == name) {
                format!("{name} is Bowerbird's own secret: it is never set")
            } else if value.is_empty() {
                "a secret's value is empty".to_owned()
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
            (config.plan(input.config, prepared, secrets, unnamed)).await?
        } else {
            let prepared = prepared.map(|prepared| (Arc::clone(settings), prepared));
            let by = &context.caller;
            (config.save(input.config, prepared, secrets, unnamed, by)).await?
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
            missing_searches: if counted { missing_searches } else { 0 },
            replacements,
            unknown,
            ruled_out: if counted { ruled_out } else { 0 },
            left_behind,
            client,
        })
    }
}

#[cfg(test)]
#[allow(clippy::disallowed_methods, reason = "tests set up their own files")]
mod tests {
    use std::fs;

    use crate::{Settings, SettingsSection};
    use bowerbird_core::id::{TokenId, UserId};
    use bowerbird_core::store::Store;
    use bowerbird_core::{Caller, ConfigKind, EventBus};
    use bowerbird_secrets::Secrets;
    use serde_json::json;
    use tempfile::TempDir;

    use super::*;
    use crate::config::KindFile;
    use crate::config::merge::CHANGED_SINCE;
    use crate::testing::{config_files, write_settings};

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
        const FILE: &'static str = "hooks";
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
        const FILE: &'static str = "notes";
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
        let sections = format!("auth:\n  oidc:\n    client_secret: {OIDC}\n");
        write_settings(&state, &sections);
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
        let kinds = [
            KindFile::of::<Hook>(&[], &[]),
            KindFile::of::<Note>(&[], &[]),
        ];
        let files = config_files(&state, kinds);
        let mut config = Config::new(files.clone(), store, EventBus::default(), secrets);
        config.kind::<Hook>().unwrap();
        config.kind::<Note>().unwrap();
        let mut settings = Settings::load(&files);
        settings.section::<Qbittorrent>();
        settings.section::<Auth>();
        let settings = Arc::new(SavedSettings::new(settings.finish()));
        let own = vec![(
            SecretName::try_new("auth.session_signing_key").unwrap(),
            "session",
        )];
        let save = SettingsSave(Uses {
            config: config.clone(),
            settings,
            own,
            joints: Vec::new(),
            source: crate::config::no_source(),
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
                scopes: bowerbird_core::TokenScope::ALL.iter().copied().collect(),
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

    fn hooks_on_disk(fixture: &Fixture) -> Vec<String> {
        let ids = fixture.config.ids_on_disk::<Hook>().unwrap();
        ids.iter().map(ToString::to_string).collect()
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
            assert_eq!(hooks_on_disk(&fixture), Vec::<String>::new());

            let mine = json!({"X-A": "hook.leak.headers.x-a"});
            // Given again: a Token's new item takes no stored one (BEHAVIORS 9.7).
            let secrets = json!({"hook.leak.headers.x-a": "v"});
            let input = json!({"config": [hook("leak", mine)], "secrets": secrets});
            let saved = call(&fixture, &caller, input).await;
            assert!(saved.errors.is_empty(), "{:?}", saved.errors);
            assert_eq!(hooks_on_disk(&fixture), ["leak"]);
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
        assert_eq!(hooks_on_disk(&fixture), ["other"]);

        let delete = json!({"kind": "hook", "id": "other", "item": null});
        let input = json!({"config": [delete, hook("other.headers", json!({}))]});
        let saved = call(&fixture, &caller, input).await;
        assert!(saved.errors.is_empty(), "{:?}", saved.errors);
        assert_eq!(hooks_on_disk(&fixture), ["other.headers"]);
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

    #[tokio::test]
    async fn a_secret_a_setting_names_is_set_and_sealed() {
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
