use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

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
const REMOVED: &[(&str, &str)] = &[(
    "backups",
    "Backups were removed; back up paths.data_dir with Bowerbird stopped, or from a \
     filesystem snapshot, and delete this section",
)];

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

    /// Join each relative path onto `data_dir` (`Path::join` keeps absolute ones), so a
    /// deployment sets one directory instead of every path.
    fn resolve_paths(&mut self, _data_dir: &Path) {}
}

/// Where a value came from, so an error points at what to fix.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Origin {
    Default,
    File(PathBuf),
    Environment(String),
    Flag(String),
}

impl fmt::Display for Origin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Default => f.write_str("default"),
            Self::File(path) => write!(f, "file {}", path.display()),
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
    file: Map<String, Value>,
    file_origin: Option<Origin>,
    overrides: Vec<Override>,
    generator: SchemaGenerator,
    claimed: BTreeMap<&'static str, (Value, Value)>,
    data_dir: PathBuf,
}

impl Settings {
    /// Reads `file` (or [`DEFAULT_FILE`] if present), the process environment and `--set`
    /// flags. Blocks on file I/O.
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
        Self::from_sources(file, environment, flags)
    }

    pub fn from_sources(
        file: Option<(&Path, &str)>,
        environment: impl IntoIterator<Item = (String, String)>,
        flags: &[String],
    ) -> Result<Self, SettingsError> {
        let mut settings = Self {
            file: Map::new(),
            file_origin: None,
            overrides: Vec::new(),
            generator: SchemaGenerator::default(),
            claimed: BTreeMap::new(),
            data_dir: PathBuf::new(),
        };
        if let Some((path, text)) = file {
            let syntax = |message: String| SettingsError::Syntax {
                path: path.to_owned(),
                message,
            };
            settings.file = match serde_saphyr::from_str::<Value>(text) {
                Ok(Value::Object(map)) => map,
                Ok(Value::Null) => Map::new(),
                Ok(_) => return Err(syntax("expected a mapping of sections".to_owned())),
                Err(error) => return Err(syntax(error.to_string())),
            };
            settings.file_origin = Some(Origin::File(path.to_owned()));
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
            settings.overrides.push(Override {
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
            settings.overrides.push(Override {
                path: key.split('.').map(str::to_owned).collect(),
                raw: raw.to_owned(),
                origin: Origin::Flag(key.to_owned()),
            });
        }
        // First, so every later section resolves its paths against it.
        let paths: PathsSettings = settings.section()?;
        settings.data_dir = paths.data_dir;
        Ok(settings)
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
        if self.claimed.contains_key(S::KEY) {
            return Err(SettingsError::Invalid {
                key: S::KEY.to_owned(),
                origin: Origin::Default,
                message: "section claimed twice".to_owned(),
            });
        }
        let schema = self.generator.subschema_for::<S>().to_value();
        let definitions = self.generator.definitions().clone();
        let mut tree = self.file.get(S::KEY).cloned().unwrap_or_else(|| json!({}));
        let overrides = self.overrides.iter().filter(|o| o.path[0] == S::KEY);
        for item in overrides {
            let path = &item.path[1..];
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
            return Err(SettingsError::Invalid {
                origin: self.origin_of(&key),
                message: (*to).to_owned(),
                key,
            });
        }
        let mut section: S = serde_path_to_error::deserialize(tree).map_err(|error| {
            let mut key = S::KEY.to_owned();
            for segment in error.path().iter() {
                if !matches!(segment, serde_path_to_error::Segment::Unknown) {
                    key = format!("{key}.{segment}");
                }
            }
            SettingsError::Invalid {
                origin: self.origin_of(&key),
                message: error.into_inner().to_string(),
                key,
            }
        })?;
        section.resolve_paths(&self.data_dir);
        let effective = serde_json::to_value(&section).map_err(|error| SettingsError::Invalid {
            key: S::KEY.to_owned(),
            origin: Origin::Default,
            message: error.to_string(),
        })?;
        self.claimed.insert(S::KEY, (effective, schema));
        Ok(section)
    }

    /// Fails on any section no crate claimed, then fixes the effective settings.
    pub fn finish(mut self) -> Result<Effective, SettingsError> {
        let given = self
            .file
            .keys()
            .chain(self.overrides.iter().map(|o| &o.path[0]));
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
        let mut properties = Map::new();
        for (key, (effective, schema)) in std::mem::take(&mut self.claimed) {
            settings.insert(key.to_owned(), effective);
            properties.insert(key.to_owned(), schema);
        }
        let origins = secrets_by_their_key(origins, &settings);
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
        })
    }

    /// Dotted key to where its value came from; keys not listed are defaults.
    fn origins(&self) -> BTreeMap<String, Origin> {
        let mut origins = BTreeMap::new();
        if let Some(origin) = &self.file_origin {
            for (key, value) in &self.file {
                leaves(key, value, &mut |key| {
                    origins.insert(key, origin.clone());
                });
            }
        }
        for item in &self.overrides {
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

/// Settings once every section is claimed: what the settings operations serve.
#[derive(Debug, Clone)]
pub struct Effective {
    pub settings: Map<String, Value>,
    pub origins: BTreeMap<String, Origin>,
    pub schema: Map<String, Value>,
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
                matches!(*field, "env" | "file")
                    && value_at(parent)
                        .and_then(Value::as_object)
                        .is_some_and(|reference| {
                            reference.len() == 1
                                && reference.get(*field).is_some_and(Value::is_string)
                        })
            });
            match secret {
                Some((parent, _)) => (parent.to_owned(), origin),
                None => (key, origin),
            }
        })
        .collect()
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
