//! The Placement script: which Root a Title's files go to.

use std::path::PathBuf;
use std::sync::Arc;

use bowerbird_core::id::RootId;
use bowerbird_core::{KindReceiver, Library, Tag, Title, ValidationError};
use bowerbird_script::{Script, ScriptError, ScriptHost};
use schemars::JsonSchema;
use serde::Serialize;
use serde_json::Value;

use crate::own_folders::OwnFolders;

const FUNCTION: &str = "place";

/// Chooses a Root for a Title from the one Library's Config. Cheap to clone.
#[derive(Clone)]
pub struct PlacementScript {
    scripts: Arc<ScriptHost>,
    libraries: KindReceiver<Library>,
    own_folders: OwnFolders,
}

/// Where a Title's files go, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct RootChoice {
    pub root_id: RootId,
    /// The Root's absolute path.
    pub path: PathBuf,
    pub reason: String,
    /// The Title's files are already in this Root, so it stays here whatever the script says.
    pub already_there: bool,
    /// Set when the script failed or named no Root there is: the Title went to the default
    /// Root instead, and this says what went wrong.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub defaulted: Option<String>,
}

/// What the script sees, as variables.
#[derive(Debug, Serialize)]
struct ScriptVars<'a> {
    tags: &'a [Tag],
    kind: &'a str,
    year: Option<u16>,
    title: &'a str,
}

impl PlacementScript {
    pub fn new(scripts: &Arc<ScriptHost>, libraries: KindReceiver<Library>) -> Self {
        Self {
            scripts: Arc::clone(scripts),
            libraries,
            own_folders: OwnFolders::default(),
        }
    }

    /// The folders no Root may overlap; none unless given.
    pub fn with_own_folders(self, own_folders: OwnFolders) -> Self {
        Self {
            own_folders,
            ..self
        }
    }

    pub fn own_folders(&self) -> &OwnFolders {
        &self.own_folders
    }

    /// The one Library, as Config holds it now.
    pub fn library(&self) -> Option<Library> {
        Library::of(&self.libraries.borrow()).cloned()
    }

    /// The Root for `title`. A Title with files already in a Root (`current`) stays there,
    /// so a show never splits across Roots when its Tags change. `None` without a Library.
    /// CPU-bound up to the script's wall-time limit.
    pub fn choose(&self, title: &Title, current: Option<&RootId>) -> Option<RootChoice> {
        let library = self.library()?;
        Some(choose(&self.scripts, &library, title, current))
    }
}

/// For `Config::kind_validated`: a script that does not compile, or a Root overlapping
/// `own_folders` or another Root, is refused at load and plan time.
pub fn validate_library(
    scripts: &Arc<ScriptHost>,
    own_folders: &OwnFolders,
) -> impl Fn(&Library) -> Vec<ValidationError> + Send + Sync + 'static {
    let scripts = Arc::clone(scripts);
    let own_folders = own_folders.clone();
    move |library: &Library| {
        let mut errors = own_folders.validate(library);
        if let Err(error) = compile(&scripts, &library.placement_script) {
            errors.push(ValidationError::new("placement_script", error.to_string()));
        }
        errors
    }
}

pub fn choose(
    scripts: &ScriptHost,
    library: &Library,
    title: &Title,
    current: Option<&RootId>,
) -> RootChoice {
    let choice = |root_id: &RootId, reason: String, defaulted: Option<String>| RootChoice {
        already_there: current == Some(root_id),
        root_id: root_id.clone(),
        path: library
            .root(root_id)
            .map(|root| root.path.clone())
            .unwrap_or_default(),
        reason,
        defaulted,
    };
    let default = &library.default_root;
    if let Some(current) = current.filter(|id| library.root(id).is_some()) {
        return choice(
            current,
            format!("its files are already in Root {current}"),
            None,
        );
    }
    if library.placement_script.trim().is_empty() {
        return choice(
            default,
            "no Placement script: the default Root".into(),
            None,
        );
    }
    let named = compile(scripts, &library.placement_script).and_then(|script| {
        let vars = ScriptVars {
            tags: &title.tags,
            kind: title.kind.as_str(),
            year: title.year,
            title: &title.name,
        };
        scripts.call::<_, Value>(&script, FUNCTION, &vars)
    });
    let failed = match named {
        Ok(Value::Null) => {
            return choice(
                default,
                "the Placement script named no Root: the default".into(),
                None,
            );
        }
        Ok(Value::String(name)) => {
            let id = RootId::new(name);
            if library.root(&id).is_some() {
                return choice(&id, "the Placement script chose it".into(), None);
            }
            format!("the Placement script named Root {id}, which does not exist")
        }
        Ok(other) => format!("the Placement script returned {other}, not a Root's name"),
        Err(error) => format!("the Placement script failed: {error}"),
    };
    choice(default, format!("{failed}: the default Root"), Some(failed))
}

/// The person writes a switch; the script host wants an entry function, so the facts become
/// variables in front of it. On the first line, so error positions match the source's lines.
fn compile(scripts: &ScriptHost, source: &str) -> Result<Script, ScriptError> {
    scripts.compile(&format!(
        "fn {FUNCTION}(facts) {{ let tags = facts.tags; let kind = facts.kind; \
         let year = facts.year; let title = facts.title; {source}\n}}"
    ))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use bowerbird_core::id::TitleId;
    use bowerbird_core::{Kind, Root, Storage};
    use bowerbird_script::ScriptSettings;

    use super::*;

    fn library(placement: &str) -> Library {
        let root = |path: &str| Root {
            path: path.into(),
            storage: Storage::default(),
        };
        Library {
            roots: BTreeMap::from([
                (RootId::new("films"), root("/films")),
                (RootId::new("shows"), root("/shows")),
                (RootId::new("standup"), root("/standup")),
            ]),
            default_root: RootId::new("films"),
            placement_script: placement.to_owned(),
            naming: Default::default(),
            max_gone_percent: 10,
            scan_interval_hours: 6.0,
            auto_import: true,
            adopted_profile: None,
            adopted_follow: false,
        }
    }

    fn title(kind: Kind, tags: &[&str]) -> Title {
        Title {
            id: TitleId::generate(),
            kind,
            name: "Inside".into(),
            year: Some(2021),
            ids: Default::default(),
            poster: None,
            aliases: Vec::new(),
            profile_id: None,
            never_upgrade: false,
            follow: false,
            removed: false,
            needs_pick: false,
            tags: tags.iter().filter_map(|tag| Tag::new(tag)).collect(),
        }
    }

    const SWITCH: &str =
        r#"if tags.contains("standup") { "standup" } else if kind != "film" { "shows" }"#;

    #[test]
    fn the_script_picks_a_root_and_anything_else_is_the_default() {
        let scripts = ScriptHost::new(ScriptSettings {
            max_operations: 10_000,
            ..ScriptSettings::default()
        });
        let film = title(Kind::Film, &["film", "drama"]);
        let standup = title(Kind::Film, &["film", "comedy", "standup"]);
        let show = title(Kind::Series, &["show"]);
        let cases: &[(&str, &Title, Option<&str>, &str, bool)] = &[
            (SWITCH, &standup, None, "standup", false),
            (SWITCH, &show, None, "shows", false),
            // No branch matches: the default, quietly.
            (SWITCH, &film, None, "films", false),
            ("", &standup, None, "films", false),
            (
                r#"if year < 2000 { "old" } else { title }"#,
                &film,
                None,
                "films",
                true,
            ),
            ("42", &film, None, "films", true),
            ("tags.nope()", &film, None, "films", true),
            ("if (", &film, None, "films", true),
            ("loop {}", &film, None, "films", true),
            // Files already in a Root keep the Title there.
            (SWITCH, &standup, Some("shows"), "shows", false),
            (SWITCH, &standup, Some("gone"), "standup", false),
        ];
        for (source, title, current, root, defaulted) in cases {
            let current = current.map(RootId::new);
            let chosen = choose(&scripts, &library(source), title, current.as_ref());
            assert_eq!(
                (chosen.root_id.as_str(), chosen.defaulted.is_some()),
                (*root, *defaulted),
                "{source:?} {:?}: {chosen:?}",
                title.tags
            );
            let stayed = current.as_ref().map(RootId::as_str) == Some(*root);
            assert_eq!(chosen.already_there, stayed, "{chosen:?}");
        }
    }

    #[test]
    fn a_script_that_does_not_compile_is_refused() {
        let scripts = Arc::new(ScriptHost::new(ScriptSettings::default()));
        let validate = validate_library(&scripts, &OwnFolders::default());
        assert!(validate(&library(SWITCH)).is_empty());
        let errors = validate(&library("if tags.contains(\"x\" {"));
        assert_eq!(errors.len(), 1, "{errors:?}");
        assert_eq!(errors[0].field, "placement_script");
        assert!(errors[0].message.starts_with("line 1"), "{errors:?}");
    }
}
