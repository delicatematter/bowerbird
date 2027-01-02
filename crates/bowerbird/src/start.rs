//! What a start does with the config files: reads them, refuses config Bowerbird cannot work with,
//! and brings each to what this version ships.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::Path;

use bowerbird::events::{
    JellyfinSink, PlexServer, jellyfin_sink_config_patches, plex_server_config_patches,
};
use bowerbird_automations::{Automation, automation_config_patches};
use bowerbird_config::config::{
    Config, ConfigFiles, FailedItem, FileError, FileProblem, KindFile, REQUIRED, Upgrade,
};
use bowerbird_config::{Field, Settings, SettingsError};
use bowerbird_core::id::{AdapterId, ProfileId, TrackerId};
use bowerbird_core::store::{Store, StoreError, event_log};
use bowerbird_core::{
    Library, Profile, WarningItem, library_config_patches, profile_config_patches,
};
use bowerbird_lists::{List, list_config_patches};
use bowerbird_titles::warning::{self, AboutItem};
use bowerbird_trackers::{Adapter, Tracker, adapter_config_patches, tracker_config_patches};
use rusqlite::Connection;

use crate::folders::Folders;
use crate::{config_warnings, settings_config, settings_config_patches};

pub(crate) const DATABASE: &str = "bowerbird.db";

/// Every config file, as the one in folder `config` this Bowerbird reads and writes.
pub(crate) fn config_files(config: &Path) -> ConfigFiles {
    ConfigFiles::new(config.to_owned(), kind_files())
}

fn kind_files() -> Vec<KindFile> {
    vec![
        KindFile::settings(
            settings_config_patches::PATCHES,
            settings_config::new_install(),
        ),
        KindFile::of::<Library>(library_config_patches::PATCHES, &[]),
        KindFile::of::<Profile>(profile_config_patches::PATCHES, bowerbird_profiles::SHIPPED),
        KindFile::of::<Adapter>(adapter_config_patches::PATCHES, bowerbird_trackers::SHIPPED),
        KindFile::of::<Automation>(
            automation_config_patches::PATCHES,
            bowerbird_automations::SHIPPED,
        ),
        KindFile::of::<Tracker>(tracker_config_patches::PATCHES, &[]),
        KindFile::of::<List>(list_config_patches::PATCHES, &[]),
        KindFile::of::<PlexServer>(plex_server_config_patches::PATCHES, &[]),
        KindFile::of::<JellyfinSink>(jellyfin_sink_config_patches::PATCHES, &[]),
    ]
}

/// Makes the secrets folder and writes the files of a new install. Before the database is made,
/// so a start that ends between the two is one again. Blocks on file I/O.
pub(crate) fn write_new(folders: &Folders, files: &ConfigFiles) -> anyhow::Result<()> {
    if folders.is_new_install()? {
        folders.make_secrets()?;
        files.write_missing()?;
    }
    Ok(())
}

/// What a start found, for [`START_CHECKS`].
struct Sources<'a> {
    files: &'a [FileError],
    settings: Vec<&'a SettingsError>,
    /// Every item that fails its own check.
    failed: &'a [FailedItem],
    /// Loaded or not. `None` when the file cannot be read, as for `adapters`.
    profiles: Option<BTreeSet<ProfileId>>,
    adapters: Option<BTreeSet<AdapterId>>,
    trackers: BTreeMap<TrackerId, Tracker>,
    /// How many Titles each Profile has.
    titles: BTreeMap<ProfileId, u32>,
}

/// One line of a refused start.
#[derive(Debug, PartialEq, Eq)]
struct StartError(String);

impl StartError {
    fn new(file: &str, message: impl fmt::Display) -> Self {
        Self(format!("config/{file}: {message}"))
    }
}

/// Any error refuses the start. All run, so one start names every fault.
const START_CHECKS: &[fn(&Sources<'_>) -> Vec<StartError>] = &[
    files_are_readable,
    settings_are_valid,
    required_items_are_valid,
    titles_have_a_profile,
    trackers_have_an_adapter,
];

fn files_are_readable(from: &Sources<'_>) -> Vec<StartError> {
    let errors = from.files.iter();
    errors.map(|error| StartError(error.to_string())).collect()
}

fn settings_are_valid(from: &Sources<'_>) -> Vec<StartError> {
    // `files_are_readable` says why, and each missing key follows from it.
    if from.files.iter().any(|error| error.name == "settings") {
        return Vec::new();
    }
    let errors = from.settings.iter();
    errors.map(|error| StartError(error.to_string())).collect()
}

/// Any other item is off.
fn required_items_are_valid(from: &Sources<'_>) -> Vec<StartError> {
    (from.failed.iter())
        .filter(|item| REQUIRED.iter().any(|(file, _)| *file == item.file))
        .flat_map(|item| item.errors.iter().map(move |error| (item, error)))
        .map(|(item, error)| {
            let error = config_warnings::says(error);
            let line = match item.id.as_str() {
                id if id == item.kind => error, // The one item there is.
                id => format!("{id}: {error}"),
            };
            StartError::new(&format!("{}.yaml", item.file), line)
        })
        .collect()
}

fn titles_have_a_profile(from: &Sources<'_>) -> Vec<StartError> {
    let Some(profiles) = &from.profiles else {
        return Vec::new();
    };
    (from.titles.iter())
        .filter(|(id, _)| !profiles.contains(*id))
        .map(|(id, titles)| {
            let titles = match titles {
                1 => "1 title".to_owned(),
                titles => format!("{titles} titles"),
            };
            let message = format!("no profile named {id}, used by {titles}: put it back");
            StartError::new("profiles.yaml", message)
        })
        .collect()
}

fn trackers_have_an_adapter(from: &Sources<'_>) -> Vec<StartError> {
    let Some(adapters) = &from.adapters else {
        return Vec::new();
    };
    (from.trackers.iter())
        .filter(|(_, tracker)| !adapters.contains(&tracker.adapter))
        .map(|(id, tracker)| {
            let message = format!(
                "{id}: no adapter named {}: put it in adapters.yaml, or name another here",
                tracker.adapter
            );
            StartError::new("trackers.yaml", message)
        })
        .collect()
}

/// The config of a start that no check refuses, before anything is written.
pub(crate) struct Checked {
    upgrades: Vec<Upgrade>,
    off: Vec<FailedItem>,
}

/// Runs [`START_CHECKS`]. `settings` has every section claimed, and `config` every kind. Blocks
/// on file I/O and the store.
pub(crate) fn check(
    config: &Config,
    settings: &Settings,
    store: &Store,
) -> anyhow::Result<Checked> {
    config.hold_back_what_breaks();
    let (upgrades, files) = config.files().upgrades();
    let off = config.failed();
    let unknown = settings.unknown_keys();
    let from = Sources {
        files: &files,
        settings: settings.errors().iter().chain(&unknown).collect(),
        failed: &off,
        profiles: config.ids_on_disk::<Profile>().ok(),
        adapters: config.ids_on_disk::<Adapter>().ok(),
        trackers: config.on_disk::<Tracker>().unwrap_or_default(),
        titles: store.call_at_start(|c| bowerbird_titles::want::titles_by_profile(c))?,
    };
    let mut lines: Vec<String> = (START_CHECKS.iter())
        .flat_map(|check| check(&from))
        .map(|StartError(line)| line)
        .collect();
    if lines.is_empty() {
        return Ok(Checked { upgrades, off });
    }
    let missing = |error: &FileError| matches!(error.problem, FileProblem::Missing(_));
    if files.iter().any(missing) {
        let fix = "Check that the config folder is mounted, or put the files back";
        lines.push(fix.to_owned());
    }
    // Under each other, after the `Error: ` of the first.
    Err(anyhow::anyhow!(lines.join("\n       ")))
}

impl Checked {
    /// Stores what each file's update did and the Warnings of this start.
    /// [`Self::write_files`] comes after it: a start that ends between the two does both again.
    pub(crate) fn store(
        &self,
        config: &Config,
        settings: &[Field],
        store: &Store,
    ) -> Result<(), StoreError> {
        store.call_at_start(|connection| {
            let transaction = connection.transaction()?;
            self.store_in(&transaction, config, settings)?;
            Ok(transaction.commit()?)
        })
    }

    fn store_in(
        &self,
        connection: &Connection,
        config: &Config,
        settings: &[Field],
    ) -> Result<(), StoreError> {
        // Before this start's own are logged.
        let newer = self.newer(connection)?;
        let by = format!("Bowerbird {}", bowerbird_core::build::version());
        config_warnings::keep(connection, config, &self.off, self.conflicts())?;
        let open = warning::held_back(connection)?;
        for upgrade in self.upgrades.iter().filter(|upgrade| upgrade.changes()) {
            let held = (open.iter()).filter(|held| holds_back(upgrade, &held.item));
            let event = config.updated(upgrade, held.cloned().collect(), settings, &by);
            event_log::append(connection, &event)?;
        }
        warning::newer_files(connection, &newer)?;
        Ok(())
    }

    /// Each file a newer Bowerbird wrote, and that Bowerbird where the log has it.
    fn newer(
        &self,
        connection: &Connection,
    ) -> Result<BTreeMap<String, Option<String>>, StoreError> {
        let newer = self.upgrades.iter().filter(|upgrade| upgrade.is_newer());
        newer
            .map(|upgrade| {
                let file = format!("{}.yaml", upgrade.name);
                let by = event_log::config_updated_by(connection, &file)?;
                Ok((file, by))
            })
            .collect()
    }

    fn conflicts(&self) -> Vec<AboutItem> {
        let version = bowerbird_core::build::version();
        let of = |upgrade: &Upgrade| {
            let about = |conflict: &bowerbird_config::config::Conflict| AboutItem {
                item: WarningItem {
                    kind: upgrade.kind.to_owned(),
                    name: config_warnings::name(&upgrade.after.items, &conflict.id),
                    id: conflict.id.clone(),
                    field: Some(conflict.field.clone()),
                },
                reason: format!("{version}: {}", conflict.notes.join("; ")),
            };
            upgrade.conflicts.iter().map(about).collect::<Vec<_>>()
        };
        self.upgrades.iter().flat_map(of).collect()
    }

    /// Writes each file an update changed. Blocks on file I/O.
    pub(crate) fn write_files(&self, files: &ConfigFiles) -> Result<(), FileError> {
        files.write_all(&self.upgrades)
    }
}

/// Whether `upgrade` left the field of `item` as the person has it.
fn holds_back(upgrade: &Upgrade, item: &WarningItem) -> bool {
    upgrade.kind == item.kind
        && (upgrade.conflicts.iter()).any(|conflict| {
            (&conflict.id, Some(&conflict.field)) == (&item.id, item.field.as_ref())
        })
}

#[cfg(test)]
#[allow(clippy::disallowed_methods, reason = "tests set up their own files")]
mod tests {
    //! A row of the start table each: what refuses a start, and what starts with a Warning.

    use std::collections::BTreeMap;
    use std::os::unix::fs::PermissionsExt as _;

    use bowerbird_config::testing::{read_item, remove_item, sample, sample_releases, write_item};
    use bowerbird_core::config_patch::{Changed, ConfigPatch, Migrate, move_key};
    use bowerbird_core::id::UserId;
    use bowerbird_core::{CallContext, Caller, Percent, Size, Span};
    use serde_json::{Value, json};

    use super::*;
    use crate::testing::{call, write_settings};
    use crate::{App, SourceConstants};

    const PROFILE: &str = "2160p-compressed";
    const HINT: &str = "Check that the config folder is mounted, or put the files back";

    fn start(dir: &Path) -> anyhow::Result<App> {
        crate::try_app_in(dir, SourceConstants::default())
    }

    /// Today's config files in `folder` itself.
    fn config_files_in(folder: &Path) -> ConfigFiles {
        ConfigFiles::new(folder.to_owned(), kind_files())
    }

    /// The config files of a made-up release that has `file` in place of today's.
    fn files_with(dir: &Path, file: KindFile) -> ConfigFiles {
        let mut files = kind_files();
        files.retain(|other| other.name() != file.name());
        files.push(file);
        ConfigFiles::new(dir.join("config"), files)
    }

    fn start_with(dir: &Path, file: KindFile) -> anyhow::Result<App> {
        crate::try_app_on(dir, files_with(dir, file), SourceConstants::default())
    }

    /// The updates of one config file: a start runs today's patches of the others too.
    async fn updates_of(app: &App, file: &str) -> Vec<Value> {
        let of_file = |event: &Value| event["update"]["file"] == file;
        updates(app).await.into_iter().filter(of_file).collect()
    }

    /// A start of a Bowerbird that ships `levels` in [`PROFILE`] after `patches`.
    fn start_shipping(
        dir: &Path,
        patches: &'static [ConfigPatch],
        levels: &str,
    ) -> anyhow::Result<App> {
        let item = format!("levels: {levels}");
        start_with(dir, KindFile::of::<Profile>(patches, &[(PROFILE, &item)]))
    }

    /// An install whose config folder is a copy of `folder`.
    fn install_of(folder: &Path) -> tempfile::TempDir {
        let dir = tempfile::tempdir().expect("temp dir");
        let config = dir.path().join("config");
        std::fs::create_dir_all(&config).expect("the config folder");
        for file in std::fs::read_dir(folder).expect("a sample") {
            let file = file.expect("a file");
            std::fs::copy(file.path(), config.join(file.file_name())).expect("copied");
        }
        // Else it is a new install.
        std::fs::write(dir.path().join("config").join(DATABASE), "").expect("a database");
        dir
    }

    /// Every patch runs on the file again.
    fn set_version_back(path: &Path) {
        let text = std::fs::read_to_string(path).expect("text");
        let lines = text.lines().filter(|line| !line.starts_with("version:"));
        std::fs::write(path, lines.collect::<Vec<_>>().join("\n")).expect("written");
    }

    /// An install with one title on [`PROFILE`].
    async fn install() -> tempfile::TempDir {
        let dir = tempfile::tempdir().expect("temp dir");
        let app = crate::onboarding_steps::app_with_a_media_path(dir.path()).await;
        let film = json!({"kind": "film", "name": "A Film", "year": 2001, "profile_id": PROFILE});
        call(&app, "title_create", film).await;
        dir
    }

    /// Every config file's text.
    fn texts(dir: &Path) -> BTreeMap<String, String> {
        let files = std::fs::read_dir(dir.join("config")).expect("the config folder");
        files
            .map(|file| file.expect("a file"))
            .filter(|file| file.path().extension().is_some_and(|ends| ends == "yaml"))
            .map(|file| {
                let text = std::fs::read_to_string(file.path()).expect("text");
                (file.file_name().to_string_lossy().into_owned(), text)
            })
            .collect()
    }

    async fn warnings(app: &App) -> Vec<Value> {
        let open = call(app, "warning_list", json!({})).await;
        open["items"].as_array().expect("warnings").clone()
    }

    /// Each `config.updated` of an update, newest first.
    async fn updates(app: &App) -> Vec<Value> {
        let listed = call(app, "event_list", json!({"names": ["config.updated"]})).await;
        let events = listed["items"].as_array().expect("events").iter();
        events
            .filter(|event| !event["update"].is_null())
            .cloned()
            .collect()
    }

    #[test]
    fn a_new_install_starts_in_shadow_with_what_ships_and_an_old_one_gets_no_file() {
        let dir = tempfile::tempdir().expect("temp dir");
        let folders = Folders {
            config: dir.path().join("config"),
            cache: dir.path().join("cache"),
            key: dir.path().join("key"),
        };
        let config = &folders.config;
        std::fs::create_dir(config).expect("the config folder");
        let files = config_files(config);
        write_new(&folders, &files).expect("written");
        let secrets = std::fs::metadata(folders.secrets()).expect("the secrets folder");
        assert_eq!(secrets.permissions().mode() & 0o777, 0o700);
        let texts = texts(dir.path());
        assert_eq!(texts.len(), files.names().count());
        assert!(texts["settings.yaml"].contains("mode: shadow"), "{texts:?}");
        for (id, _) in bowerbird_profiles::SHIPPED {
            assert!(read_item(config, "profiles", id).is_some(), "{id}");
        }

        std::fs::write(config.join(DATABASE), "").expect("a database");
        std::fs::remove_file(config.join("profiles.yaml")).expect("removed");
        std::fs::remove_dir(folders.secrets()).expect("removed");
        write_new(&folders, &files).expect("nothing to do");
        assert!(!config.join("profiles.yaml").exists());
        assert!(!folders.secrets().exists());
    }

    #[tokio::test]
    async fn each_fault_refuses_a_start_which_writes_nothing() {
        type Break = fn(&Path);
        let cases: [(Break, &[&str]); 10] = [
            (
                |dir| std::fs::remove_file(dir.join("config/library.yaml")).expect("removed"),
                &[
                    "config/library.yaml: missing. Without it, Bowerbird does not know where",
                    HINT,
                ],
            ),
            (
                |dir| std::fs::write(dir.join("config/lists.yaml"), "lists: [").expect("written"),
                &["config/lists.yaml: "],
            ),
            (
                |dir| write_settings(dir, "downloads: {stuck_after: soon}"),
                &["config/settings.yaml: downloads.stuck_after: "],
            ),
            (
                |dir| {
                    let paths = "[{id: tv, path: tv, shows: true}]";
                    write_item(
                        &dir.join("config"),
                        "library",
                        "library",
                        &format!("media_paths: {paths}"),
                    );
                },
                &["config/library.yaml: media_paths.tv.path: "],
            ),
            (
                |dir| {
                    let levels = "levels: [{resolution: 1080p, min: 9GB/h, max: 2GB/h}]";
                    write_item(&dir.join("config"), "profiles", "any", levels);
                },
                &["config/profiles.yaml: any: levels.0.min: "],
            ),
            (
                |dir| remove_item(&dir.join("config"), "profiles", PROFILE),
                &["config/profiles.yaml: no profile named 2160p-compressed, used by 1 title"],
            ),
            (
                |dir| {
                    let tracker = "{adapter: btnn, url: 'https://a.example/'}";
                    write_item(&dir.join("config"), "trackers", "btn", tracker);
                },
                &["config/trackers.yaml: btn: no adapter named btnn"],
            ),
            (
                |dir| write_settings(dir, "server: {mode: active, log_levle: x}"),
                &[
                    "config/settings.yaml: server.log_levle: unknown key, did you mean `server.log_level`?",
                ],
            ),
            (
                |dir| {
                    let library = "{media_paths: [{id: films, path: /films, filsm: true}]}";
                    write_item(&dir.join("config"), "library", "library", library);
                },
                &["config/library.yaml: media_paths.films.filsm: unknown key, did you mean"],
            ),
            (
                |dir| {
                    write_item(
                        &dir.join("config"),
                        "profiles",
                        "any",
                        "{levels: [], old: 1}",
                    )
                },
                &["config/profiles.yaml: any: old: unknown key"],
            ),
        ];
        let refused = async |breaks: &[Break], wanted: &[&str]| {
            let dir = install().await;
            for broken in breaks {
                broken(dir.path());
            }
            let before = texts(dir.path());
            let error = start(dir.path())
                .err()
                .unwrap_or_else(|| panic!("{wanted:?}"));
            let error = error.to_string();
            let lines: Vec<&str> = error.split("\n       ").collect();
            assert_eq!(lines.len(), wanted.len(), "{error}");
            for (line, wanted) in lines.iter().zip(wanted) {
                assert!(line.starts_with(wanted), "{line}\nis not {wanted}");
            }
            assert_eq!(texts(dir.path()), before, "{error}");
        };
        for (broken, wanted) in &cases {
            refused(&[*broken], wanted).await;
        }
        // One start names every fault; the library and the settings each have one fault at a time.
        let all: Vec<Break> = [1, 0, 2, 4, 5, 6].map(|case| cases[case].0).into();
        let lines = [
            "config/library.yaml: missing",
            "config/lists.yaml: ",
            "config/settings.yaml: downloads.stuck_after: ",
            "config/profiles.yaml: any: ",
            "config/profiles.yaml: no profile named ",
            "config/trackers.yaml: btn: no adapter",
            HINT,
        ];
        refused(&all, &lines).await;
    }

    /// Else a scan adopts their files.
    #[tokio::test]
    async fn a_media_path_on_a_folder_of_bowerbirds_own_refuses_a_start() {
        let dir = install().await;
        for (folder, refusal) in [
            ("config/secrets", "apart from the secrets folder"),
            ("cache", "apart from the cache folder"),
            ("key", "apart from the key folder"),
            ("config", "does not hold the config folder"),
        ] {
            let path = dir.path().join(folder);
            let library = json!({"media_paths": [{"id": "own", "path": path}]});
            let config = dir.path().join("config");
            write_item(&config, "library", "library", &library.to_string());
            let error = start(dir.path()).err().expect("refused").to_string();
            assert!(error.contains(refusal), "{folder}: {error}");
        }
    }

    #[tokio::test]
    async fn a_missing_file_bowerbird_can_run_without_is_made_new() {
        let dir = install().await;
        let config = dir.path().join("config");
        let file = |name: &str| config.join(name);
        let new = texts(dir.path());
        write_item(&config, "lists", "gone", "{name: Gone}");
        let lost = [
            "adapters.yaml",
            "automations.yaml",
            "lists.yaml",
            "trackers.yaml",
        ];
        for name in lost {
            std::fs::remove_file(file(name)).expect("removed");
        }
        let app = start(dir.path()).expect("started");
        assert_eq!(texts(dir.path()), new);
        assert_eq!(warnings(&app).await, Vec::<Value>::new());
        let updates = updates(&app).await;
        let mut named: Vec<&str> = (updates.iter())
            // The test wrote these, as version 1.
            .filter(|event| event["update"]["file"] != "settings.yaml")
            .map(|event| {
                let notes = json!(["The file was missing and was created"]);
                assert_eq!(event["update"]["notes"], notes);
                event["update"]["file"].as_str().expect("a file")
            })
            .collect();
        named.sort_unstable();
        assert_eq!(named, lost);

        drop(app);

        // Every check runs after it.
        let tracker = "{adapter: mine, url: 'https://a.example/'}";
        write_item(&config, "trackers", "site", tracker);
        std::fs::remove_file(file("adapters.yaml")).expect("removed");
        let error = start(dir.path()).err().expect("refused").to_string();
        let wanted = "config/trackers.yaml: site: no adapter named mine";
        assert!(error.starts_with(wanted), "{error}");
        assert!(!file("adapters.yaml").exists());
    }

    #[tokio::test]
    async fn config_that_lacks_something_starts_without_a_warning() {
        type Write = fn(&Path);
        let cases: [(&str, Write); 3] = [
            ("no media path", |dir| {
                write_item(&dir.join("config"), "library", "library", "media_paths: []");
            }),
            ("a profile with no levels", |dir| {
                write_item(&dir.join("config"), "profiles", PROFILE, "levels: []");
            }),
            (
                "a secret not set, and a server that does not answer",
                |dir| {
                    let server =
                        "{url: 'http://127.0.0.1:9/', api_key: jellyfin_sink.home.api_key}";
                    write_item(&dir.join("config"), "jellyfin_sinks", "home", server);
                },
            ),
        ];
        for (name, edit) in cases {
            let dir = install().await;
            edit(dir.path());
            let before = texts(dir.path());
            let app = start(dir.path()).unwrap_or_else(|error| panic!("{name}: {error}"));
            assert_eq!(warnings(&app).await, Vec::<Value>::new(), "{name}");
            assert_eq!(texts(dir.path()), before, "{name}");
        }
    }

    /// The page's own case: an update makes its adapter need what the tracker does not give.
    #[tokio::test]
    async fn an_item_that_fails_its_own_check_is_off_with_a_warning_until_it_passes() {
        let dir = install().await;
        let config = dir.path().join("config");
        write_item(
            &config,
            "trackers",
            "site",
            "{name: Site, adapter: example-key, url: 'https://a.example/'}",
        );
        let app = start(dir.path()).expect("started");
        let open = warnings(&app).await;
        assert_eq!(open.len(), 1, "{open:?}");
        assert_eq!(open[0]["kind"], "item_off");
        let about = json!({"kind": "tracker", "id": "site", "name": "Site"});
        assert_eq!(open[0]["item"], about);
        let message = open[0]["message"].as_str().expect("a message");
        assert!(message.starts_with("Site is off: "), "{message}");
        drop(app);

        remove_item(&config, "trackers", "site");
        let automation = "{name: Mine, triggers: [title.placed], conditions: [{fact: kind, test: is, values: [film], not: true}], actions: {tag_add: [mine]}}";
        write_item(&config, "automations", "mine", automation);
        let app = start(dir.path()).expect("started");
        let open = warnings(&app).await;
        assert_eq!(open.len(), 1, "{open:?}");
        assert_eq!(open[0]["reason"], "conditions.0.not: unknown key");
        drop(app);

        remove_item(&config, "automations", "mine");
        let app = start(dir.path()).expect("started");
        assert_eq!(warnings(&app).await, Vec::<Value>::new());
    }

    /// The levels of [`PROFILE`] as the samples and two made-up releases after them ship them.
    const LEVELS: [&str; 3] = [
        "[{resolution: 2160p, min: 3GB/h, max: 23GB/h, target: 9GB/h, prefer_hdr: true}, {resolution: 1080p, min: 800MB/h, max: 30GB/h, target: 20GB/h}]",
        "[{resolution: 2160p, max: 25GB/h}]",
        "[{resolution: 2160p, max: 27GB/h}]",
    ];
    const MAX: [&str; 3] = ["23GB/h", "25GB/h", "27GB/h"];

    const fn field(
        item: &'static str,
        field: &'static str,
        from: &'static str,
        to: &'static str,
    ) -> Changed {
        Changed::Field {
            item,
            field,
            from,
            to,
        }
    }

    static PATCHES: [ConfigPatch; 2] = [
        ConfigPatch {
            note: "Larger 2160p films pass",
            changed: &[field(PROFILE, "levels", LEVELS[0], LEVELS[1])],
            migrate: None,
        },
        ConfigPatch {
            note: "Larger ones still",
            changed: &[field(PROFILE, "levels", LEVELS[1], LEVELS[2])],
            migrate: None,
        },
    ];

    const fn migrating(migrate: Migrate) -> [ConfigPatch; 1] {
        [ConfigPatch {
            note: "",
            changed: &[],
            migrate: Some(migrate),
        }]
    }

    /// Else an update leaves a new install and an old one with different values.
    #[test]
    fn the_last_value_of_every_patched_field_is_what_ships() {
        config_files(Path::new("")).assert_shipped();
    }

    /// Each value in the samples that a release replaces or drops.
    const REPLACED: [&str; 5] = ["500/d", "900/d", "90000/d", "1440/d", "30/s"];

    /// Every item by its kind and id, as its file has it.
    fn items_in(files: &ConfigFiles) -> BTreeMap<(&'static str, String), Value> {
        let (read, errors) = files.upgrades();
        assert!(errors.is_empty(), "{errors:?}");
        (read.into_iter())
            .flat_map(|file| {
                (file.before.into_iter()).map(move |(id, item)| ((file.kind, id), item))
            })
            .collect()
    }

    /// Each text, number and switch in `value`.
    fn values_in(value: &Value) -> Vec<String> {
        match value {
            Value::Object(keys) => keys.values().flat_map(values_in).collect(),
            Value::Array(items) => items.iter().flat_map(values_in).collect(),
            Value::String(text) => vec![text.clone()],
            value => vec![value.to_string()],
        }
    }

    /// Those of `values` that `other` lacks.
    fn without(mut values: Vec<String>, other: Option<&Value>) -> Vec<String> {
        for found in other.map(values_in).unwrap_or_default() {
            if let Some(at) = values.iter().position(|value| *value == found) {
                values.swap_remove(at);
            }
        }
        values
    }

    /// Those of a whole number's type, which no release changes.
    const TYPE_LIMITS: [f64; 4] = [0.0, i32::MIN as f64, i32::MAX as f64, u32::MAX as f64];

    /// Choices that `validate` refuses: a name rule is by Tag alone, and a dub is in a language.
    const REFUSED_CHOICES: [&str; 3] = [
        "settings naming naming.rules  conditions ",
        "adapter added_dub to \"original\"",
        "adapter added_dub to \"not_english\"",
    ];

    /// `value` in the unit its field's limits are in.
    fn number(shape: &str, value: &Value) -> Option<f64> {
        let text = value.as_str().unwrap_or_default();
        match shape {
            "span" => Some(text.parse::<Span>().ok()?.seconds() as f64),
            "size" => Some(text.parse::<Size>().ok()?.bytes() as f64),
            "percent" => Some(text.parse::<Percent>().ok()?.value()),
            _ => value.as_f64(),
        }
    }

    /// The keys of `fields`, and of those under them, that none of `items` sets, and each choice
    /// and limit that none sets one to.
    fn unset(whose: &str, fields: &Value, items: &[&Value]) -> Vec<String> {
        let mut missing = Vec::new();
        for field in fields.as_array().expect("fields") {
            let key = field["key"].as_str().expect("a key");
            let at = format!("/{}", key.replace('.', "/"));
            let set: Vec<&Value> = match key {
                "*" => continue, // Its adapter names them.
                "" => items.to_vec(),
                _ => items.iter().filter_map(|item| item.pointer(&at)).collect(),
            };
            let whose = format!("{whose} {key}");
            if set.is_empty() {
                missing.push(whose);
                continue;
            }
            let shape = field["shape"].as_str().unwrap_or_default();
            let choices = field["choices"].as_array().into_iter().flatten();
            let choices = choices.filter(|choice| !set.contains(choice));
            missing.extend(choices.map(|choice| format!("{whose} to {choice}")));
            for limit in ["minimum", "maximum"] {
                if let Some(end) = field[limit].as_f64()
                    && !TYPE_LIMITS.contains(&end)
                    && !set.iter().any(|set| number(shape, set) == Some(end))
                {
                    missing.push(format!("{whose} to its {limit} {end}"));
                }
            }
            missing.extend(unset(&whose, &field["fields"], items));
            if field["item"].is_object() {
                let inner = set.iter().flat_map(|set| match set {
                    Value::Object(values) => values.values().collect(),
                    Value::Array(values) => values.iter().collect(),
                    _ => Vec::new(),
                });
                let item = json!([field["item"]]);
                missing.extend(unset(&whose, &item, &inner.collect::<Vec<_>>()));
            }
        }
        missing
    }

    /// Starts on each sample of each release with the `files` of a later one, then again with the
    /// version of each file set back. Answers each refused start, item that is off, value of the
    /// person that is gone, secret that is dropped, item that the second start changes, key, choice
    /// or limit that no sample sets and item of an install nobody edited that is not as shipped.
    fn faults_on_the_samples(files: impl Fn(&Path) -> ConfigFiles) -> Vec<String> {
        let (mut faults, mut all, mut fields) = (Vec::new(), Vec::new(), json!({}));
        let folders = |folder: &Path| {
            let folders = std::fs::read_dir(folder).expect("a folder");
            let mut folders: Vec<_> = folders.map(|one| one.expect("one").path()).collect();
            folders.sort();
            folders
        };
        let new_install = tempfile::tempdir().expect("temp dir");
        let ships = files(new_install.path());
        ships.write_missing().expect("written");
        for release in folders(&sample_releases()) {
            let unedited = items_in(&config_files_in(&release.join("new-install")));
            for folder in folders(&release) {
                let name = folder.file_name().unwrap_or_default().to_string_lossy();
                let dir = install_of(&folder);
                let files = files(dir.path());
                let before = items_in(&files);
                let mut started = Vec::new();
                // Its end closes the files that the tasks of both starts hold.
                let runtime = tokio::runtime::Runtime::new().expect("a runtime");
                runtime.block_on(async {
                    for _ in 0..2 {
                        let sources = SourceConstants::default();
                        let app = match crate::try_app_on(dir.path(), files.clone(), sources) {
                            Ok(app) => app,
                            Err(error) => {
                                faults.push(format!("{name}: {error}"));
                                break;
                            }
                        };
                        let open = warnings(&app).await.into_iter();
                        let off = open.filter(|open| open["kind"] == "item_off");
                        faults.extend(off.map(|open| format!("{name}: {}", open["message"])));
                        started.push(items_in(&files));
                        fields = call(&app, "config_schema", json!({})).await["fields"].take();
                        fields["settings"] =
                            call(&app, "settings_get", json!({})).await["fields"].take();
                        for file in files.names() {
                            set_version_back(&files.path(file));
                        }
                    }
                });
                drop(runtime);
                let [first, second] = &started[..] else {
                    continue;
                };
                for ((kind, id), item) in first {
                    let key = &(*kind, id.clone());
                    if second.get(key) != Some(item) {
                        faults.push(format!("{name}: {kind} {id} is another the second time"));
                    }
                    let theirs = before.get(key).map(values_in).unwrap_or_default();
                    let theirs = without(theirs, unedited.get(key));
                    let gone = without(theirs, Some(item)).into_iter();
                    let gone = gone.filter(|value| !REPLACED.contains(&value.as_str()));
                    faults.extend(gone.map(|value| format!("{name}: {kind} {id} lost {value}")));
                }
                if name == "new-install" {
                    let others = items_in(&ships).into_iter();
                    let others = others.filter(|(key, item)| first.get(key) != Some(item));
                    faults.extend(
                        others.map(|((kind, id), _)| {
                            format!("{name}: {kind} {id} is not as shipped")
                        }),
                    );
                }
                all.extend(started.swap_remove(0));
            }
        }
        for (kind, fields) in fields.as_object().expect("fields by kind") {
            let items = all.iter().filter(|((of, _), _)| of == kind);
            let items: Vec<&Value> = items.map(|(_, item)| item).collect();
            let missing = unset(kind, fields, &items).into_iter();
            let missing =
                missing.filter(|key| !REFUSED_CHOICES.iter().any(|one| key.starts_with(one)));
            faults.extend(missing.map(|key| format!("no sample sets {key}")));
        }
        faults
    }

    #[test]
    fn every_older_config_starts_and_keeps_what_the_person_set() {
        let files = |dir: &Path| config_files(&dir.join("config"));
        assert_eq!(faults_on_the_samples(files), Vec::<String>::new());
    }

    /// It is how a later edit of a released patch is found, or a change in their order: the install
    /// at that version then ends with other values than what ships.
    #[test]
    fn the_newest_version_of_each_file_has_a_new_install_sample() {
        let version = |path: &Path| {
            let text = std::fs::read_to_string(path).expect("text");
            let line = text.lines().find_map(|line| line.strip_prefix("version: "));
            line.and_then(|version| version.parse::<u32>().ok())
        };
        let dir = tempfile::tempdir().expect("temp dir");
        let files = config_files(dir.path());
        files.write_missing().expect("written");
        for file in files.names() {
            let releases = std::fs::read_dir(sample_releases()).expect("a folder");
            let sampled = releases.map(|release| {
                let release = release.expect("one").path();
                version(&release.join("new-install").join(format!("{file}.yaml")))
            });
            assert_eq!(
                sampled.max().flatten(),
                version(&files.path(file)),
                "{file}"
            );
        }
    }

    #[test]
    fn a_patch_that_breaks_a_config_is_found() {
        /// The settings of a release that runs `last` after today's patches.
        fn settings(last: Migrate) -> KindFile {
            let today = settings_config_patches::PATCHES.iter();
            let patches: Vec<ConfigPatch> = (today.map(|patch| patch.migrate))
                .chain([Some(last)])
                .map(|migrate| ConfigPatch {
                    note: "",
                    changed: &[],
                    migrate,
                })
                .collect();
            KindFile::settings(patches.leak(), json!({"server": {"mode": "shadow"}}))
        }
        // The same of each release's samples counts once.
        let faults = |last: Migrate| {
            let mut found = faults_on_the_samples(|dir| files_with(dir, settings(last)));
            found.sort();
            found.dedup();
            found
        };
        // Drops a value.
        let found = faults(|settings| {
            settings.remove("http");
            Ok(())
        });
        let want = [
            "by-hand: settings settings lost 90s",
            "full: settings settings lost 45s",
            "highest: settings settings lost 5m",
            "lowest: settings settings lost 10s",
            "no sample sets settings http",
        ];
        assert_eq!(found, want);

        // Makes another value every time.
        let found = faults(|settings| {
            let scoring = settings.get_mut("scoring").and_then(Value::as_object_mut);
            if let Some(hdr) = scoring.and_then(|scoring| scoring.get_mut("hdr")) {
                *hdr = json!(hdr.as_i64().unwrap_or_default() * 10);
            }
            Ok(())
        });
        let want = [
            "full: settings settings is another the second time",
            "full: settings settings lost 110",
            "tuned: settings settings is another the second time",
            "tuned: settings settings lost 50",
        ];
        assert_eq!(found, want);

        // Leaves settings that no start takes.
        let found = faults(|settings| {
            if let Some(server) = settings.get_mut("server").and_then(Value::as_object_mut) {
                server.remove("mode");
            }
            Ok(())
        });
        assert!(found[0].contains("server.mode: missing"), "{found:?}");

        // A shipped file edited with no patch: a fault in the sample of each release.
        let mut found = faults_on_the_samples(|dir| {
            let mut shipped = bowerbird_profiles::SHIPPED.to_vec();
            shipped[0].1 = "levels: [{resolution: 2160p}]";
            files_with(dir, KindFile::of::<Profile>(&[], &shipped))
        });
        found.dedup();
        let id = bowerbird_profiles::SHIPPED[0].0;
        let want = format!("new-install: profile {id} is not as shipped");
        assert_eq!(found, [want]);
    }

    fn max(dir: &Path) -> Value {
        let item = read_item(&dir.join("config"), "profiles", PROFILE).expect("the profile");
        item["levels"][0]["max"].clone()
    }

    #[tokio::test]
    async fn an_update_is_in_activity_with_its_notes_and_diff() {
        let dir = install_of(&sample("new-install"));
        let app = start_shipping(dir.path(), &PATCHES, LEVELS[2]).expect("started");
        assert_eq!(max(dir.path()), MAX[2]);
        let events = updates_of(&app, "profiles.yaml").await;
        assert_eq!(events.len(), 1, "{events:?}");
        let update = json!({"file": "profiles.yaml", "from": 1, "to": 3, "held_back": [],
            "notes": ["Larger 2160p films pass", "Larger ones still"]});
        assert_eq!(events[0]["update"], update);
        let by = events[0]["by"].as_str().expect("by");
        assert!(by.starts_with("Bowerbird "), "{by}");
        let change = &events[0]["changes"][0]["values"][0];
        assert_eq!(change["from"][0]["max"], MAX[0], "{change}");
        assert_eq!(change["to"][0]["max"], MAX[2], "{change}");
        assert_eq!(warnings(&app).await, Vec::<Value>::new());
        drop(app);
        let app = start_shipping(dir.path(), &PATCHES, LEVELS[2]).expect("started");
        let events = updates_of(&app, "profiles.yaml").await;
        assert_eq!(events.len(), 1, "one event for one update");
    }

    #[tokio::test]
    async fn a_conflict_keeps_yours_until_ours_is_picked_and_each_update_asks_again() {
        const MINE: &str = "18GB/h";
        for answer in ["yours", "ours", "dismiss all"] {
            let dir = install_of(&sample("tuned"));
            let app = start_shipping(dir.path(), &PATCHES[..1], LEVELS[1]).expect("started");
            assert_eq!(max(dir.path()), MINE, "{answer}");
            let open = warnings(&app).await;
            assert_eq!(open.len(), 1, "{open:?}");
            assert_eq!(open[0]["kind"], "update_conflict");
            assert_eq!(open[0]["answers"], json!(["yours", "ours"]));
            assert_eq!(open[0]["item"]["field"], "levels");
            let id = open[0]["id"].clone();
            let held = &updates_of(&app, "profiles.yaml").await[0]["update"]["held_back"];
            let field = json!({"kind": "profile", "id": PROFILE, "name": PROFILE,
                "field": "levels", "warning_id": id});
            assert_eq!(*held, json!([field]));
            let shown = call(&app, "warning_get", json!({"warning_id": id})).await;
            assert_eq!(shown["yours"][0]["max"], MINE, "{shown}");
            assert_eq!(shown["ours"][0]["max"], MAX[1], "{shown}");

            // Not picked: a restart asks once still.
            drop(app);
            let app = start_shipping(dir.path(), &PATCHES[..1], LEVELS[1]).expect("started");
            let open = warnings(&app).await;
            assert_eq!(open.len(), 1, "{answer}");
            assert_eq!(max(dir.path()), MINE, "no answer: yours stays");

            let pick = json!({"warning_id": id, "answer": answer});
            match answer {
                "dismiss all" => call(&app, "warning_dismiss", json!({})).await,
                _ => call(&app, "warning_answer", pick).await,
            };
            assert_eq!(warnings(&app).await, Vec::<Value>::new(), "{answer}");
            let kept = if answer == "ours" { MAX[1] } else { MINE };
            assert_eq!(max(dir.path()), kept, "{answer}");
            let item = read_item(&dir.path().join("config"), "profiles", PROFILE).expect("there");
            assert_eq!(item["description"], "Mine", "the other edit stays");
            drop(app);

            let app = start_shipping(dir.path(), &PATCHES, LEVELS[2]).expect("started");
            let (now, asks) = if answer == "ours" {
                (MAX[2], 0)
            } else {
                (MINE, 1)
            };
            assert_eq!(max(dir.path()), now, "{answer}");
            assert_eq!(warnings(&app).await.len(), asks, "{answer}");
        }
    }

    /// BEHAVIORS 9.52: a value that would refuse the start is left to the person, and a save of it
    /// is refused too. The other items are updated.
    #[tokio::test]
    async fn an_update_that_would_refuse_the_start_is_left_out() {
        static WIDER: [ConfigPatch; 1] = [ConfigPatch {
            note: "Wider",
            changed: &[
                field(PROFILE, "tolerance", "", "100%"),
                field("any", "tolerance", "", "30%"),
            ],
            migrate: None,
        }];
        let dir = install_of(&sample("new-install"));
        let shipped = [(PROFILE, "tolerance: 100%"), ("any", "tolerance: 30%")];
        let file = KindFile::of::<Profile>(&WIDER, &shipped);
        let app = start_with(dir.path(), file).expect("started");
        let open = warnings(&app).await;
        assert_eq!(open.len(), 1, "{open:?}");
        assert_eq!(open[0]["item"]["id"], PROFILE);
        assert_eq!(open[0]["item"]["field"], "tolerance");
        let any = read_item(&dir.path().join("config"), "profiles", "any").expect("there");
        assert_eq!(any["tolerance"], "30%");
        let pick = json!({"warning_id": open[0]["id"], "answer": "ours"});
        let caller = Caller::User(UserId::generate());
        let refused = (app.registry)
            .call(CallContext { caller }, "warning_answer", pick)
            .await
            .expect_err("refused");
        assert!(format!("{refused:?}").contains("under 100%"), "{refused:?}");
        assert_eq!(warnings(&app).await.len(), 1);
    }

    /// The adapter passes its own check, and its tracker does not.
    #[tokio::test]
    async fn an_update_that_would_turn_another_item_off_is_left_out() {
        static PIN: [ConfigPatch; 1] = [ConfigPatch {
            note: "Needs a pin",
            changed: &[field(
                "rss-search",
                "variables",
                "",
                "[{name: pin, label: Pin}]",
            )],
            migrate: None,
        }];
        let dir = install_of(&sample("own-script"));
        set_version_back(&dir.path().join("config/adapters.yaml"));
        let adapter = || read_item(&dir.path().join("config"), "adapters", "rss-search");
        let was = adapter().expect("there");
        let ours = [("rss-search", "variables: [{name: pin, label: Pin}]")];
        let file = KindFile::of::<Adapter>(&PIN, &ours);
        let open = warnings(&start_with(dir.path(), file).expect("started")).await;
        assert_eq!(open.len(), 1, "{open:?}");
        assert_eq!(open[0]["kind"], "update_conflict");
        assert_eq!(open[0]["item"]["field"], "variables");
        assert_eq!(adapter(), Some(was));
    }

    /// At every start. The rules are those of an item that fails its own check.
    #[tokio::test]
    async fn a_value_that_migrate_cannot_read_stays_and_refuses_the_start_or_turns_the_item_off() {
        static UNREADABLE: [ConfigPatch; 1] = migrating(|item| {
            for key in ["server", "levels", "film_points"] {
                move_key(item, key, "other", |_| None)?;
            }
            Ok(())
        });
        let refused = [
            (
                KindFile::settings(&UNREADABLE, json!({})),
                "config/settings.yaml: server: cannot read ",
            ),
            (
                KindFile::of::<Profile>(&UNREADABLE, &[]),
                "config/profiles.yaml: any: levels: cannot read ",
            ),
        ];
        for (file, want) in refused {
            let dir = install_of(&sample("own-script"));
            let before = texts(dir.path());
            let error = start_with(dir.path(), file).err().expect("refused");
            assert!(error.to_string().contains(want), "{error}");
            assert_eq!(texts(dir.path()), before, "{want}");
        }

        let dir = install_of(&sample("own-script"));
        let tracker = || read_item(&dir.path().join("config"), "trackers", "lantern");
        let was = tracker();
        for _ in 0..2 {
            let file = KindFile::of::<Tracker>(&UNREADABLE, &[]);
            let mut open = warnings(&start_with(dir.path(), file).expect("started")).await;
            open.retain(|warning| warning["kind"] == "item_off");
            assert_eq!(open.len(), 1, "{open:?}");
            let message = open[0]["message"].as_str().expect("a message");
            let want = "lantern is off: film_points: cannot read 20";
            assert!(message.starts_with(want), "{message}");
            assert_eq!(tracker(), was);
        }
    }

    /// Put in by hand, or saved by an older Bowerbird. A start with nothing to migrate writes and
    /// logs nothing.
    #[tokio::test]
    async fn an_item_in_an_older_format_is_migrated_in_a_file_of_the_newest_version() {
        static RENAMED: [ConfigPatch; 1] = migrating(|tracker| {
            move_key(tracker, "film_points", "show_points", |points| {
                Some(points.clone())
            })
        });
        let start =
            |dir: &Path| start_with(dir, KindFile::of::<Tracker>(&RENAMED, &[])).expect("started");
        let told = async |app: &App| updates_of(app, "trackers.yaml").await.len();
        let dir = install_of(&sample("own-script"));
        let config = dir.path().join("config");
        let old = read_item(&config, "trackers", "lantern").expect("there");
        drop(start(dir.path()));
        write_item(&config, "trackers", "pasted", &old.to_string());
        let app = start(dir.path());
        let pasted = read_item(&config, "trackers", "pasted").expect("there");
        assert_eq!(pasted["show_points"], 20, "{pasted}");
        assert_eq!(told(&app).await, 2);
        drop(app);
        let before = texts(dir.path());
        assert_eq!(told(&start(dir.path())).await, 2);
        assert_eq!(texts(dir.path()), before);
    }

    /// The event is stored first, so this is a start that stops between the two as well.
    #[tokio::test]
    async fn a_file_that_cannot_be_written_ends_the_start_and_the_next_one_updates_it() {
        let dir = install_of(&sample("new-install"));
        // The temporary file's name is taken by a folder, so creating it fails.
        let taken = dir.path().join("config/.profiles.yaml.tmp");
        std::fs::create_dir(&taken).expect("made");
        let profiles = || texts(dir.path()).remove("profiles.yaml");
        let before = profiles();
        let error = start_shipping(dir.path(), &PATCHES, LEVELS[2])
            .err()
            .expect("refused");
        std::fs::remove_dir(&taken).expect("removed");
        let error = error.to_string();
        assert!(error.starts_with("config/profiles.yaml: "), "{error}");
        assert_eq!(profiles(), before);

        let app = start_shipping(dir.path(), &PATCHES, LEVELS[2]).expect("started");
        assert_eq!(max(dir.path()), MAX[2]);
        let told = updates_of(&app, "profiles.yaml").await.len();
        assert_eq!(told, 2, "both starts told of it");
    }

    #[tokio::test]
    async fn a_newer_file_starts_unchanged_with_a_warning_until_bowerbird_is_as_new() {
        let dir = install_of(&sample("new-install"));
        drop(start_shipping(dir.path(), &PATCHES, LEVELS[2]).expect("started"));
        let before = texts(dir.path());
        let app = start_shipping(dir.path(), &PATCHES[..1], LEVELS[1]).expect("started");
        assert_eq!(texts(dir.path()), before);
        let open = warnings(&app).await;
        assert_eq!(open.len(), 1, "{open:?}");
        assert_eq!(open[0]["kind"], "newer_file");
        let message = open[0]["message"].as_str().expect("a message");
        assert!(
            message.starts_with("profiles.yaml is from Bowerbird "),
            "{message}"
        );
        assert!(open[0]["written_by"].is_string(), "{open:?}");
        drop(app);
        let app = start_shipping(dir.path(), &PATCHES, LEVELS[2]).expect("started");
        assert_eq!(warnings(&app).await, Vec::<Value>::new());
    }
}
