use std::any::Any;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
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
    Field, Own, UnknownKey, closest, drop_secret_values, drop_unknown, fields_of, own_in_group,
    text_errors,
};

/// In the config folder: the one settings file, read at start and rewritten by `settings_save`.
pub const SETTINGS_FILE: &str = "settings.yaml";

/// What a feature that is on lacks. The save that causes it is refused. A start goes on, since
/// a person can edit the file: the feature stays off, and a `setting_needed` Warning names `key`.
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
    /// snake_case.
    const KEY: &'static str;

    /// Keys under this section a start needs a value for: one it guesses wrong does harm.
    const REQUIRED: &'static [&'static str] = &[];

    /// Keys a save restarts `serve` for, each with why, in at most 60 characters. A save of
    /// any other key applies at once through [`Live`].
    const RESTART: &'static [(&'static str, &'static str)] = &[];

    /// Whether a person sees and saves it. One that is not shown is on no page, and only
    /// [`SavedSettings::keep`](crate::SavedSettings::keep) writes it.
    const SHOWN: bool = true;

    /// Checks serde cannot express. Each error's `field` is the full dotted key. Each refuses the
    /// start too, so a key that is only missing goes in [`Self::needs`].
    fn validate(&self) -> Vec<ValidationError> {
        Vec::new()
    }

    /// Checks only a save makes, given the section it replaces: for a value that must not refuse
    /// the start where the file has it already.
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

#[derive(Debug, thiserror::Error)]
pub enum SettingsError {
    #[error(transparent)]
    File(#[from] FileError),
    #[error("config/{SETTINGS_FILE}: {key}: {message}")]
    Invalid { key: String, message: String },
}

/// The file, before and while sections are claimed; [`Effective`] is the result.
#[derive(Debug)]
pub struct Settings {
    sources: Sources,
    generator: SchemaGenerator,
    claimed: BTreeMap<&'static str, Claimed>,
    errors: Vec<SettingsError>,
    unknown: Vec<UnknownKey>,
    /// Every key a claimed section has, dotted, but a list's or a map's inner ones.
    known: Vec<String>,
    not_secret_names: BTreeSet<String>,
}

/// What a section is built from, kept so a save can build every section again.
#[derive(Debug, Clone)]
struct Sources {
    /// The sections as the file has them.
    file: Map<String, Value>,
    files: ConfigFiles,
    /// Each section claimed, in claim order.
    claims: Vec<Claim>,
    /// Secrets whose set names fill Secret fields left empty.
    secrets: Option<Secrets>,
}

#[derive(Debug)]
struct Claimed {
    /// As set: what a page edits.
    configured: Value,
    default: Value,
    schema: Value,
    restarts: &'static [(&'static str, &'static str)],
    shown: bool,
    needs: Vec<Need>,
    built: Built,
}

/// The sections of [`SETTINGS_FILE`]. Blocks.
pub(crate) fn read_sections(files: &ConfigFiles) -> Result<Map<String, Value>, FileError> {
    let content = files.read(SETTINGS)?;
    Ok((content.items.get(SETTINGS).and_then(Value::as_object)).map_or_else(Map::new, Map::clone))
}

impl Settings {
    /// Reads [`SETTINGS_FILE`]. One that cannot be read holds nothing here:
    /// [`ConfigFiles::upgrades`] says why. Blocks on file I/O.
    pub fn load(files: &ConfigFiles) -> Self {
        Self::from_sections(files, read_sections(files).unwrap_or_default())
    }

    /// [`Self::load`] from `file`, the sections of [`SETTINGS_FILE`].
    pub(crate) fn from_sections(files: &ConfigFiles, file: Map<String, Value>) -> Self {
        Self::of(Sources {
            file,
            files: files.clone(),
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
            not_secret_names: BTreeSet::new(),
        }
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

    /// Each key that no section has, once all are claimed. A start with one is refused.
    pub fn unknown_keys(&self) -> Vec<SettingsError> {
        let mut unknown = self.unknown.clone();
        for (section, value) in &self.sources.file {
            // One that an error keeps from being claimed is known too.
            if !self.known.contains(section) {
                leaves(section, value, &mut |key| {
                    unknown.push(UnknownKey { key, like: None });
                });
            }
        }
        let known = || self.known.iter().map(String::as_str);
        (unknown.into_iter())
            .map(|mut unknown| {
                let like = unknown.like.take();
                unknown.like = like.or_else(|| closest(&unknown.key, known()).map(str::to_owned));
                SettingsError::Invalid {
                    message: unknown.message(),
                    key: unknown.key,
                }
            })
            .collect()
    }

    /// `S` from the file, with every error, never none.
    fn build<S: SettingsSection>(&mut self) -> Result<Arc<S>, Vec<SettingsError>> {
        if self.claimed.contains_key(S::KEY) {
            return Err(vec![SettingsError::Invalid {
                key: S::KEY.to_owned(),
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
        self.known.push(S::KEY.to_owned());
        known_keys(&fields, &mut self.known);
        (self.unknown).extend(drop_unknown(&fields, S::KEY, &mut tree));
        let mut missing: Vec<SettingsError> = (S::REQUIRED.iter())
            .filter(|key| tree.get(**key).is_none())
            .map(|key| {
                let key = format!("{}.{key}", S::KEY);
                let field = fields.iter().find(|field| field.key == key);
                let expects = field.map(|field| format!(", expects {}", field.expects));
                SettingsError::Invalid {
                    key,
                    message: format!("missing{}", expects.unwrap_or_default()),
                }
            })
            .collect();
        let own = format!("{}.", S::KEY);
        let is_name = |raw: &str| raw.starts_with(&own) && SecretName::try_new(raw).is_ok();
        let not_names = drop_secret_values(&fields, S::KEY, &mut tree, &is_name);
        self.not_secret_names.extend(not_names.iter().cloned());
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
                    message: format!("not a secret's name under {own}"),
                    key: key.clone(),
                })
                .collect();
            errors.push(SettingsError::Invalid {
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
                restarts: S::RESTART,
                shown: S::SHOWN,
                needs,
                built: Arc::clone(&section) as Built,
            },
        );
        Ok(section)
    }

    /// Fixes the settings once every section is claimed.
    pub fn finish(mut self) -> Effective {
        let mut configured = Map::new();
        let mut defaults = Map::new();
        let mut properties = Map::new();
        let mut restarts = BTreeMap::new();
        let mut sections = BTreeMap::new();
        let mut needs = Vec::new();
        for (key, claimed) in std::mem::take(&mut self.claimed) {
            sections.insert(key, claimed.built);
            if !claimed.shown {
                continue;
            }
            configured.insert(key.to_owned(), claimed.configured);
            defaults.insert(key.to_owned(), claimed.default);
            properties.insert(key.to_owned(), claimed.schema);
            needs.extend(claimed.needs);
            for (inner, why) in claimed.restarts {
                restarts.insert(format!("{key}.{inner}"), (*why).to_owned());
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
            schema,
            configured,
            defaults,
            restarts,
            not_secret_names: self.not_secret_names,
            needs,
            sections,
            sources: self.sources,
        }
    }
}

fn known_keys(fields: &[Field], known: &mut Vec<String>) {
    for field in fields {
        known.push(field.key.clone());
        known_keys(&field.fields, known);
    }
}

/// The error names a line and never quotes it: the file may hold a secret typed in by hand.
pub(crate) fn read_yaml(text: &str) -> Result<Value, serde_saphyr::Error> {
    let options = serde_saphyr::options! { with_snippet: false };
    serde_saphyr::from_str_with_options(text, options)
}

/// Settings once every section is claimed: what `settings_get` serves and a save builds on.
#[derive(Debug, Clone)]
pub struct Effective {
    /// This, `configured` and `defaults` leave out a section that is not
    /// [`SHOWN`](SettingsSection::SHOWN).
    pub schema: Map<String, Value>,
    /// As set.
    pub configured: Map<String, Value>,
    pub defaults: Map<String, Value>,
    /// Dotted key to why a save that changes it, or anything under it, restarts `serve`.
    pub restarts: BTreeMap<String, String>,
    /// Secret fields holding no Secret name under their section: most likely a value typed
    /// in (invariant 6). Logged at start by key alone and left out; the next save writes the
    /// file without them.
    pub not_secret_names: BTreeSet<String>,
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

    /// The sections of `file` that are [`SHOWN`](SettingsSection::SHOWN), then those that are not.
    pub(crate) fn split(
        &self,
        file: Map<String, Value>,
    ) -> (Map<String, Value>, Map<String, Value>) {
        (file.into_iter()).partition(|(key, _)| {
            self.configured.contains_key(key) || !self.sections.contains_key(&**key)
        })
    }

    pub(crate) fn files(&self) -> &ConfigFiles {
        &self.sources.files
    }

    /// Every section built again from `file`: what the next start would run with, or every
    /// error it would stop on. Blocks on reading secret files.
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
        errors.append(&mut settings.unknown_keys());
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

#[cfg(test)]
mod tests {
    use schemars::JsonSchema;
    use serde::Deserialize;

    use super::*;
    use crate::config::KindFile;

    #[derive(Debug, Serialize, Deserialize, JsonSchema, PartialEq)]
    #[serde(default, deny_unknown_fields)]
    struct ServerSettings {
        name: String,
        workers: u32,
    }

    impl Default for ServerSettings {
        fn default() -> Self {
            Self {
                name: "bird".to_owned(),
                workers: 1,
            }
        }
    }

    impl SettingsSection for ServerSettings {
        const KEY: &'static str = "server";
    }

    fn settings(file: &str) -> Settings {
        let files = KindFile::settings(&[], json!({}));
        let files = ConfigFiles::new("/config".into(), vec![files]);
        let file = match read_yaml(file).unwrap() {
            Value::Object(sections) => sections,
            _ => Map::new(),
        };
        Settings::from_sections(&files, file)
    }

    fn errors<S: SettingsSection>(file: &str) -> Vec<String> {
        let mut settings = settings(file);
        settings.section::<S>();
        settings.errors().iter().map(ToString::to_string).collect()
    }

    #[test]
    fn a_section_takes_the_files_values_over_its_defaults() {
        let mut s = settings("server:\n  workers: 2\n");
        let server = s.section::<ServerSettings>().get();
        assert_eq!((server.name.as_str(), server.workers), ("bird", 2));
        let effective = s.finish();
        assert_eq!(effective.configured["server"]["workers"], json!(2));
        assert_eq!(effective.defaults["server"]["workers"], json!(1));
        assert!(effective.schema["properties"]["server"].is_object());
    }

    #[test]
    fn a_required_key_is_set_by_the_file_or_refuses_the_start() {
        #[derive(Debug, Default, Serialize, Deserialize, JsonSchema)]
        #[serde(default, deny_unknown_fields)]
        struct Run {
            mode: String,
        }
        impl SettingsSection for Run {
            const KEY: &'static str = "run";
            const REQUIRED: &'static [&'static str] = &["mode"];
        }
        assert_eq!(errors::<Run>("run:\n  mode: a\n"), Vec::<String>::new());
        for file in ["", "run: {}\n", "run:\n  moed: a\n"] {
            assert_eq!(
                errors::<Run>(file),
                ["config/settings.yaml: run.mode: missing, expects text"],
                "{file}"
            );
        }
    }

    #[test]
    fn a_refused_value_is_not_in_the_error() {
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
        assert_eq!(
            errors::<LogSettings>("log:\n  level: hunter2-token\n"),
            ["config/settings.yaml: log.level: expected one of `info`, `debug`, `warn`"]
        );
        assert_eq!(
            errors::<LogSettings>("log:\n  lines: hunter2-token\n"),
            ["config/settings.yaml: log.lines: expected u32"]
        );
    }

    #[test]
    fn an_unknown_key_is_an_error_with_the_closest() {
        let unknown = |file: &str| -> Vec<String> {
            let mut s = settings(file);
            s.section::<ServerSettings>();
            s.unknown_keys().iter().map(ToString::to_string).collect()
        };
        assert_eq!(unknown("server:\n  name: file\n"), Vec::<String>::new());
        assert_eq!(
            unknown("server:\n  nmae: x\n  zzzzzz: 1\nstore: {}\n"),
            [
                "config/settings.yaml: server.nmae: unknown key, did you mean `server.name`?",
                "config/settings.yaml: server.zzzzzz: unknown key",
                "config/settings.yaml: store: unknown key",
            ]
        );
    }

    #[test]
    fn a_text_of_more_than_one_line_or_too_long_refuses_the_start() {
        let named = |name: &str| errors::<ServerSettings>(&format!("server:\n  name: {name}\n"));
        assert!(named("\"a\\nb\"")[0].contains("server.name"));
        let long = "a".repeat(1_001);
        let refused = named(&long);
        assert!(refused[0].contains("server.name") && !refused[0].contains(&long));
        assert_eq!(named(&long[1..]), Vec::<String>::new());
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
