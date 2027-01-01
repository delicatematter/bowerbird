use std::any::Any;
use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;

use bowerbird_core::ValidationError;
use schemars::generate::SchemaSettings;
use schemars::{JsonSchema, SchemaGenerator};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};
use tokio::sync::watch;

use bowerbird_secrets::{SecretName, Secrets};

use crate::config::{ConfigFiles, FileError, SETTINGS};
use crate::deserialize_error::message_without_value;
use crate::field::{
    Field, Own, Shape, UnknownKey, closest, drop_secret_values, drop_unknown, fields_of,
    own_in_group, text_errors,
};

/// In the state folder: the one settings file, read at start and rewritten by `settings_save`.
pub const SETTINGS_FILE: &str = "config/settings.yaml";
const ENV_PREFIX: &str = "BOWERBIRD_";
const ENV_SEPARATOR: &str = "__";

/// The dotted key's parts that `name` sets.
fn env_path(name: &str) -> Vec<String> {
    (name[ENV_PREFIX.len()..].split(ENV_SEPARATOR))
        .map(str::to_lowercase)
        .collect()
}

/// The variable that sets dotted `key`.
fn env_name(key: &str) -> String {
    format!(
        "{ENV_PREFIX}{}",
        key.replace('.', ENV_SEPARATOR).to_uppercase()
    )
}

/// What a feature that is on lacks. The save that causes it is refused. A start goes on, since
/// the environment may have set it before: the feature stays off, and a `setting_needed` Warning
/// names `key`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Need {
    /// The full dotted key to fill in.
    pub key: String,
    /// What a save says, at the field it says it.
    pub refusal: ValidationError,
}

impl Need {
    /// A save says it at `key` itself.
    pub fn new(key: impl Into<String>, message: impl Into<String>) -> Self {
        let key = key.into();
        Self {
            refusal: ValidationError::new(&key, message),
            key,
        }
    }
}

/// One crate's part of the settings, under its own top-level key.
///
/// Derive `Deserialize` with `#[serde(default, deny_unknown_fields)]` so a partial section
/// fills in defaults and a typo is an error. Hold a secret as its
/// `bowerbird_secrets::SecretName`. A field nobody would change is `#[serde(skip)]`: its
/// default is the constant.
pub trait SettingsSection:
    Serialize + DeserializeOwned + JsonSchema + Default + Send + Sync + 'static
{
    /// snake_case; the environment form is its upper case, e.g. `BOWERBIRD_SERVER__LISTEN`.
    const KEY: &'static str;

    /// Keys under this section a start needs a value for: one it guesses wrong does harm.
    const REQUIRED: &'static [&'static str] = &[];

    /// Keys under this section that no operation may change, each with why: the file and
    /// the environment still set them.
    const PINNED: &'static [(&'static str, &'static str)] = &[];

    /// Keys a save restarts `serve` for, each with why, in at most 60 characters. A save of
    /// any other key applies at once through [`Live`].
    const RESTART: &'static [(&'static str, &'static str)] = &[];

    /// Checks serde cannot express. Each error's `field` is the full dotted key. Each refuses the
    /// start too, so a key that is only missing goes in [`Self::needs`].
    fn validate(&self) -> Vec<ValidationError> {
        Vec::new()
    }

    /// Checks only a save makes, given the section it replaces: for a value an older build
    /// stored, which must not refuse the start.
    fn validate_save(&self, _was: &Self) -> Vec<ValidationError> {
        Vec::new()
    }

    /// What the features that are on lack. Whatever reads the section keeps such a feature off.
    fn needs(&self) -> Vec<Need> {
        Vec::new()
    }
}

/// A section's value in force: the start's, then each save that applies at once.
#[derive(Debug)]
pub struct Live<S>(watch::Receiver<Arc<S>>);

impl<S> Clone for Live<S> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<S> Live<S> {
    pub fn get(&self) -> Arc<S> {
        Arc::clone(&self.0.borrow())
    }

    /// Waits for a value this handle has not seen; `false` once none can come.
    pub async fn changed(&mut self) -> bool {
        self.0.changed().await.is_ok()
    }

    /// `value` for good: no save changes it.
    #[cfg(feature = "testing")]
    pub fn fixed(value: S) -> Self {
        Self(watch::channel(Arc::new(value)).1)
    }
}

/// A built section, an `Arc<S>`, its type erased so the claims of every section sit in one
/// list.
type Built = Arc<dyn Any + Send + Sync>;

/// One claimed section: how a save builds it again and where it is published.
#[derive(Clone)]
struct Claim {
    key: &'static str,
    build: fn(&mut Settings) -> Result<(), Vec<SettingsError>>,
    /// The section's `watch::Sender<Arc<S>>`.
    sender: Arc<dyn Any + Send + Sync>,
    publish: fn(&(dyn Any + Send + Sync), Built),
    /// [`SettingsSection::validate_save`] of the first over the second.
    validate_save: fn(&Built, &Built) -> Vec<ValidationError>,
}

impl fmt::Debug for Claim {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Claim").field(&self.key).finish()
    }
}

impl Claim {
    fn of<S: SettingsSection>(sender: watch::Sender<Arc<S>>) -> Self {
        Self {
            key: S::KEY,
            build: |settings| settings.build::<S>().map(drop),
            sender: Arc::new(sender),
            publish: |sender, built| {
                // Both were made for `S` by `of::<S>` and its `build`, so neither fails.
                let sender = sender.downcast_ref::<watch::Sender<Arc<S>>>();
                match (sender, built.downcast::<S>()) {
                    (Some(sender), Ok(section)) => {
                        sender.send_replace(section);
                    }
                    _ => debug_assert!(false, "a Claim's sender and value are not its section's"),
                }
            },
            validate_save: |built, was| match (built.downcast_ref::<S>(), was.downcast_ref()) {
                (Some(section), Some(was)) => section.validate_save(was),
                _ => {
                    debug_assert!(false, "a Claim's values are not its section's");
                    Vec::new()
                }
            },
        }
    }
}

/// Where a value came from, so an error points at what to fix.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Origin {
    Default,
    File(PathBuf),
    Environment(String),
    /// A command-line flag, like `--log-level`.
    Flag(String),
}

impl fmt::Display for Origin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Default => f.write_str("default"),
            Self::File(path) => write!(f, "file {}", path.display()),
            Self::Environment(name) => write!(f, "environment {name}"),
            Self::Flag(name) => write!(f, "flag {name}"),
        }
    }
}

impl Serialize for Origin {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

#[derive(Debug, thiserror::Error)]
pub enum SettingsError {
    #[error(transparent)]
    File(#[from] FileError),
    #[error("{}: {key}: {message}", origin.place())]
    Invalid {
        key: String,
        origin: Origin,
        message: String,
    },
}

impl Origin {
    /// Where to fix a value from here, as a refused start names it.
    fn place(&self) -> String {
        match self {
            Self::Default => "default".to_owned(),
            Self::File(_) => SETTINGS_FILE.to_owned(),
            Self::Environment(name) | Self::Flag(name) => name.clone(),
        }
    }
}

/// An environment variable or a flag, kept raw until its section's schema gives it a type.
#[derive(Debug, Clone)]
struct Override {
    path: Vec<String>,
    raw: String,
    origin: Origin,
}

/// The merged sources, before and while sections are claimed; [`Effective`] is the result.
#[derive(Debug)]
pub struct Settings {
    sources: Sources,
    generator: SchemaGenerator,
    claimed: BTreeMap<&'static str, Claimed>,
    errors: Vec<SettingsError>,
    unknown: Vec<(UnknownKey, Origin)>,
    /// Every key a claimed section has, dotted, but a list's or a map's inner ones.
    known: Vec<(String, Shape)>,
    secrets_in_environment: BTreeMap<String, Origin>,
    not_secret_names: BTreeMap<String, Origin>,
}

/// What a section is built from, kept so a save can build every section again.
#[derive(Debug, Clone)]
struct Sources {
    /// The sections as the file has them.
    file: Map<String, Value>,
    files: ConfigFiles,
    overrides: Vec<Override>,
    /// Variables with the prefix and no `__`: a setting's name with one `_` is refused.
    unseparated: Vec<String>,
    /// Each section claimed, in claim order.
    claims: Vec<Claim>,
    /// Secrets whose set names fill Secret fields left empty.
    secrets: Option<Secrets>,
}

impl Sources {
    fn path(&self) -> PathBuf {
        self.files.path(SETTINGS)
    }
}

#[derive(Debug)]
struct Claimed {
    /// As set: what a page edits.
    configured: Value,
    default: Value,
    schema: Value,
    pinned: &'static [(&'static str, &'static str)],
    restarts: &'static [(&'static str, &'static str)],
    needs: Vec<Need>,
    built: Built,
}

/// The sections of [`SETTINGS_FILE`]. Blocks.
pub(crate) fn read_sections(files: &ConfigFiles) -> Result<Map<String, Value>, FileError> {
    let content = files.read(SETTINGS)?;
    Ok((content.items.get(SETTINGS).and_then(Value::as_object)).map_or_else(Map::new, Map::clone))
}

impl Settings {
    /// Reads [`SETTINGS_FILE`] and the process environment. One that cannot be read holds nothing
    /// here: [`ConfigFiles::upgrades`] says why. Blocks on file I/O.
    pub fn load(files: &ConfigFiles) -> Self {
        // Non-UTF-8 variables are skipped: `vars()` would panic on them, and none can name a setting.
        let environment = std::env::vars_os().filter_map(|(name, value)| {
            Some((name.into_string().ok()?, value.into_string().ok()?))
        });
        let sections = read_sections(files).unwrap_or_default();
        Self::from_sources(files, sections, environment)
    }

    /// [`Self::load`] from given sources: `file` holds the sections of [`SETTINGS_FILE`].
    pub(crate) fn from_sources(
        files: &ConfigFiles,
        file: Map<String, Value>,
        environment: impl IntoIterator<Item = (String, String)>,
    ) -> Self {
        let mut environment: Vec<(String, String)> = environment
            .into_iter()
            .filter(|(name, _)| name.starts_with(ENV_PREFIX))
            .collect();
        environment.sort();
        let (environment, unseparated): (Vec<_>, Vec<_>) = (environment.into_iter())
            .partition(|(name, _)| name[ENV_PREFIX.len()..].contains(ENV_SEPARATOR));
        let overrides = environment
            .into_iter()
            .map(|(name, raw)| Override {
                path: env_path(&name),
                raw,
                origin: Origin::Environment(name),
            })
            .collect();
        Self::of(Sources {
            file,
            files: files.clone(),
            overrides,
            unseparated: unseparated.into_iter().map(|(name, _)| name).collect(),
            claims: Vec::new(),
            secrets: None,
        })
    }

    /// A Secret field left empty takes its own key as the name while that Secret is
    /// set ([`crate::field::take_own_secrets`]), and always where it cannot be none. Call
    /// before claiming any section.
    #[must_use]
    pub fn with_secrets(mut self, secrets: Secrets) -> Self {
        self.sources.secrets = Some(secrets);
        self
    }

    fn of(sources: Sources) -> Self {
        Self {
            sources,
            generator: SchemaGenerator::default(),
            claimed: BTreeMap::new(),
            errors: Vec::new(),
            unknown: Vec::new(),
            known: Vec::new(),
            secrets_in_environment: BTreeMap::new(),
            not_secret_names: BTreeMap::new(),
        }
    }

    /// Sets dotted `key` from `flag`: it wins over the environment and pins the key. Call
    /// before its section is claimed.
    pub fn set_by_flag(&mut self, flag: &str, key: &str, raw: String) {
        self.sources.overrides.push(Override {
            path: key.split('.').map(str::to_owned).collect(),
            raw,
            origin: Origin::Flag(flag.to_owned()),
        });
    }

    /// Claims section `S`: its merged, typed value, and each save's that applies at once. One
    /// that is refused adds to [`Self::errors`] and holds the defaults. Call once per section,
    /// before [`Settings::finish`].
    pub fn section<S: SettingsSection>(&mut self) -> Live<S> {
        let section = self.build::<S>().unwrap_or_else(|errors| {
            self.errors.extend(errors);
            Arc::new(S::default())
        });
        let (sender, receiver) = watch::channel(section);
        self.sources.claims.push(Claim::of(sender));
        Live(receiver)
    }

    /// Why no start may run with these settings.
    pub fn errors(&self) -> &[SettingsError] {
        &self.errors
    }

    /// Each key of the file that no section has, once all are claimed. A start with one is refused.
    pub fn unknown_in_file(&self) -> Vec<SettingsError> {
        (self.unknown_keys().into_iter())
            .filter(|(_, origin)| matches!(origin, Origin::File(_)))
            .map(|(unknown, origin)| SettingsError::Invalid {
                message: unknown.message(),
                key: unknown.key,
                origin,
            })
            .collect()
    }

    /// `S` from the sources, with every error, never none.
    fn build<S: SettingsSection>(&mut self) -> Result<Arc<S>, Vec<SettingsError>> {
        if self.claimed.contains_key(S::KEY) {
            return Err(vec![SettingsError::Invalid {
                key: S::KEY.to_owned(),
                origin: Origin::Default,
                message: "section claimed twice".to_owned(),
            }]);
        }
        let schema = self.generator.subschema_for::<S>().to_value();
        let definitions = self.generator.definitions().clone();
        let fields = fields_of(&schema, &definitions, S::KEY, None);
        let mut tree = self
            .sources
            .file
            .get(S::KEY)
            .cloned()
            .unwrap_or_else(|| json!({}));
        let file = Origin::File(self.sources.path());
        self.known.push((S::KEY.to_owned(), Shape::Group));
        known_keys(&fields, &mut self.known);
        let unknown = drop_unknown(&fields, S::KEY, &mut tree);
        (self.unknown).extend(unknown.into_iter().map(|key| (key, file.clone())));
        // A key set inside a section the file leaves out starts from the default around it,
        // so `limit.burst` alone does not lose `limit.calls`.
        let default = serde_json::to_value(S::default()).unwrap_or(Value::Null);
        let overrides = self
            .sources
            .overrides
            .iter()
            .filter(|o| o.path[0] == S::KEY);
        for item in overrides {
            let path = &item.path[1..];
            let value = if wants_string(&schema, &definitions, path) {
                Value::String(item.raw.clone())
            } else {
                serde_saphyr::from_str(&item.raw)
                    .unwrap_or_else(|_| Value::String(item.raw.clone()))
            };
            // The environment sets no Secret field, also inside a group it sets whole: a
            // Secret is filled on the page and sealed.
            let value = if matches!(item.origin, Origin::Environment(_)) {
                let mut lone = json!({});
                set(&mut lone, path, value);
                let whole = item.path.join(".");
                for mut unknown in drop_unknown(&fields, S::KEY, &mut lone) {
                    // Named by the variable, also when an outer part is what no Field names.
                    if whole.starts_with(&unknown.key) {
                        unknown = UnknownKey {
                            key: whole.clone(),
                            like: None,
                        };
                    }
                    self.unknown.push((unknown, item.origin.clone()));
                }
                for key in drop_secret_values(&fields, S::KEY, &mut lone, &|_| false) {
                    self.secrets_in_environment.insert(key, item.origin.clone());
                }
                match get(&lone, path) {
                    Some(value) => value.clone(),
                    None => continue,
                }
            } else {
                value
            };
            fill_parents(&mut tree, &default, path);
            set(&mut tree, path, value);
        }
        let mut missing: Vec<SettingsError> = (S::REQUIRED.iter())
            .filter(|key| tree.get(**key).is_none())
            .map(|key| {
                let key = format!("{}.{key}", S::KEY);
                let field = fields.iter().find(|field| field.key == key);
                let expects = field.map(|field| format!(", expects {}", field.expects));
                SettingsError::Invalid {
                    key,
                    origin: file.clone(),
                    message: format!("missing{}", expects.unwrap_or_default()),
                }
            })
            .collect();
        let own = format!("{}.", S::KEY);
        let is_name = |raw: &str| raw.starts_with(&own) && SecretName::try_new(raw).is_ok();
        let not_names = drop_secret_values(&fields, S::KEY, &mut tree, &is_name);
        for key in &not_names {
            self.not_secret_names
                .insert(key.clone(), self.origin_of(key));
        }
        // After the drop, so a required Secret field left out by it still names its place.
        let secrets = self.sources.secrets.as_ref();
        let is_set = |name: &SecretName| secrets.is_some_and(|secrets| secrets.is_set(name));
        let names = Own {
            prefix: "",
            is_set: &is_set,
            required: true,
        };
        own_in_group(&fields, S::KEY, S::KEY, &mut tree, &names);
        let section: S = serde_path_to_error::deserialize(&tree).map_err(|error| {
            let mut key = S::KEY.to_owned();
            for segment in error.path().iter() {
                if !matches!(segment, serde_path_to_error::Segment::Unknown) {
                    key = format!("{key}.{segment}");
                }
            }
            // A required Secret field left out fails here: its own error says why.
            let mut errors: Vec<SettingsError> = (not_names.iter())
                .map(|key| SettingsError::Invalid {
                    origin: self.origin_of(key),
                    message: format!("not a secret's name under {own}"),
                    key: key.clone(),
                })
                .collect();
            errors.push(SettingsError::Invalid {
                origin: self.origin_of(&key),
                message: message_without_value(error, &tree),
                key,
            });
            errors.append(&mut missing);
            errors
        })?;
        let mut refused = text_errors(&fields, S::KEY, &tree);
        if refused.is_empty() {
            refused = section.validate();
        }
        let invalid: Vec<SettingsError> = (refused.into_iter())
            .map(|error| SettingsError::Invalid {
                origin: self.origin_of(&error.field),
                key: error.field,
                message: error.message,
            })
            .chain(missing)
            .collect();
        if !invalid.is_empty() {
            return Err(invalid);
        }
        let value = |section: &S| {
            serde_json::to_value(section).map_err(|error| {
                vec![SettingsError::Invalid {
                    key: S::KEY.to_owned(),
                    origin: Origin::Default,
                    message: error.to_string(),
                }]
            })
        };
        let configured = value(&section)?;
        let default = value(&S::default())?;
        let needs = section.needs();
        let section = Arc::new(section);
        self.claimed.insert(
            S::KEY,
            Claimed {
                configured,
                default,
                schema,
                pinned: S::PINNED,
                restarts: S::RESTART,
                needs,
                built: Arc::clone(&section) as Built,
            },
        );
        Ok(section)
    }

    /// Fixes the settings once every section is claimed.
    pub fn finish(mut self) -> Effective {
        let mut unknown = self.unknown_keys();
        unknown.retain(|(_, origin)| !matches!(origin, Origin::File(_)));
        let mut origins = self.origins();
        origins.retain(|key, _| {
            !under_any(key, &self.secrets_in_environment) && !under_any(key, &self.not_secret_names)
        });
        let mut configured = Map::new();
        let mut defaults = Map::new();
        let mut properties = Map::new();
        let mut pinned = BTreeMap::new();
        let mut restarts = BTreeMap::new();
        let mut sections = BTreeMap::new();
        let mut needs = Vec::new();
        for (key, claimed) in std::mem::take(&mut self.claimed) {
            configured.insert(key.to_owned(), claimed.configured);
            defaults.insert(key.to_owned(), claimed.default);
            properties.insert(key.to_owned(), claimed.schema);
            sections.insert(key, claimed.built);
            needs.extend(claimed.needs);
            for (inner, why) in claimed.pinned {
                pinned.insert(format!("{key}.{inner}"), (*why).to_owned());
            }
            for (inner, why) in claimed.restarts {
                restarts.insert(format!("{key}.{inner}"), (*why).to_owned());
            }
        }
        for (key, origin) in &origins {
            if matches!(origin, Origin::Environment(_) | Origin::Flag(_)) {
                pinned.insert(key.clone(), format!("set by {origin}"));
            }
        }
        let mut schema = Map::new();
        schema.insert(
            "$schema".to_owned(),
            json!(SchemaSettings::draft2020_12().meta_schema),
        );
        schema.insert("type".to_owned(), json!("object"));
        schema.insert("properties".to_owned(), Value::Object(properties));
        schema.insert("additionalProperties".to_owned(), json!(false));
        let definitions = self.generator.take_definitions(true);
        if !definitions.is_empty() {
            schema.insert("$defs".to_owned(), Value::Object(definitions));
        }
        Effective {
            origins,
            schema,
            configured,
            defaults,
            pinned,
            restarts,
            secrets_in_environment: self.secrets_in_environment,
            not_secret_names: self.not_secret_names,
            unknown,
            needs,
            sections,
            sources: self.sources,
        }
    }

    /// Every key no claimed section has, wherever it is set.
    fn unknown_keys(&self) -> Vec<(UnknownKey, Origin)> {
        let mut unknown = self.unknown.clone();
        // One that an error keeps from being claimed too.
        let has = |section: &str| self.known.iter().any(|(key, _)| key == section);
        let mut add = |key: String, origin: Origin| {
            unknown.push((UnknownKey { key, like: None }, origin));
        };
        let file = Origin::File(self.sources.path());
        for (section, value) in &self.sources.file {
            if !has(section) {
                leaves(section, value, &mut |key| add(key, file.clone()));
            }
        }
        for item in &self.sources.overrides {
            if !has(&item.path[0]) {
                add(item.path.join("."), item.origin.clone());
            }
        }
        for name in &self.sources.unseparated {
            let typed = name[ENV_PREFIX.len()..].to_lowercase();
            // A Secret's is left alone: no variable sets one.
            let setting = (self.known.iter())
                .any(|(key, shape)| *shape != Shape::Secret && key.replace('.', "_") == typed);
            if setting && !has(&typed) {
                add(typed, Origin::Environment(name.clone()));
            }
        }
        for (unknown, origin) in &mut unknown {
            let environment = matches!(origin, Origin::Environment(_));
            let known = self.known.iter().map(|(key, _)| key.as_str());
            let like = unknown.like.take();
            let like = like.or_else(|| closest(&unknown.key, known).map(str::to_owned));
            unknown.like = like.map(|key| if environment { env_name(&key) } else { key });
        }
        unknown
    }

    /// Dotted key to where its value came from; keys not listed are defaults.
    fn origins(&self) -> BTreeMap<String, Origin> {
        let mut origins = BTreeMap::new();
        let file = Origin::File(self.sources.path());
        for (key, value) in &self.sources.file {
            leaves(key, value, &mut |key| {
                origins.insert(key, file.clone());
            });
        }
        for item in &self.sources.overrides {
            let key = item.path.join(".");
            origins.retain(|k: &String, _| !k.starts_with(&format!("{key}.")));
            origins.insert(key, item.origin.clone());
        }
        origins
    }

    /// The value at `key`, the nearest enclosing value, or any value inside it.
    fn origin_of(&self, key: &str) -> Origin {
        let origins = self.origins();
        let mut prefix = key;
        loop {
            if let Some(origin) = origins.get(prefix) {
                return origin.clone();
            }
            match prefix.rsplit_once('.') {
                Some((parent, _)) => prefix = parent,
                None => break,
            }
        }
        let inside = format!("{key}.");
        origins
            .iter()
            .find(|(k, _)| k.starts_with(&inside))
            .map_or(Origin::Default, |(_, origin)| origin.clone())
    }
}

fn known_keys(fields: &[Field], known: &mut Vec<(String, Shape)>) {
    for field in fields {
        known.push((field.key.clone(), field.shape));
        known_keys(&field.fields, known);
    }
}

/// Whether `key` is one of `keys` or under one.
fn under_any<V>(key: &str, keys: &BTreeMap<String, V>) -> bool {
    keys.keys().any(|k| {
        key.strip_prefix(k.as_str())
            .is_some_and(|r| r.is_empty() || r.starts_with('.'))
    })
}

/// The error names a line and never quotes it: the file may hold a secret typed in by hand.
pub(crate) fn read_yaml(text: &str) -> Result<Value, serde_saphyr::Error> {
    let options = serde_saphyr::options! { with_snippet: false };
    serde_saphyr::from_str_with_options(text, options)
}

/// Each mapping above `path` that `tree` lacks, copied from `default`.
fn fill_parents(tree: &mut Value, default: &Value, path: &[String]) {
    for end in 1..path.len() {
        let parent = &path[..end];
        let missing = get(tree, parent).is_none_or(Value::is_null);
        if let Some(value @ Value::Object(_)) = get(default, parent).filter(|_| missing) {
            set(tree, parent, value.clone());
        }
    }
}

fn get<'a>(tree: &'a Value, path: &[String]) -> Option<&'a Value> {
    path.iter()
        .try_fold(tree, |value, segment| value.get(segment))
}

/// Settings once every section is claimed: what `settings_get` serves and a save builds on.
#[derive(Debug, Clone)]
pub struct Effective {
    pub origins: BTreeMap<String, Origin>,
    pub schema: Map<String, Value>,
    /// As set.
    pub configured: Map<String, Value>,
    pub defaults: Map<String, Value>,
    /// Dotted key to why no operation may change it or anything under it.
    pub pinned: BTreeMap<String, String>,
    /// Dotted key to why a save that changes it, or anything under it, restarts `serve`.
    pub restarts: BTreeMap<String, String>,
    /// Secret fields the environment sets, which no variable may: logged at start and left out.
    pub secrets_in_environment: BTreeMap<String, Origin>,
    /// Secret fields holding no Secret name under their section: most likely a value typed
    /// in (invariant 6). Logged at start by key alone and left out; the next save writes the
    /// file without them.
    pub not_secret_names: BTreeMap<String, Origin>,
    /// Those no section has, of the environment: logged at start.
    pub unknown: Vec<(UnknownKey, Origin)>,
    /// What each section's features that are on lack.
    pub needs: Vec<Need>,
    /// Each section built, paths resolved: what [`Self::publish`] sends.
    sections: BTreeMap<&'static str, Built>,
    sources: Sources,
}

impl Effective {
    /// The file these were built from.
    pub fn file(&self) -> &Map<String, Value> {
        &self.sources.file
    }

    pub fn path(&self) -> PathBuf {
        self.sources.path()
    }

    pub(crate) fn files(&self) -> &ConfigFiles {
        &self.sources.files
    }

    /// Every section built again from `file` under the same environment: what the next
    /// start would run with, or every error it would stop on. Blocks on reading secret
    /// files.
    pub fn with_file(&self, file: Map<String, Value>) -> Result<Self, Vec<SettingsError>> {
        let mut sources = self.sources.clone();
        sources.file = file;
        let claims = sources.claims.clone();
        let mut settings = Settings::of(sources);
        let mut errors = Vec::new();
        for claim in &claims {
            if let Err(mut more) = (claim.build)(&mut settings) {
                errors.append(&mut more);
            }
        }
        errors.append(&mut settings.unknown_in_file());
        if !errors.is_empty() {
            return Err(errors);
        }
        Ok(settings.finish())
    }

    /// [`Settings::with_secrets`]'s rule for one value a save sets at `key`, before it is
    /// checked: a required Secret it leaves empty is then not missing.
    pub(crate) fn take_own_secrets(&self, field: &Field, key: &str, value: &mut Value) {
        let secrets = self.sources.secrets.as_ref();
        let is_set = |name: &SecretName| secrets.is_some_and(|secrets| secrets.is_set(name));
        let names = Own {
            prefix: "",
            is_set: &is_set,
            required: true,
        };
        field.take_own(key, value, &names);
    }

    /// What [`SettingsSection::validate_save`] of each section refuses over `was`.
    pub(crate) fn validate_save(&self, was: &Self) -> Vec<ValidationError> {
        (self.sources.claims.iter())
            .filter_map(|claim| {
                let (built, was) = (self.sections.get(claim.key)?, was.sections.get(claim.key)?);
                Some((claim.validate_save)(built, was))
            })
            .flatten()
            .collect()
    }

    /// Sends section `key` as built here to every [`Live`] of it.
    pub(crate) fn publish(&self, key: &str) {
        let claim = self.sources.claims.iter().find(|claim| claim.key == key);
        if let (Some(claim), Some(built)) = (claim, self.sections.get(key)) {
            (claim.publish)(claim.sender.as_ref(), Arc::clone(built));
        }
    }
}

fn leaves(key: &str, value: &Value, visit: &mut impl FnMut(String)) {
    match value {
        Value::Object(map) if !map.is_empty() => {
            for (child, value) in map {
                leaves(&format!("{key}.{child}"), value, visit);
            }
        }
        _ => visit(key.to_owned()),
    }
}

fn set(tree: &mut Value, path: &[String], value: Value) {
    let Some((head, rest)) = path.split_first() else {
        *tree = value;
        return;
    };
    if !tree.is_object() {
        *tree = json!({});
    }
    if let Value::Object(map) = tree {
        set(map.entry(head.clone()).or_insert(Value::Null), rest, value);
    }
}

/// Whether the schema at `path` accepts a string, so `"5"` stays a string there. Unknown
/// paths count as strings; deserializing then names the bad key.
fn wants_string(schema: &Value, definitions: &Map<String, Value>, path: &[String]) -> bool {
    let branches = branches(schema, definitions);
    let Some((head, rest)) = path.split_first() else {
        return branches.iter().any(|branch| match branch.get("type") {
            Some(Value::String(t)) => t == "string",
            Some(Value::Array(types)) => types.iter().any(|t| t == "string"),
            None => branch.get("enum").is_some_and(|values| {
                values
                    .as_array()
                    .is_some_and(|v| v.iter().any(Value::is_string))
            }),
            _ => false,
        });
    };
    let children: Vec<&Value> = branches
        .iter()
        .filter_map(|branch| {
            branch
                .get("properties")
                .and_then(|p| p.get(head))
                .or_else(|| branch.get("additionalProperties").filter(|a| a.is_object()))
        })
        .collect();
    children.is_empty()
        || children
            .iter()
            .any(|child| wants_string(child, definitions, rest))
}

/// The schema with `$ref` resolved and `anyOf`/`oneOf`/`allOf` spread out.
fn branches<'a>(schema: &'a Value, definitions: &'a Map<String, Value>) -> Vec<&'a Value> {
    let schema = match schema
        .get("$ref")
        .and_then(Value::as_str)
        .and_then(|r| r.strip_prefix("#/$defs/"))
        .and_then(|name| definitions.get(name))
    {
        Some(target) => target,
        None => schema,
    };
    let mut out = vec![schema];
    for combinator in ["anyOf", "oneOf", "allOf"] {
        if let Some(Value::Array(items)) = schema.get(combinator) {
            for item in items {
                out.extend(branches(item, definitions));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use std::net::SocketAddr;

    use schemars::JsonSchema;
    use serde::Deserialize;

    use super::*;
    use crate::config::KindFile;

    #[derive(Debug, Serialize, Deserialize, JsonSchema, PartialEq)]
    #[serde(default, deny_unknown_fields)]
    struct ServerSettings {
        listen: SocketAddr,
        name: String,
        workers: u32,
    }

    impl Default for ServerSettings {
        fn default() -> Self {
            Self {
                listen: SocketAddr::from(([127, 0, 0, 1], 7979)),
                name: "bird".to_owned(),
                workers: 1,
            }
        }
    }

    impl SettingsSection for ServerSettings {
        const KEY: &'static str = "server";
    }

    const FILE: &str = "/state/config/settings.yaml";

    fn settings(file: &str, env: &[(&str, &str)]) -> Settings {
        let env = env.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned()));
        let files = KindFile::settings(&[], json!({}));
        let files = ConfigFiles::new("/state/config".into(), vec![files]);
        let file = match read_yaml(file).unwrap() {
            Value::Object(sections) => sections,
            _ => Map::new(),
        };
        Settings::from_sources(&files, file, env)
    }

    #[test]
    fn the_environment_wins_over_the_file_and_pins_its_key() {
        let mut s = settings(
            "server:\n  listen: 0.0.0.0:1\n  name: file\n  workers: 2\n",
            &[
                ("BOWERBIRD_SERVER__NAME", "123"),
                ("BOWERBIRD_SERVER__WORKERS", "3"),
                ("BOWERBIRD_SETTINGS", "not a setting"),
            ],
        );
        let server = s.section::<ServerSettings>().get();
        assert_eq!(server.listen, SocketAddr::from(([0, 0, 0, 0], 1)));
        assert_eq!(server.name, "123", "string fields stay strings");
        assert_eq!(server.workers, 3);
        let effective = s.finish();
        assert_eq!(
            effective.origins["server.name"],
            Origin::Environment("BOWERBIRD_SERVER__NAME".to_owned())
        );
        assert_eq!(
            effective.origins["server.listen"],
            Origin::File(FILE.into())
        );
        assert_eq!(
            effective.pinned["server.workers"],
            "set by environment BOWERBIRD_SERVER__WORKERS"
        );
        assert!(!effective.pinned.contains_key("server.listen"));
        assert_eq!(effective.configured["server"]["workers"], json!(3));
        assert!(effective.schema["properties"]["server"].is_object());
    }

    #[test]
    fn a_required_key_is_set_by_the_file_or_a_variable_or_refuses_the_start() {
        #[derive(Debug, Default, Serialize, Deserialize, JsonSchema)]
        #[serde(default, deny_unknown_fields)]
        struct Run {
            mode: String,
        }
        impl SettingsSection for Run {
            const KEY: &'static str = "run";
            const REQUIRED: &'static [&'static str] = &["mode"];
        }
        let start = |file: &str, env: &[(&str, &str)]| {
            let mut settings = settings(file, env);
            let run = settings.section::<Run>().get();
            match settings.errors() {
                [] => Ok(run.mode.clone()),
                errors => Err(errors[0].to_string()),
            }
        };
        assert_eq!(start("run:\n  mode: a\n", &[]), Ok("a".to_owned()));
        assert_eq!(
            start("", &[("BOWERBIRD_RUN__MODE", "b")]),
            Ok("b".to_owned())
        );
        for file in ["", "run: {}\n", "run:\n  moed: a\n"] {
            let refused = start(file, &[]);
            assert_eq!(
                refused,
                Err("config/settings.yaml: run.mode: missing, expects text".to_owned()),
                "{file}"
            );
        }
    }

    #[test]
    fn a_flag_wins_over_the_environment_and_pins_its_key() {
        let mut s = settings(
            "server:\n  name: file\n",
            &[("BOWERBIRD_SERVER__NAME", "environment")],
        );
        s.set_by_flag("--name", "server.name", "flag".to_owned());
        assert_eq!(s.section::<ServerSettings>().get().name, "flag");
        let effective = s.finish();
        assert_eq!(effective.pinned["server.name"], "set by flag --name");
    }

    #[test]
    fn errors_name_key_and_origin() {
        let error = |file: &str, env: &[(&str, &str)]| {
            let mut settings = settings(file, env);
            settings.section::<ServerSettings>();
            settings.errors()[0].to_string()
        };
        let message = error("server:\n  workers: x\n", &[]);
        assert!(
            message.starts_with("config/settings.yaml: server.workers: "),
            "{message}"
        );
        let message = error("", &[("BOWERBIRD_SERVER__LISTEN", "nope")]);
        assert!(
            message.starts_with("BOWERBIRD_SERVER__LISTEN: server.listen: "),
            "{message}"
        );
    }

    #[test]
    fn a_refused_value_is_not_in_the_error_from_a_file_variable_or_flag() {
        #[derive(Debug, Default, Serialize, Deserialize, JsonSchema)]
        #[serde(rename_all = "lowercase")]
        enum Level {
            #[default]
            Info,
            Debug,
            Warn,
        }
        #[derive(Debug, Default, Serialize, Deserialize, JsonSchema)]
        #[serde(default, deny_unknown_fields)]
        struct LogSettings {
            level: Level,
            lines: u32,
        }
        impl SettingsSection for LogSettings {
            const KEY: &'static str = "log";
        }
        const VALUE: &str = "hunter2-token";
        let refused = |file: &str, env: &[(&str, &str)]| {
            let mut settings = settings(file, env);
            settings.section::<LogSettings>();
            let [error] = settings.errors() else {
                panic!("{:?}", settings.errors());
            };
            let shown = format!("{error} {error:?}");
            assert!(!shown.contains(VALUE), "{shown}");
            error.to_string()
        };
        let from_file = format!("log:\n  level: {VALUE}\n");
        assert_eq!(
            refused(&from_file, &[]),
            "config/settings.yaml: log.level: expected one of `info`, `debug`, `warn`"
        );
        let from_file = format!("log:\n  lines: {VALUE}\n");
        assert_eq!(
            refused(&from_file, &[]),
            "config/settings.yaml: log.lines: expected u32"
        );
        assert_eq!(
            refused("", &[("BOWERBIRD_LOG__LEVEL", VALUE)]),
            "BOWERBIRD_LOG__LEVEL: log.level: expected one of `info`, `debug`, `warn`"
        );
        assert_eq!(
            refused("", &[("BOWERBIRD_LOG__LINES", VALUE)]),
            "BOWERBIRD_LOG__LINES: log.lines: expected u32"
        );
        let mut s = settings("", &[]);
        s.set_by_flag("--log-level", "log.level", VALUE.to_owned());
        s.section::<LogSettings>();
        let error = &s.errors()[0];
        assert_eq!(
            error.to_string(),
            "--log-level: log.level: expected one of `info`, `debug`, `warn`"
        );
        assert!(!format!("{error:?}").contains(VALUE));
    }

    fn unknown(file: &str, env: &[(&str, &str)]) -> Vec<String> {
        let mut s = settings(file, env);
        s.section::<ServerSettings>();
        let mut errors: Vec<_> = s
            .unknown_in_file()
            .iter()
            .map(ToString::to_string)
            .collect();
        let others = s.finish().unknown;
        errors.extend(
            others.iter().map(|(unknown, origin)| {
                format!("{origin}: {}: {}", unknown.key, unknown.message())
            }),
        );
        errors
    }

    #[test]
    fn a_known_file_and_environment_hold_nothing_unknown() {
        let found = unknown(
            "server:\n  name: file\n",
            &[
                ("BOWERBIRD_SERVER__WORKERS", "3"),
                // Not settings: the build's own, and what Kubernetes sets for a Service.
                ("BOWERBIRD_VERSION", "1"),
                ("BOWERBIRD_SERVICE_HOST", "192.0.2.1"),
                ("BOWERBIRD_PORT", "tcp://192.0.2.1:7979"),
            ],
        );
        assert_eq!(found, Vec::<String>::new());
    }

    #[test]
    fn an_unknown_key_in_the_file_is_an_error_with_the_closest() {
        assert_eq!(
            unknown("server:\n  nmae: x\n  zzzzzz: 1\nstore: {}\n", &[]),
            [
                "config/settings.yaml: server.nmae: unknown key, did you mean `server.name`?",
                "config/settings.yaml: server.zzzzzz: unknown key",
                "config/settings.yaml: store: unknown key",
            ]
        );
    }

    #[test]
    fn a_text_of_more_than_one_line_refuses_the_start_from_file_and_environment() {
        let start = |file: &str, env: &[(&str, &str)]| {
            let mut settings = settings(file, env);
            settings.section::<ServerSettings>();
            settings.errors().first().map(ToString::to_string)
        };
        let from_file = start("server:\n  name: \"a\\nb\"\n", &[]).unwrap();
        assert!(from_file.contains("server.name") && from_file.contains(SETTINGS_FILE));
        let long = "a".repeat(1_001);
        let from_env = start("", &[("BOWERBIRD_SERVER__NAME", &long)]).unwrap();
        assert!(from_env.contains("server.name") && !from_env.contains(&long));
        assert_eq!(start("", &[("BOWERBIRD_SERVER__NAME", &long[1..])]), None);
    }

    #[test]
    fn an_unknown_variable_is_told_by_its_name_and_the_closest() {
        for (name, key) in [
            ("BOWERBIRD_SERV__LISTEN", "serv.listen"),
            ("BOWERBIRD_SERVER__LISTNE", "server.listne"),
            ("BOWERBIRD_SERVER__LIST__EN", "server.list.en"),
            ("BOWERBIRD_SERVER_LISTEN", "server_listen"),
        ] {
            assert_eq!(
                unknown("", &[(name, "0.0.0.0:1")]),
                [format!(
                    "environment {name}: {key}: unknown key, did you mean \
                     `BOWERBIRD_SERVER__LISTEN`?"
                )]
            );
        }
        assert_eq!(
            unknown("", &[("BOWERBIRD_STORE__PATH", "x")]),
            ["environment BOWERBIRD_STORE__PATH: store.path: unknown key"]
        );
    }

    #[test]
    fn a_syntax_error_does_not_quote_the_file() {
        for text in [
            "tmdb:\n  api_key: hunter2\n bad: [\n",
            "tmdb: \"hunter2\n",
            "tmdb: {api_key: hunter2, api_key: hunter2",
        ] {
            let error = read_yaml(text).unwrap_err();
            assert!(!error.to_string().contains("hunter2"), "{error}");
        }
    }
}
