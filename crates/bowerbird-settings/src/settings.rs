use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use bowerbird_core::ValidationError;
use schemars::generate::SchemaSettings;
use schemars::{JsonSchema, SchemaGenerator};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

use crate::PathsSettings;

/// Read when no file is named and it exists; a named file must exist.
pub const DEFAULT_FILE: &str = "settings.yaml";
const ENV_PREFIX: &str = "BOWERBIRD_";
const ENV_SEPARATOR: &str = "__";
/// Sections Bowerbird no longer has, with the message to refuse each.
const REMOVED: &[(&str, &str)] = &[
    (
        "backups",
        "Backups were removed; back up paths.data_dir with Bowerbird stopped, or from a \
         filesystem snapshot, and delete this section",
    ),
    (
        "takeover",
        "Takeover was removed; import from Radarr and Sonarr in setup, or with import_run, \
         and delete this section",
    ),
];

/// One crate's part of the settings, under its own top-level key.
///
/// Derive `Deserialize` with `#[serde(default, deny_unknown_fields)]` so a partial section
/// fills in defaults and a typo is an error. Hold secrets as [`crate::Secret`].
pub trait SettingsSection: Serialize + DeserializeOwned + JsonSchema + Default {
    /// snake_case; the environment form is its upper case, e.g. `BOWERBIRD_SERVE__LISTEN`.
    const KEY: &'static str;

    /// Keys this section no longer takes, each with where it went: a file, variable or
    /// flag that still sets one is refused with that message rather than "unknown field".
    const MOVED: &'static [(&'static str, &'static str)] = &[];

    /// Keys under this section that no operation may change, each with why: the file,
    /// environment and flags still set them.
    const LOCKED: &'static [(&'static str, &'static str)] = &[];

    /// Checks serde cannot express. Each error's `field` is the full dotted key.
    fn validate(&self) -> Vec<ValidationError> {
        Vec::new()
    }

    /// Join each relative path onto `data_dir` (`Path::join` keeps absolute ones), so a
    /// deployment sets one directory instead of every path.
    fn resolve_paths(&mut self, _data_dir: &Path) {}
}

/// Saved settings live here, under `paths.data_dir`.
pub const SAVED_FILE: &str = "settings.saved.yaml";

/// Where a value came from, so an error points at what to fix.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Origin {
    Default,
    File(PathBuf),
    /// Saved through `settings_save`.
    Saved(PathBuf),
    Environment(String),
    Flag(String),
}

impl fmt::Display for Origin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Default => f.write_str("default"),
            Self::File(path) => write!(f, "file {}", path.display()),
            Self::Saved(path) => write!(f, "saved {}", path.display()),
            Self::Environment(name) => write!(f, "environment {name}"),
            Self::Flag(key) => write!(f, "flag --set {key}"),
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
    #[error("reading {}: {error}", path.display())]
    Read { path: PathBuf, error: io::Error },
    #[error("{}: {message}", path.display())]
    Syntax { path: PathBuf, message: String },
    #[error("{key} (from {origin}): {message}")]
    Invalid {
        key: String,
        origin: Origin,
        message: String,
    },
}

/// An environment variable or flag, kept raw until its section's schema gives it a type.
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
    data_dir: PathBuf,
}

/// What a section is built from, kept so a save can build every section again.
#[derive(Debug, Clone, Default)]
struct Sources {
    file: Map<String, Value>,
    file_origin: Option<Origin>,
    /// Over the file, under the environment and flags.
    saved: Map<String, Value>,
    /// Where saves go; none for settings that are only defaults.
    saved_path: Option<PathBuf>,
    overrides: Vec<Override>,
    /// Each section claimed after `paths`, in claim order.
    claims: Vec<Claim>,
}

type Claim = fn(&mut Settings) -> Result<(), Vec<SettingsError>>;

fn claim<S: SettingsSection>(settings: &mut Settings) -> Result<(), Vec<SettingsError>> {
    settings.claim::<S>().map(drop)
}

#[derive(Debug)]
struct Claimed {
    /// With paths resolved: what the process runs with.
    effective: Value,
    /// As set, before paths resolve: what a page edits.
    configured: Value,
    default: Value,
    schema: Value,
    locked: &'static [(&'static str, &'static str)],
}

impl Settings {
    /// Reads `file` (or [`DEFAULT_FILE`] if present), the process environment, `--set`
    /// flags and the saved settings in `paths.data_dir`. Blocks on file I/O.
    pub fn load(file: Option<&Path>, flags: &[String]) -> Result<Self, SettingsError> {
        let (path, named) = match file {
            Some(path) => (path, true),
            None => (Path::new(DEFAULT_FILE), false),
        };
        let text = match fs::read_to_string(path) {
            Ok(text) => Some(text),
            Err(error) if !named && error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => {
                return Err(SettingsError::Read {
                    path: path.to_owned(),
                    error,
                });
            }
        };
        let file = text.as_deref().map(|text| (path, text));
        // Non-UTF-8 variables are skipped: `vars()` would panic on them, and none can name a setting.
        let environment = std::env::vars_os().filter_map(|(name, value)| {
            Some((name.into_string().ok()?, value.into_string().ok()?))
        });
        let mut settings = Self::from_sources(file, environment, flags)?;
        settings.read_saved()?;
        Ok(settings)
    }

    pub fn from_sources(
        file: Option<(&Path, &str)>,
        environment: impl IntoIterator<Item = (String, String)>,
        flags: &[String],
    ) -> Result<Self, SettingsError> {
        let mut sources = Sources::default();
        if let Some((path, text)) = file {
            sources.file = parse_map(path, text)?;
            sources.file_origin = Some(Origin::File(path.to_owned()));
        }
        let mut environment: Vec<(String, String)> = environment
            .into_iter()
            .filter(|(name, _)| {
                name.strip_prefix(ENV_PREFIX)
                    .is_some_and(|rest| rest.contains(ENV_SEPARATOR))
            })
            .collect();
        environment.sort();
        for (name, raw) in environment {
            let path: Vec<String> = name[ENV_PREFIX.len()..]
                .split(ENV_SEPARATOR)
                .map(str::to_lowercase)
                .collect();
            sources.overrides.push(Override {
                path,
                raw,
                origin: Origin::Environment(name),
            });
        }
        for flag in flags {
            let Some((key, raw)) = flag.split_once('=') else {
                return Err(SettingsError::Invalid {
                    key: flag.clone(),
                    origin: Origin::Flag(flag.clone()),
                    message: "expected section.key=value".to_owned(),
                });
            };
            sources.overrides.push(Override {
                path: key.split('.').map(str::to_owned).collect(),
                raw: raw.to_owned(),
                origin: Origin::Flag(key.to_owned()),
            });
        }
        Self::claim_paths(sources)
    }

    fn claim_paths(sources: Sources) -> Result<Self, SettingsError> {
        let mut settings = Self {
            sources,
            generator: SchemaGenerator::default(),
            claimed: BTreeMap::new(),
            data_dir: PathBuf::new(),
        };
        // First, so every later section resolves its paths against it.
        let paths: PathsSettings = settings.section()?;
        settings.data_dir = paths.data_dir;
        Ok(settings)
    }

    /// Reads [`SAVED_FILE`] under `paths.data_dir`, if it is there, and saves go to it.
    /// Blocks on file I/O.
    pub fn read_saved(&mut self) -> Result<(), SettingsError> {
        let path = self.data_dir.join(SAVED_FILE);
        match fs::read_to_string(&path) {
            Ok(text) => {
                let mut saved = parse_map(&path, &text)?;
                // It lives under data_dir, so it cannot move it.
                saved.remove(PathsSettings::KEY);
                self.sources.saved = saved;
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(SettingsError::Read { path, error }),
        }
        self.sources.saved_path = Some(path);
        Ok(())
    }

    /// No file, environment or flags: every section at its defaults, with `data_dir` `.`.
    /// For the schema only; nothing here reflects the deployment.
    pub fn defaults() -> Result<Self, SettingsError> {
        Self::from_sources(None, [], &[])
    }

    /// `paths.data_dir`, which relative paths in every section resolve against.
    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    /// Claims section `S`: its merged, typed value. Call once per section, before
    /// [`Settings::finish`].
    pub fn section<S: SettingsSection>(&mut self) -> Result<S, SettingsError> {
        self.claim::<S>().map_err(|mut errors| errors.remove(0))
    }

    /// [`Self::section`] with every error, never none.
    fn claim<S: SettingsSection>(&mut self) -> Result<S, Vec<SettingsError>> {
        if self.claimed.contains_key(S::KEY) {
            return Err(vec![SettingsError::Invalid {
                key: S::KEY.to_owned(),
                origin: Origin::Default,
                message: "section claimed twice".to_owned(),
            }]);
        }
        if S::KEY != PathsSettings::KEY {
            self.sources.claims.push(claim::<S>);
        }
        let schema = self.generator.subschema_for::<S>().to_value();
        let definitions = self.generator.definitions().clone();
        let mut tree = self
            .sources
            .file
            .get(S::KEY)
            .cloned()
            .unwrap_or_else(|| json!({}));
        // A key set inside a section the file leaves out starts from the default around it,
        // so `limit.burst` alone does not lose `limit.per_minute`.
        let default = serde_json::to_value(S::default()).unwrap_or(Value::Null);
        if let Some(saved) = self.sources.saved.get(S::KEY) {
            let mut paths = Vec::new();
            leaf_paths(saved, &mut Vec::new(), &mut paths);
            for path in &paths {
                fill_parents(&mut tree, &default, path);
            }
            merge(&mut tree, saved.clone());
        }
        let overrides = self
            .sources
            .overrides
            .iter()
            .filter(|o| o.path[0] == S::KEY);
        for item in overrides {
            let path = &item.path[1..];
            fill_parents(&mut tree, &default, path);
            let value = if wants_string(&schema, &definitions, path) {
                Value::String(item.raw.clone())
            } else {
                serde_saphyr::from_str(&item.raw)
                    .unwrap_or_else(|_| Value::String(item.raw.clone()))
            };
            set(&mut tree, path, value);
        }
        if let Some((moved, to)) = S::MOVED.iter().find(|(key, _)| tree.get(key).is_some()) {
            let key = format!("{}.{moved}", S::KEY);
            return Err(vec![SettingsError::Invalid {
                origin: self.origin_of(&key),
                message: (*to).to_owned(),
                key,
            }]);
        }
        let mut section: S = serde_path_to_error::deserialize(tree).map_err(|error| {
            let mut key = S::KEY.to_owned();
            for segment in error.path().iter() {
                if !matches!(segment, serde_path_to_error::Segment::Unknown) {
                    key = format!("{key}.{segment}");
                }
            }
            vec![SettingsError::Invalid {
                origin: self.origin_of(&key),
                message: error.into_inner().to_string(),
                key,
            }]
        })?;
        let invalid: Vec<SettingsError> = section
            .validate()
            .into_iter()
            .map(|error| SettingsError::Invalid {
                origin: self.origin_of(&error.field),
                key: error.field,
                message: error.message,
            })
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
        section.resolve_paths(&self.data_dir);
        let effective = value(&section)?;
        self.claimed.insert(
            S::KEY,
            Claimed {
                effective,
                configured,
                default,
                schema,
                locked: S::LOCKED,
            },
        );
        Ok(section)
    }

    /// Fails on any section no crate claimed, then fixes the effective settings.
    pub fn finish(mut self) -> Result<Effective, SettingsError> {
        let given = self
            .sources
            .file
            .keys()
            .chain(self.sources.saved.keys())
            .chain(self.sources.overrides.iter().map(|o| &o.path[0]));
        for key in given {
            if let Some((_, removed)) = REMOVED.iter().find(|(name, _)| name == key) {
                return Err(SettingsError::Invalid {
                    key: key.clone(),
                    origin: self.origin_of(key),
                    message: (*removed).to_owned(),
                });
            }
            if !self.claimed.contains_key(key.as_str()) {
                let known: Vec<&str> = self.claimed.keys().copied().collect();
                return Err(SettingsError::Invalid {
                    key: key.clone(),
                    origin: self.origin_of(key),
                    message: format!("unknown section; known: {}", known.join(", ")),
                });
            }
        }
        let origins = self.origins();
        let mut settings = Map::new();
        let mut configured = Map::new();
        let mut defaults = Map::new();
        let mut properties = Map::new();
        let mut locked = BTreeMap::new();
        for (key, claimed) in std::mem::take(&mut self.claimed) {
            settings.insert(key.to_owned(), claimed.effective);
            configured.insert(key.to_owned(), claimed.configured);
            defaults.insert(key.to_owned(), claimed.default);
            properties.insert(key.to_owned(), claimed.schema);
            for (inner, why) in claimed.locked {
                locked.insert(format!("{key}.{inner}"), (*why).to_owned());
            }
        }
        // Saved values could not move what `paths` decides.
        locked.insert(
            "paths.data_dir".to_owned(),
            "holds the saved settings".to_owned(),
        );
        let origins = secrets_by_their_key(origins, &settings);
        for (key, origin) in &origins {
            if matches!(origin, Origin::Environment(_) | Origin::Flag(_)) {
                locked.insert(key.clone(), format!("set by {origin}"));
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
        Ok(Effective {
            settings,
            origins,
            schema,
            configured,
            defaults,
            locked,
            sources: self.sources,
        })
    }

    /// Dotted key to where its value came from; keys not listed are defaults.
    fn origins(&self) -> BTreeMap<String, Origin> {
        let mut origins = BTreeMap::new();
        if let Some(origin) = &self.sources.file_origin {
            for (key, value) in &self.sources.file {
                leaves(key, value, &mut |key| {
                    origins.insert(key, origin.clone());
                });
            }
        }
        if let Some(path) = &self.sources.saved_path {
            let origin = Origin::Saved(path.clone());
            for (key, value) in &self.sources.saved {
                leaves(key, value, &mut |key| {
                    let inside = format!("{key}.");
                    origins.retain(|k: &String, _| !k.starts_with(&inside));
                    origins.insert(key, origin.clone());
                });
            }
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

fn parse_map(path: &Path, text: &str) -> Result<Map<String, Value>, SettingsError> {
    let syntax = |message: String| SettingsError::Syntax {
        path: path.to_owned(),
        message,
    };
    match serde_saphyr::from_str::<Value>(text) {
        Ok(Value::Object(map)) => Ok(map),
        Ok(Value::Null) => Ok(Map::new()),
        Ok(_) => Err(syntax("expected a mapping of sections".to_owned())),
        Err(error) => Err(syntax(error.to_string())),
    }
}

fn leaf_paths(value: &Value, at: &mut Vec<String>, out: &mut Vec<Vec<String>>) {
    match value {
        Value::Object(map) if !map.is_empty() => {
            for (key, inner) in map {
                at.push(key.clone());
                leaf_paths(inner, at, out);
                at.pop();
            }
        }
        _ => out.push(at.clone()),
    }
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

/// `over` into `tree`, key by key; anything but two mappings is replaced whole.
fn merge(tree: &mut Value, over: Value) {
    match (tree, over) {
        (Value::Object(tree), Value::Object(over)) => {
            for (key, value) in over {
                match tree.get_mut(&key) {
                    Some(inner) => merge(inner, value),
                    None => {
                        tree.insert(key, value);
                    }
                }
            }
        }
        (tree, over) => *tree = over,
    }
}

/// Settings once every section is claimed: what the settings operations serve.
#[derive(Debug, Clone)]
pub struct Effective {
    pub settings: Map<String, Value>,
    pub origins: BTreeMap<String, Origin>,
    pub schema: Map<String, Value>,
    /// As set, before paths resolve against `data_dir`.
    pub configured: Map<String, Value>,
    pub defaults: Map<String, Value>,
    /// Dotted key to why no operation may change it or anything under it.
    pub locked: BTreeMap<String, String>,
    sources: Sources,
}

impl Effective {
    pub fn saved(&self) -> &Map<String, Value> {
        &self.sources.saved
    }

    pub fn saved_path(&self) -> Option<&Path> {
        self.sources.saved_path.as_deref()
    }

    /// Every section built again from the same file, environment and flags over `saved`:
    /// what the next start would run with, or every error it would stop on. Blocks on
    /// reading secret files.
    pub fn with_saved(&self, saved: Map<String, Value>) -> Result<Self, Vec<SettingsError>> {
        let mut sources = self.sources.clone();
        sources.saved = saved;
        let claims = std::mem::take(&mut sources.claims);
        let mut settings = Settings::claim_paths(sources).map_err(|error| vec![error])?;
        let mut errors = Vec::new();
        for claim in claims {
            if let Err(mut more) = claim(&mut settings) {
                errors.append(&mut more);
            }
        }
        if !errors.is_empty() {
            return Err(errors);
        }
        settings.finish().map_err(|error| vec![error])
    }
}

/// A secret's reference (`{env: NAME}`) is one value: its origin goes under the secret's
/// key, `x.api_key`, not the reference's `x.api_key.env`.
fn secrets_by_their_key(
    origins: BTreeMap<String, Origin>,
    settings: &Map<String, Value>,
) -> BTreeMap<String, Origin> {
    let value_at = |key: &str| {
        let mut segments = key.split('.');
        let first = settings.get(segments.next()?)?;
        segments.try_fold(first, |value, segment| value.get(segment))
    };
    origins
        .into_iter()
        .map(|(key, origin)| {
            let secret = key.rsplit_once('.').filter(|(parent, field)| {
                value_at(parent)
                    .and_then(secret_reference)
                    .is_some_and(|kind| kind == *field)
            });
            match secret {
                Some((parent, _)) => (parent.to_owned(), origin),
                None => (key, origin),
            }
        })
        .collect()
}

/// `env` or `file` when `value` is a secret's reference, `{env: NAME}` or `{file: PATH}`.
pub(crate) fn secret_reference(value: &Value) -> Option<&str> {
    let map = value.as_object().filter(|map| map.len() == 1)?;
    let (kind, name) = map.iter().next()?;
    (matches!(kind.as_str(), "env" | "file") && name.is_string()).then_some(kind.as_str())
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
    use crate::Secret;

    #[derive(Debug, Serialize, Deserialize, JsonSchema, PartialEq)]
    #[serde(default, deny_unknown_fields)]
    struct ServeSettings {
        listen: SocketAddr,
        name: String,
        workers: u32,
        password: Option<Secret>,
    }

    impl Default for ServeSettings {
        fn default() -> Self {
            Self {
                listen: SocketAddr::from(([127, 0, 0, 1], 7979)),
                name: "bird".to_owned(),
                workers: 1,
                password: None,
            }
        }
    }

    impl SettingsSection for ServeSettings {
        const KEY: &'static str = "serve";
    }

    fn settings(file: &str, env: &[(&str, &str)], flags: &[&str]) -> Settings {
        let env = env.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned()));
        let flags: Vec<String> = flags.iter().map(|f| (*f).to_owned()).collect();
        Settings::from_sources(Some((Path::new("s.yaml"), file)), env, &flags).unwrap()
    }

    #[test]
    fn later_sources_win() {
        let mut s = settings(
            "serve:\n  listen: 0.0.0.0:1\n  name: file\n  workers: 2\n",
            &[
                ("BOWERBIRD_SERVE__NAME", "123"),
                ("BOWERBIRD_SERVE__WORKERS", "3"),
                ("BOWERBIRD_SERVER", "not a setting"),
            ],
            &["serve.workers=4"],
        );
        let serve: ServeSettings = s.section().unwrap();
        assert_eq!(serve.listen, SocketAddr::from(([0, 0, 0, 0], 1)));
        assert_eq!(serve.name, "123", "string fields stay strings");
        assert_eq!(serve.workers, 4);
        let effective = s.finish().unwrap();
        assert_eq!(
            effective.origins["serve.name"],
            Origin::Environment("BOWERBIRD_SERVE__NAME".to_owned())
        );
        assert_eq!(
            effective.origins["serve.listen"],
            Origin::File(PathBuf::from("s.yaml"))
        );
        assert_eq!(
            effective.origins["serve.workers"],
            Origin::Flag("serve.workers".to_owned())
        );
        assert_eq!(effective.settings["serve"]["workers"], json!(4));
        assert!(effective.schema["properties"]["serve"].is_object());
    }

    #[test]
    fn errors_name_key_and_origin() {
        let error = |file: &str, env: &[(&str, &str)], flags: &[&str]| {
            settings(file, env, flags)
                .section::<ServeSettings>()
                .unwrap_err()
                .to_string()
        };
        assert!(
            error("serve:\n  workers: x\n", &[], &[])
                .starts_with("serve.workers (from file s.yaml)"),
            "{}",
            error("serve:\n  workers: x\n", &[], &[])
        );
        let message = error("", &[("BOWERBIRD_SERVE__LISTEN", "nope")], &[]);
        assert!(
            message.starts_with("serve.listen (from environment BOWERBIRD_SERVE__LISTEN)"),
            "{message}"
        );
        let message = error("", &[], &["serve.typo=1"]);
        assert!(message.contains("flag --set serve.typo"), "{message}");
        let message = error("", &[], &["serve.password.env=BOWERBIRD_TEST_UNSET"]);
        assert!(
            message.starts_with("serve.password (from flag --set serve.password.env)"),
            "{message}"
        );
    }

    #[test]
    fn unclaimed_sections_fail() {
        let mut s = settings("serve: {}\nstore: {}\n", &[], &[]);
        s.section::<ServeSettings>().unwrap();
        let message = s.finish().unwrap_err().to_string();
        assert!(message.starts_with("store (from file s.yaml)"), "{message}");
        let message = settings("backups:\n  keep: 3\n", &[], &[])
            .finish()
            .unwrap_err()
            .to_string();
        assert!(message.contains("Backups were removed"), "{message}");
        let message = settings("takeover: {sonarr: {}}\n", &[], &[])
            .finish()
            .unwrap_err()
            .to_string();
        assert!(message.contains("import_run"), "{message}");
    }

    #[test]
    fn relative_paths_resolve_against_data_dir() {
        #[derive(Debug, Default, Serialize, Deserialize, JsonSchema)]
        #[serde(default, deny_unknown_fields)]
        struct StoreSettings {
            path: PathBuf,
            absolute: PathBuf,
        }
        impl SettingsSection for StoreSettings {
            const KEY: &'static str = "store";
            fn resolve_paths(&mut self, data_dir: &Path) {
                self.path = data_dir.join(&self.path);
                self.absolute = data_dir.join(&self.absolute);
            }
        }
        let mut s = settings(
            "store:\n  path: s.db\n  absolute: /elsewhere/s.db\n",
            &[("BOWERBIRD_PATHS__DATA_DIR", "/data")],
            &[],
        );
        let store: StoreSettings = s.section().unwrap();
        assert_eq!(store.path, PathBuf::from("/data/s.db"));
        assert_eq!(store.absolute, PathBuf::from("/elsewhere/s.db"));
        let effective = s.finish().unwrap();
        assert_eq!(effective.settings["paths"]["data_dir"], json!("/data"));
        assert_eq!(effective.settings["store"]["path"], json!("/data/s.db"));
    }

    #[test]
    fn absent_section_is_default() {
        let mut s = settings("", &[], &[]);
        assert_eq!(
            s.section::<ServeSettings>().unwrap(),
            ServeSettings::default()
        );
    }
}
