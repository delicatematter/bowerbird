//! The config files: `config/<name>.yaml` in the state folder, one per kind and one for the
//! settings. Each holds the version of the last [`ConfigPatch`] applied to it, when a person or an
//! agent saved it last, and its items.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use bowerbird_core::{ConfigKind, confined, disk};
use serde_json::{Map, Value};

use crate::config::upgrade::{ConfigPatch, Conflict, Items, read_field, upgrade};

/// The settings' file, `settings.yaml`: its sections are one item under this id.
pub(crate) const SETTINGS: &str = "settings";
const VERSION: &str = "version";
const EDITED_AT: &str = "edited_at";
const SETTINGS_HEADER: &str = "# Bowerbird rewrites this file on every settings save and keeps no comments.\n# BOWERBIRD_<SECTION>__<KEY> environment variables win over it.\n";

/// The files an install cannot run safely without, each with the reason. A start is refused when
/// one is missing or an item in it fails its check. Any other file is made new, and an item that
/// fails is off.
pub const REQUIRED: &[(&str, &str)] = &[
    (
        SETTINGS,
        "Without it, Bowerbird runs on values that nobody chose",
    ),
    (
        "library",
        "Without it, Bowerbird does not know where the media files are",
    ),
    (
        "profiles",
        "Without it, titles have no rules for the releases they take",
    ),
];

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
    /// The items that keep their values: see [`Config::hold_back_what_breaks`].
    ///
    /// [`Config::hold_back_what_breaks`]: crate::config::Config::hold_back_what_breaks
    held: Mutex<BTreeSet<&'static str>>,
}

impl KindFile {
    /// The file is `<name>.yaml`.
    pub fn name(&self) -> &'static str {
        self.name
    }

    /// `shipped` are the items of a new install, each an id and its YAML.
    pub fn of<K: ConfigKind>(patches: &'static [ConfigPatch], shipped: &[(&str, &str)]) -> Self {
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
            read: Box::new(read_as::<K>),
            held: Mutex::default(),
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
            held: Mutex::default(),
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

    /// See [`upgrade::assert_shipped`](crate::config::upgrade).
    #[cfg(any(test, feature = "testing"))]
    pub(crate) fn assert_shipped(&self) {
        crate::config::upgrade::assert_shipped(self.patches, &self.shipped, self.read.as_ref());
    }

    fn new_content(&self) -> Content {
        Content {
            version: self.newest(),
            edited_at: None,
            items: self.shipped.clone(),
            unread: BTreeMap::new(),
        }
    }
}

/// `item` as `K` holds it: a rate in one unit, a default filled in inside a level. One that does
/// not parse, such as one in an older format, is compared as written.
fn read_as<K: ConfigKind>(item: &Value) -> Value {
    serde_json::from_value::<K>(item.clone())
        .and_then(serde_json::to_value)
        .unwrap_or_else(|_| item.clone())
}

/// What one file holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Content {
    pub version: u32,
    /// RFC 3339, UTC: the last save by a person or an agent. Absent until then.
    pub edited_at: Option<String>,
    pub items: Items,
    /// Each item that a `migrate` could not read, with why. Not written: each read finds it.
    pub unread: BTreeMap<String, String>,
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
    #[error("missing. {0}")]
    Missing(&'static str),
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
    /// The file's version, and the one it gets. `from` is 0 where the file is missing, and the
    /// higher in a file from a newer Bowerbird.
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
    /// A start wrote its files: one that goes missing later is a fault, and no save makes it new.
    started: AtomicBool,
}

impl ConfigFiles {
    /// `dir` is `config/` in the state folder.
    pub fn new(dir: PathBuf, files: Vec<KindFile>) -> Self {
        Self(Arc::new(Folder {
            dir,
            files,
            started: AtomicBool::new(false),
        }))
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
            match self.upgrade(file) {
                Ok(upgrade) => upgrades.push(upgrade),
                Err(error) => errors.push(error),
            }
        }
        (upgrades, errors)
    }

    /// The file and id of each item that a patch its file lacks changes. Blocks.
    pub(crate) fn updated_items(&self) -> BTreeSet<(&'static str, &'static str)> {
        let changes = |upgrade: &Upgrade| {
            let missing = self.file(upgrade.name).map(|file| file.after(upgrade.from));
            (missing.unwrap_or_default().iter())
                .flat_map(ConfigPatch::changed_items)
                .map(|item| (upgrade.name, item))
                .collect::<Vec<_>>()
        };
        self.upgrades().0.iter().flat_map(changes).collect()
    }

    /// Whether item `id` of file `name` keeps its values over those of the patches its file lacks.
    pub(crate) fn hold_back(&self, (name, id): (&'static str, &'static str), held: bool) {
        if let Ok(file) = self.file(name) {
            let mut all = file.held.lock().unwrap_or_else(PoisonError::into_inner);
            if held {
                all.insert(id);
            } else {
                all.remove(id);
            }
        }
    }

    /// The file as it is on disk, with the patches it lacks. Blocks.
    pub fn read(&self, name: &'static str) -> Result<Content, FileError> {
        Ok(self.upgrade(self.file(name)?)?.after)
    }

    fn upgrade(&self, file: &KindFile) -> Result<Upgrade, FileError> {
        let refused = |problem| FileError {
            name: file.name,
            problem,
        };
        match fs::read_to_string(self.path(file.name)) {
            Ok(text) => upgraded(file, parsed(file, &text)?),
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(refused(error.into())),
            Err(_) => {
                let required = REQUIRED.iter().find(|(name, _)| *name == file.name);
                match required.map(|(_, why)| *why) {
                    Some(why) => Err(refused(FileProblem::Missing(why))),
                    None if self.0.started.load(Ordering::Relaxed) => {
                        Err(refused(FileProblem::Missing("It was there at the start")))
                    }
                    None => Ok(created(file)),
                }
            }
        }
    }

    /// Writes each file a start changed or made. Blocks.
    pub fn write_all(&self, upgrades: &[Upgrade]) -> Result<(), FileError> {
        for upgrade in upgrades.iter().filter(|upgrade| upgrade.changes()) {
            self.write(upgrade.name, &upgrade.after)?;
        }
        self.0.started.store(true, Ordering::Relaxed);
        Ok(())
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

    /// Panics on a patch whose last value of a field is not what ships.
    #[cfg(any(test, feature = "testing"))]
    pub fn assert_shipped(&self) {
        self.0.files.iter().for_each(KindFile::assert_shipped);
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
        let read = |item: &Value| read_field(&file.read, Some(ours), field, item.get(field));
        (read(yours) != read(ours)).then(|| Differing {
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

/// A missing file, as a new install has it.
fn created(file: &KindFile) -> Upgrade {
    Upgrade {
        kind: file.kind,
        name: file.name,
        from: 0,
        to: file.newest(),
        notes: vec!["The file was missing and was created"],
        before: Items::new(),
        after: file.new_content(),
        conflicts: Vec::new(),
    }
}

fn upgraded(file: &KindFile, content: Content) -> Result<Upgrade, FileError> {
    let (from, newest) = (content.version, file.newest());
    let before = content.items.clone();
    let mut after = content;
    let held = file.held.lock().unwrap_or_else(PoisonError::into_inner);
    let missing = file.after(from);
    let (conflicts, unread) = upgrade(
        file.patches,
        file.patches.len() - missing.len(),
        &file.shipped,
        file.read.as_ref(),
        &held,
        &mut after.items,
    );
    if let (Layout::Sections, Some(message)) = (file.layout, unread.values().next()) {
        return Err(FileError {
            name: file.name,
            problem: FileProblem::Shape(message.clone()),
        });
    }
    after.unread = unread;
    after.version = from.max(newest);
    Ok(Upgrade {
        kind: file.kind,
        name: file.name,
        from,
        to: newest,
        notes: missing.iter().map(|patch| patch.note).collect(),
        before,
        after,
        conflicts,
    })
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
        Ok(_) => return Err(shape("no keys".to_owned())),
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
        // `"1"` and `1.0` too, which other tools write.
        Some(version) => {
            let text = (version.as_str()).map_or_else(|| version.to_string(), str::to_owned);
            let text = text.strip_suffix(".0").unwrap_or(&text);
            (text.parse()).map_err(|_| shape(format!("{VERSION}: not a whole number")))?
        }
    };
    let edited_at = match top.remove(EDITED_AT) {
        Some(Value::String(edited_at)) => Some(edited_at),
        _ => None,
    };
    let mut map = |key: &str| match top.remove(key) {
        Some(Value::Object(map)) => Ok(map),
        Some(Value::Null) => Ok(Map::new()),
        Some(_) => Err(shape(format!("no keys under `{key}:`"))),
        // Else a misspelt key reads as a kind with no items, and the next save drops them all.
        None => Err(shape(format!("`{key}:` is missing"))),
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
    if let Some(key) = top.keys().next() {
        return Err(shape(format!("unknown key `{key}`")));
    }
    Ok(Content {
        version,
        edited_at,
        items,
        unread: BTreeMap::new(),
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
            (
                None,
                "config/library.yaml: missing. Without it, Bowerbird does not know where",
            ),
            (Some(""), "config/library.yaml: empty"),
            (Some("# only a comment\n"), "config/library.yaml: empty"),
            (Some("- a\n"), "config/library.yaml: no keys"),
            (
                Some("version: 1\nlibary: {media_paths: []}\n"),
                "config/library.yaml: `library:` is missing",
            ),
            (
                Some("library: [media_paths]\n"),
                "config/library.yaml: no keys under `library:`",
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

    /// Else a save puts a new file with one item in the place of all the others.
    #[test]
    fn a_file_that_goes_missing_after_the_start_is_not_made_new() {
        let dir = TempDir::new().unwrap();
        let other = KindFile {
            name: "other",
            ..KindFile::of::<Library>(&[], &[])
        };
        let files = ConfigFiles::new(dir.path().to_owned(), vec![other]);
        assert!(files.read("other").unwrap().items.is_empty());
        files.write_all(&files.upgrades().0).unwrap();
        fs::remove_file(files.path("other")).unwrap();
        let error = files.read("other").unwrap_err().to_string();
        assert_eq!(
            error,
            "config/other.yaml: missing. It was there at the start"
        );
    }

    #[test]
    fn a_version_that_another_tool_wrote_is_read() {
        let dir = TempDir::new().unwrap();
        let files = files(&dir);
        files.write_missing().unwrap();
        for version in ["\"1\"", "1.0", "'1.0'"] {
            write(
                &dir,
                "library.yaml",
                &format!("version: {version}\nlibrary:\n"),
            );
            assert_eq!(files.read("library").unwrap().version, 1, "{version}");
        }
    }

    #[test]
    fn a_key_with_nothing_under_it_holds_no_items() {
        let dir = TempDir::new().unwrap();
        let files = files(&dir);
        files.write_missing().unwrap();
        write(&dir, "library.yaml", "version: 1\nlibrary:\n");
        assert!(files.upgrades().1.is_empty());
        assert!(files.read("library").unwrap().items.is_empty());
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
