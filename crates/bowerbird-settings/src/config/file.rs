//! The config files: `config/<name>.yaml` in the state folder, one per kind and one for the
//! settings. Each holds the version of the last [`ConfigPatch`] applied to it, when a person or an
//! agent saved it last, and its items.

use std::fmt;
use std::fs;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use bowerbird_core::{ConfigKind, confined, disk};
use serde_json::{Map, Value};

use crate::config::items::{fields_of_kind, schema_for};
use crate::config::upgrade::{ConfigPatch, Conflict, Items, upgrade};
use crate::drop_unknown;

/// The settings' file, `settings.yaml`: its sections are one item under this id.
pub(crate) const SETTINGS: &str = "settings";
const VERSION: &str = "version";
const EDITED_AT: &str = "edited_at";
const SETTINGS_HEADER: &str = "# Bowerbird rewrites this file on every settings save and keeps no comments.\n# BOWERBIRD_<SECTION>__<KEY> environment variables win over it.\n";

/// Where a file keeps its items.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Layout {
    /// By id under the file's name: `profiles:`.
    Items,
    /// The one item there is, under its id: `library:`.
    One(&'static str),
    /// The settings' sections, at the top.
    Sections,
}

/// What a file is called, what it ships with and how it changed since.
pub struct KindFile {
    /// Its kind's key; `settings` for the settings.
    kind: &'static str,
    name: &'static str,
    layout: Layout,
    patches: &'static [ConfigPatch],
    shipped: Items,
    read: Box<dyn Fn(&Value) -> Value + Send + Sync>,
}

impl KindFile {
    /// `shipped` are the items of a new install, each an id and its YAML.
    pub fn of<K: ConfigKind>(patches: &'static [ConfigPatch], shipped: &[(&str, &str)]) -> Self {
        let fields = fields_of_kind(&schema_for::<K>());
        let read = move |item: &Value| {
            let mut known = item.clone();
            drop_unknown(&fields, "", &mut known);
            read_as::<K>(item, known)
        };
        Self {
            kind: K::KEY,
            name: K::FILE,
            layout: K::ONLY_ID.map_or(Layout::Items, Layout::One),
            patches,
            shipped: (shipped.iter())
                // The tests read every one.
                .map(|(id, text)| {
                    let item = crate::settings::read_yaml(text).unwrap_or_default();
                    ((*id).to_owned(), item)
                })
                .collect(),
            read: Box::new(read),
        }
    }

    /// `settings.yaml`, which a new install starts with as `new`.
    pub fn settings(patches: &'static [ConfigPatch], new: Value) -> Self {
        Self {
            kind: SETTINGS,
            name: SETTINGS,
            layout: Layout::Sections,
            patches,
            shipped: Items::from_iter([(SETTINGS.to_owned(), new)]),
            read: Box::new(Value::clone),
        }
    }

    /// The first version is 1, before any patch.
    fn newest(&self) -> u32 {
        u32::try_from(self.patches.len() + 1).unwrap_or(u32::MAX)
    }

    /// The patches a file at `version` lacks.
    fn after(&self, version: u32) -> &'static [ConfigPatch] {
        let applied = usize::try_from(version.saturating_sub(1)).unwrap_or(usize::MAX);
        self.patches.get(applied..).unwrap_or_default()
    }

    pub(crate) fn upgrade(&self, version: u32, items: &mut Items) -> Vec<Conflict> {
        upgrade(
            self.after(version),
            &self.shipped,
            self.read.as_ref(),
            items,
        )
    }

    fn new_content(&self) -> Content {
        Content {
            version: self.newest(),
            edited_at: None,
            items: self.shipped.clone(),
        }
    }
}

/// `item` as `K` holds it, under the keys `item` has: a rate in one unit, a default filled in
/// inside a level. One that does not parse is compared as written.
fn read_as<K: ConfigKind>(item: &Value, known: Value) -> Value {
    let parsed = serde_json::from_value::<K>(known).map(|parsed| serde_json::to_value(parsed));
    let (Ok(Ok(Value::Object(mut read))), Value::Object(item)) = (parsed, item) else {
        return item.clone();
    };
    let fields = (item.iter()).map(|(key, written)| {
        let value = read.remove(key).unwrap_or_else(|| written.clone());
        (key.clone(), value)
    });
    Value::Object(fields.collect())
}

/// What one file holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Content {
    pub version: u32,
    /// RFC 3339, UTC: the last save by a person or an agent. Absent until then.
    pub edited_at: Option<String>,
    pub items: Items,
}

/// A file a start or a save cannot go on with.
#[derive(Debug, thiserror::Error)]
#[error("config/{name}.yaml: {problem}")]
pub struct FileError {
    pub name: &'static str,
    pub problem: FileProblem,
}

#[derive(Debug, thiserror::Error)]
pub enum FileProblem {
    #[error("missing")]
    Missing,
    #[error("empty")]
    Empty,
    /// It names a line and never quotes it: the file may hold a secret typed in by hand.
    #[error("not valid YAML: {0}")]
    Syntax(String),
    #[error("{0}")]
    Shape(String),
    #[error("{0}")]
    Io(#[from] io::Error),
}

/// What a start found in one file, and what it makes of it. Nothing is written yet.
#[derive(Debug)]
pub struct Upgrade {
    pub kind: &'static str,
    pub name: &'static str,
    /// The file's version, and the one it gets. `from` is the higher in a file from a newer
    /// Bowerbird.
    pub from: u32,
    pub to: u32,
    /// Of the patches applied.
    pub notes: Vec<&'static str>,
    pub before: Items,
    pub after: Content,
    pub conflicts: Vec<Conflict>,
}

impl Upgrade {
    pub fn is_newer(&self) -> bool {
        self.from > self.to
    }

    /// Whether the file has to be written.
    pub fn changes(&self) -> bool {
        self.to > self.from || self.before != self.after.items
    }
}

/// The config folder and its files. Cheap to clone.
#[derive(Clone)]
pub struct ConfigFiles(Arc<Folder>);

impl fmt::Debug for ConfigFiles {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("ConfigFiles").field(&self.0.dir).finish()
    }
}

struct Folder {
    dir: PathBuf,
    files: Vec<KindFile>,
}

impl ConfigFiles {
    /// `dir` is `config/` in the state folder.
    pub fn new(dir: PathBuf, files: Vec<KindFile>) -> Self {
        Self(Arc::new(Folder { dir, files }))
    }

    pub fn names(&self) -> impl Iterator<Item = &'static str> {
        self.0.files.iter().map(|file| file.name)
    }

    pub fn dir(&self) -> &Path {
        &self.0.dir
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.0.dir.join(format!("{name}.yaml"))
    }

    fn file(&self, name: &'static str) -> Result<&KindFile, FileError> {
        let found = self.0.files.iter().find(|file| file.name == name);
        found.ok_or_else(|| FileError {
            name,
            problem: FileProblem::Shape("not a config file".to_owned()),
        })
    }

    /// Writes each file that is missing as a new install has it. Blocks.
    pub fn write_missing(&self) -> Result<(), FileError> {
        for file in &self.0.files {
            let there = self.path(file.name).try_exists();
            let there = there.map_err(|error| FileError {
                name: file.name,
                problem: error.into(),
            })?;
            if !there {
                self.write(file.name, &file.new_content())?;
            }
        }
        Ok(())
    }

    /// What this Bowerbird makes of each file, and each it cannot read. Blocks.
    pub fn upgrades(&self) -> (Vec<Upgrade>, Vec<FileError>) {
        let (mut upgrades, mut errors) = (Vec::new(), Vec::new());
        for file in &self.0.files {
            match self.load(file) {
                Ok(content) => upgrades.push(upgraded(file, content)),
                Err(error) => errors.push(error),
            }
        }
        (upgrades, errors)
    }

    /// The file as it is on disk, with the patches it lacks. Blocks.
    pub fn read(&self, name: &'static str) -> Result<Content, FileError> {
        let file = self.file(name)?;
        Ok(upgraded(file, self.load(file)?).after)
    }

    fn load(&self, file: &KindFile) -> Result<Content, FileError> {
        let text = fs::read_to_string(self.path(file.name)).map_err(|error| FileError {
            name: file.name,
            problem: match error.kind() {
                io::ErrorKind::NotFound => FileProblem::Missing,
                _ => error.into(),
            },
        })?;
        parsed(file, &text)
    }

    /// Writes the file whole: a reader sees the old one or the new one. Blocks.
    pub fn write(&self, name: &'static str, content: &Content) -> Result<(), FileError> {
        let text = self.render(name, content)?;
        write_whole(&self.path(name), &text).map_err(|error| FileError {
            name,
            problem: error.into(),
        })
    }

    /// The file's text. Keys come out in one order every time, so a rewrite changes only the
    /// lines that changed.
    fn render(&self, name: &'static str, content: &Content) -> Result<String, FileError> {
        let file = self.file(name)?;
        let mut top = Map::new();
        match file.layout {
            Layout::Items => {
                top.insert(file.name.to_owned(), Value::Object(content.items.clone()));
            }
            Layout::One(id) => {
                let item = content.items.get(id).cloned();
                top.insert(id.to_owned(), item.unwrap_or_else(|| Map::new().into()));
            }
            Layout::Sections => {
                if let Some(Value::Object(sections)) = content.items.get(SETTINGS) {
                    top.extend(sections.clone());
                }
            }
        }
        let mut text = match file.layout {
            Layout::Sections => SETTINGS_HEADER.to_owned(),
            Layout::Items | Layout::One(_) => String::new(),
        };
        text.push_str(&format!("{VERSION}: {}\n", content.version));
        if let Some(edited_at) = &content.edited_at {
            text.push_str(&format!("{EDITED_AT}: {edited_at}\n"));
        }
        if !top.is_empty() {
            let body = serde_saphyr::to_string(&top).map_err(|error| FileError {
                name,
                problem: FileProblem::Shape(format!("cannot be written as YAML: {error}")),
            })?;
            text.push_str(&body);
        }
        Ok(text)
    }

    pub(crate) fn shipped(&self, name: &'static str, id: &str) -> Option<&Value> {
        self.file(name).ok()?.shipped.get(id)
    }

    /// The file of `kind`.
    fn of_kind(&self, kind: &str) -> Option<&KindFile> {
        self.0.files.iter().find(|file| file.kind == kind)
    }

    /// `field` of item `id` as a person has it and as this Bowerbird ships it, null where it is
    /// not set; `None` once they read the same or either item is gone. Blocks.
    pub fn differing(&self, kind: &str, id: &str, field: &str) -> Option<Differing> {
        let file = self.of_kind(kind)?;
        let content = self.read(file.name).ok()?;
        let (yours, ours) = (content.items.get(id)?, file.shipped.get(id)?);
        let of = |item: &Value| item.get(field).cloned().unwrap_or_default();
        let differ = of(&(file.read)(yours)) != of(&(file.read)(ours));
        differ.then(|| Differing {
            yours: of(yours),
            ours: of(ours),
        })
    }
}

/// See [`ConfigFiles::differing`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Differing {
    pub yours: Value,
    pub ours: Value,
}

/// Beside, then renamed: a reader sees the old file or the new one, never half.
fn write_whole(path: &Path, text: &str) -> io::Result<()> {
    let folder = path.parent().unwrap_or(Path::new("."));
    fs::create_dir_all(folder)?;
    let name = (path.file_name().and_then(|name| name.to_str())).unwrap_or_default();
    let temporary = folder.join(format!(".{name}.tmp"));
    // Its owner's alone.
    let mut file = confined::create_private(&temporary)?;
    file.write_all(text.as_bytes())?;
    // Else a power loss can leave the new name pointing at an empty file.
    disk::sync(&file)?;
    confined::rename(folder, &temporary, path)
}

fn upgraded(file: &KindFile, content: Content) -> Upgrade {
    let (from, newest) = (content.version, file.newest());
    let before = content.items.clone();
    let mut after = content;
    let conflicts = file.upgrade(from, &mut after.items);
    after.version = from.max(newest);
    Upgrade {
        kind: file.kind,
        name: file.name,
        from,
        to: newest,
        notes: file.after(from).iter().map(|patch| patch.note).collect(),
        before,
        after,
        conflicts,
    }
}

fn parsed(file: &KindFile, text: &str) -> Result<Content, FileError> {
    let refused = |problem| FileError {
        name: file.name,
        problem,
    };
    let shape = |message: String| refused(FileProblem::Shape(message));
    let mut top = match crate::settings::read_yaml(text) {
        Ok(Value::Object(top)) => top,
        Ok(Value::Null) => return Err(refused(FileProblem::Empty)),
        Ok(_) => return Err(shape("not a map".to_owned())),
        Err(error) => {
            let message = error.render_with_formatter(&serde_saphyr::UserMessageFormatter);
            return Err(refused(FileProblem::Syntax(message)));
        }
    };
    if top.is_empty() {
        return Err(refused(FileProblem::Empty));
    }
    let version = match top.remove(VERSION) {
        None => 1,
        Some(version) => (version.as_u64())
            .and_then(|version| u32::try_from(version).ok())
            .ok_or_else(|| shape(format!("{VERSION}: not a whole number")))?,
    };
    let edited_at = match top.remove(EDITED_AT) {
        Some(Value::String(edited_at)) => Some(edited_at),
        _ => None,
    };
    // Without it a misspelt key would read as a kind with no items, and the next save drop them all.
    let mut map = |key: &str| match top.remove(key) {
        Some(Value::Object(map)) => Ok(map),
        _ => Err(shape(format!("no map under `{key}:`"))),
    };
    let items = match file.layout {
        Layout::Items => map(file.name)?,
        Layout::One(id) => match map(id)? {
            none if none.is_empty() => Items::new(),
            item => Items::from_iter([(id.to_owned(), item.into())]),
        },
        Layout::Sections => {
            let sections = Value::Object(std::mem::take(&mut top));
            Items::from_iter([(SETTINGS.to_owned(), sections)])
        }
    };
    for key in top.keys() {
        tracing::warn!(file = file.name, key, "unknown key; left out");
    }
    Ok(Content {
        version,
        edited_at,
        items,
    })
}

#[cfg(test)]
#[allow(clippy::disallowed_methods, reason = "tests set up their own files")]
mod tests {
    use bowerbird_core::Library;
    use serde_json::json;
    use tempfile::TempDir;

    use super::*;

    fn files(dir: &TempDir) -> ConfigFiles {
        let new = json!({"server": {"mode": "shadow"}});
        let kinds = vec![
            KindFile::settings(&[], new),
            KindFile::of::<Library>(&[], &[]),
        ];
        ConfigFiles::new(dir.path().join("config"), kinds)
    }

    fn write(dir: &TempDir, name: &str, text: &str) {
        fs::write(dir.path().join("config").join(name), text).unwrap();
    }

    #[test]
    fn a_new_install_gets_every_file_and_one_there_stays() {
        let dir = TempDir::new().unwrap();
        fs::create_dir(dir.path().join("config")).unwrap();
        write(&dir, "library.yaml", "library: {media_paths: []}\n");
        files(&dir).write_missing().unwrap();
        let read = |name: &str| fs::read_to_string(dir.path().join("config").join(name)).unwrap();
        assert_eq!(read("library.yaml"), "library: {media_paths: []}\n");
        let settings = format!("{SETTINGS_HEADER}version: 1\nserver:\n  mode: shadow\n");
        assert_eq!(read("settings.yaml"), settings);
        assert!(files(&dir).upgrades().1.is_empty());
    }

    #[test]
    fn a_file_no_start_can_take_says_why_without_its_text() {
        let dir = TempDir::new().unwrap();
        let files = files(&dir);
        files.write_missing().unwrap();
        for (text, want) in [
            (None, "config/library.yaml: missing"),
            (Some(""), "config/library.yaml: empty"),
            (Some("# only a comment\n"), "config/library.yaml: empty"),
            (Some("- a\n"), "config/library.yaml: not a map"),
            (
                Some("version: 1\nlibary: {media_paths: []}\n"),
                "config/library.yaml: no map under `library:`",
            ),
            (
                Some("library:\nmedia_paths: []\n"),
                "config/library.yaml: no map under `library:`",
            ),
            (
                Some("version: two\n"),
                "config/library.yaml: version: not a whole number",
            ),
            (
                Some("key: hunter2: ["),
                "config/library.yaml: not valid YAML: ",
            ),
        ] {
            match text {
                Some(text) => write(&dir, "library.yaml", text),
                None => fs::remove_file(files.path("library")).unwrap(),
            }
            let error = files.read("library").unwrap_err().to_string();
            assert!(error.starts_with(want), "{error}");
            assert!(!error.contains("hunter2"), "{error}");
            let errors = files.upgrades().1;
            assert_eq!(errors.len(), 1, "{want}");
        }
    }

    #[test]
    fn a_written_file_reads_back_and_is_its_owners_alone() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = TempDir::new().unwrap();
        let files = files(&dir);
        files.write_missing().unwrap();
        let text =
            "version: 4\nedited_at: 2027-01-01T07:02:00Z\nlibrary:\n  name: |\n    a\n    b\n";
        write(&dir, "library.yaml", text);
        let content = files.read("library").unwrap();
        assert_eq!(content.version, 4);
        assert_eq!(content.edited_at.as_deref(), Some("2027-01-01T07:02:00Z"));
        files.write("library", &content).unwrap();
        let path = files.path("library");
        let mut lines: Vec<String> = fs::read_to_string(&path)
            .unwrap()
            .lines()
            .map(str::to_owned)
            .collect();
        let mut want: Vec<&str> = text.lines().collect();
        lines.sort();
        want.sort_unstable();
        assert_eq!(lines, want);
        assert_eq!(files.read("library").unwrap(), content);
        let mode = fs::metadata(path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}
