//! What a start does with the config files: reads them, refuses config Bowerbird cannot work with,
//! and brings each to what this version ships.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::Path;

use bowerbird_automations::Automation;
use bowerbird_core::id::{AdapterId, IndexerId, ProfileId};
use bowerbird_core::store::{Store, StoreError, event_log};
use bowerbird_core::{ConfigKind, Library, Profile, WarningItem};
use bowerbird_indexers::{Adapter, Tracker};
use bowerbird_lists::List;
use bowerbird_settings::config::{
    Config, ConfigFiles, FailedItem, FileError, FileProblem, KindFile, Upgrade,
};
use bowerbird_settings::{Field, Origin, Settings, SettingsError};
use bowerbird_wants::warning::{self, AboutItem};
use rusqlite::Connection;
use serde_json::json;

use crate::config_warnings;

pub(crate) const DATABASE: &str = "bowerbird.db";

/// Every config file, as the one in `state` this Bowerbird reads and writes.
pub(crate) fn config_files(state: &Path) -> ConfigFiles {
    let profiles =
        KindFile::of::<Profile>(bowerbird_profiles::PATCHES, bowerbird_profiles::SHIPPED);
    config_files_with(state, profiles)
}

fn config_files_with(state: &Path, profiles: KindFile) -> ConfigFiles {
    let new = json!({"server": {"mode": "shadow"}});
    let files = vec![
        KindFile::settings(&[], new),
        KindFile::of::<Library>(&[], &[]),
        profiles,
        KindFile::of::<Adapter>(bowerbird_indexers::PATCHES, bowerbird_indexers::SHIPPED),
        KindFile::of::<Automation>(
            bowerbird_automations::PATCHES,
            bowerbird_automations::SHIPPED,
        ),
        KindFile::of::<Tracker>(&[], &[]),
        KindFile::of::<List>(&[], &[]),
        KindFile::of::<bowerbird::events::PlexServer>(&[], &[]),
        KindFile::of::<bowerbird::events::JellyfinSink>(&[], &[]),
    ];
    ConfigFiles::new(state.join("config"), files)
}

/// Writes the files of a new install. Before the database is made, so a start that ends between
/// the two is one again. Blocks on file I/O.
pub(crate) fn write_new(state: &Path, files: &ConfigFiles) -> anyhow::Result<()> {
    if !state.join(DATABASE).try_exists()? {
        files.write_missing()?;
    }
    Ok(())
}

/// What a start found, for [`START_CHECKS`].
struct Sources<'a> {
    files: &'a [FileError],
    settings: &'a [SettingsError],
    /// Every item that fails its own check.
    failed: &'a [FailedItem],
    /// Loaded or not. `None` when the file cannot be read, as for `adapters`.
    profiles: Option<BTreeSet<ProfileId>>,
    adapters: Option<BTreeSet<AdapterId>>,
    trackers: BTreeMap<IndexerId, Tracker>,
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
    library_is_valid,
    profiles_are_valid,
    titles_have_a_profile,
    trackers_have_an_adapter,
];

fn files_are_readable(from: &Sources<'_>) -> Vec<StartError> {
    let errors = from.files.iter();
    errors.map(|error| StartError(error.to_string())).collect()
}

fn settings_are_valid(from: &Sources<'_>) -> Vec<StartError> {
    let unread = (from.files.iter()).any(|error| error.name == "settings");
    let in_file = |error: &&SettingsError| {
        matches!(
            error,
            SettingsError::File(_)
                | SettingsError::Invalid {
                    origin: Origin::File(_),
                    ..
                }
        )
    };
    (from.settings.iter())
        .filter(|error| !(unread && in_file(error)))
        .map(|error| StartError(error.to_string()))
        .collect()
}

fn library_is_valid(from: &Sources<'_>) -> Vec<StartError> {
    failed(from, Library::KEY, |_, error| {
        StartError::new("library.yaml", error)
    })
}

fn profiles_are_valid(from: &Sources<'_>) -> Vec<StartError> {
    failed(from, Profile::KEY, |id, error| {
        StartError::new("profiles.yaml", format!("{id}: {error}"))
    })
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

/// A line for each check the items of `kind` fail.
fn failed(
    from: &Sources<'_>,
    kind: &str,
    line: impl Fn(&str, String) -> StartError,
) -> Vec<StartError> {
    (from.failed.iter())
        .filter(|item| item.kind == kind)
        .flat_map(|item| item.errors.iter().map(|error| (&item.id, error)))
        .map(|(id, error)| line(id, config_warnings::says(error)))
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
    let (upgrades, files) = config.files().upgrades();
    let off = config.failed();
    let from = Sources {
        files: &files,
        settings: settings.errors(),
        failed: &off,
        profiles: config.ids_on_disk::<Profile>().ok(),
        adapters: config.ids_on_disk::<Adapter>().ok(),
        trackers: config.on_disk::<Tracker>().unwrap_or_default(),
        titles: store.call_at_start(|c| bowerbird_wants::want::titles_by_profile(c))?,
    };
    let mut lines: Vec<String> = (START_CHECKS.iter())
        .flat_map(|check| check(&from))
        .map(|StartError(line)| line)
        .collect();
    if lines.is_empty() {
        return Ok(Checked { upgrades, off });
    }
    let missing = |error: &FileError| matches!(error.problem, FileProblem::Missing);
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

    /// Each file a newer Bowerbird wrote, and that Bowerbird.
    fn newer(&self, connection: &Connection) -> Result<BTreeMap<String, String>, StoreError> {
        let newer = self.upgrades.iter().filter(|upgrade| upgrade.is_newer());
        newer
            .map(|upgrade| {
                let file = format!("{}.yaml", upgrade.name);
                let by = event_log::config_updated_by(connection, &file)?;
                Ok((file, by.unwrap_or_else(|| "a newer Bowerbird".to_owned())))
            })
            .collect()
    }

    fn conflicts(&self) -> Vec<AboutItem> {
        let version = bowerbird_core::build::version();
        let of = |upgrade: &Upgrade| {
            let about = |conflict: &bowerbird_settings::config::Conflict| AboutItem {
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
        for upgrade in self.upgrades.iter().filter(|upgrade| upgrade.changes()) {
            files.write(upgrade.name, &upgrade.after)?;
        }
        Ok(())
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

    use bowerbird_settings::config::ConfigPatch;
    use bowerbird_settings::testing::{read_item, remove_item, write_item};
    use serde_json::{Value, json};

    use super::*;
    use crate::testing::{call, write_settings};
    use crate::{App, SourceConstants};

    const PROFILE: &str = "2160p-compressed";
    const HINT: &str = "Check that the config folder is mounted, or put the files back";

    fn start(dir: &Path) -> anyhow::Result<App> {
        crate::try_app_in(dir, SourceConstants::default())
    }

    /// A start of a Bowerbird that ships `profile` as [`PROFILE`] after `patches`.
    fn start_shipping(
        dir: &Path,
        patches: &'static [ConfigPatch],
        profile: &str,
    ) -> anyhow::Result<App> {
        let profiles = KindFile::of::<Profile>(patches, &[(PROFILE, profile)]);
        let files = config_files_with(&dir.join("state"), profiles);
        crate::try_app_on(dir, files, SourceConstants::default())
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
        let files = std::fs::read_dir(dir.join("state/config")).expect("the config folder");
        files
            .map(|file| {
                let file = file.expect("a file");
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
        let state = dir.path().join("state");
        std::fs::create_dir_all(&state).expect("the state folder");
        let files = config_files(&state);
        write_new(&state, &files).expect("written");
        let texts = texts(dir.path());
        assert_eq!(texts.len(), files.names().count());
        assert!(texts["settings.yaml"].contains("mode: shadow"), "{texts:?}");
        for (id, _) in bowerbird_profiles::SHIPPED {
            assert!(read_item(&state, "profiles", id).is_some(), "{id}");
        }

        std::fs::write(state.join(DATABASE), "").expect("a database");
        std::fs::remove_file(state.join("config/profiles.yaml")).expect("removed");
        write_new(&state, &files).expect("nothing to do");
        assert!(!state.join("config/profiles.yaml").exists());
    }

    #[tokio::test]
    async fn each_fault_refuses_a_start_which_writes_nothing() {
        type Break = fn(&Path);
        let cases: [(Break, &[&str]); 7] = [
            (
                |dir| std::fs::remove_file(dir.join("state/config/library.yaml")).expect("removed"),
                &["config/library.yaml: missing", HINT],
            ),
            (
                |dir| {
                    std::fs::write(dir.join("state/config/lists.yaml"), "lists: [")
                        .expect("written")
                },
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
                        &dir.join("state"),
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
                    write_item(&dir.join("state"), "profiles", "any", levels);
                },
                &["config/profiles.yaml: any: levels.0.min: "],
            ),
            (
                |dir| remove_item(&dir.join("state"), "profiles", PROFILE),
                &["config/profiles.yaml: no profile named 2160p-compressed, used by 1 title"],
            ),
            (
                |dir| {
                    let tracker = "{adapter: btnn, url: 'https://a.example/'}";
                    write_item(&dir.join("state"), "trackers", "btn", tracker);
                },
                &["config/trackers.yaml: btn: no adapter named btnn"],
            ),
        ];
        let refused = async |breaks: &[Break], wanted: &[&str]| {
            let dir = install().await;
            for broken in breaks {
                broken(dir.path());
            }
            let before = texts(dir.path());
            let error = start(dir.path()).err().expect("refused").to_string();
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

    #[tokio::test]
    async fn config_that_lacks_something_starts_without_a_warning() {
        type Write = fn(&Path);
        let cases: [(&str, Write); 4] = [
            ("no media path", |dir| {
                write_item(&dir.join("state"), "library", "library", "media_paths: []");
            }),
            ("a profile with no levels", |dir| {
                write_item(&dir.join("state"), "profiles", PROFILE, "levels: []");
            }),
            (
                "a secret not set, and a server that does not answer",
                |dir| {
                    let server =
                        "{url: 'http://127.0.0.1:9/', api_key: jellyfin_sink.home.api_key}";
                    write_item(&dir.join("state"), "jellyfin_sinks", "home", server);
                },
            ),
            ("a key no item has", |dir| {
                let profile = "{levels: [], from_a_newer_one: 1}";
                write_item(&dir.join("state"), "profiles", "mine", profile);
            }),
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
        let state = dir.path().join("state");
        write_item(
            &state,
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

        remove_item(&state, "trackers", "site");
        let app = start(dir.path()).expect("started");
        assert_eq!(warnings(&app).await, Vec::<Value>::new());
    }

    const LEVELS: [&str; 3] = ["20GB/h", "23GB/h", "25GB/h"];

    /// [`PROFILE`] as version 1, 2 or 3 ships it.
    const V1: &str = "levels: [{resolution: 2160p, max: 20GB/h}]";
    const V2: &str = "levels: [{resolution: 2160p, max: 23GB/h}]";
    const V3: &str = "levels: [{resolution: 2160p, max: 25GB/h}]";
    static PATCHES: [ConfigPatch; 2] = [
        ConfigPatch {
            note: "Larger 2160p films pass",
            before: &[(PROFILE, V1)],
            shape: None,
        },
        ConfigPatch {
            note: "Larger ones still",
            before: &[(PROFILE, V2)],
            shape: None,
        },
    ];

    fn max(dir: &Path) -> Value {
        let item = read_item(&dir.join("state"), "profiles", PROFILE).expect("the profile");
        item["levels"][0]["max"].clone()
    }

    /// An install on version 1 whose person has `profile`.
    async fn on_version_1(profile: &str) -> tempfile::TempDir {
        let dir = install().await;
        write_item(&dir.path().join("state"), "profiles", PROFILE, profile);
        dir
    }

    #[tokio::test]
    async fn an_update_is_in_activity_with_its_notes_and_diff() {
        let dir = on_version_1(V1).await;
        let app = start_shipping(dir.path(), &PATCHES, V3).expect("started");
        assert_eq!(max(dir.path()), LEVELS[2]);
        let events = updates(&app).await;
        assert_eq!(events.len(), 1, "{events:?}");
        let update = json!({"file": "profiles.yaml", "from": 1, "to": 3, "held_back": [],
            "notes": ["Larger 2160p films pass", "Larger ones still"]});
        assert_eq!(events[0]["update"], update);
        let by = events[0]["by"].as_str().expect("by");
        assert!(by.starts_with("Bowerbird "), "{by}");
        let change = &events[0]["changes"][0]["values"][0];
        assert_eq!(change["from"][0]["max"], LEVELS[0], "{change}");
        assert_eq!(change["to"][0]["max"], LEVELS[2], "{change}");
        assert_eq!(warnings(&app).await, Vec::<Value>::new());
        drop(app);
        let app = start_shipping(dir.path(), &PATCHES, V3).expect("started");
        assert_eq!(updates(&app).await.len(), 1, "one event for one update");
    }

    #[tokio::test]
    async fn a_conflict_keeps_yours_until_ours_is_picked_and_each_update_asks_again() {
        const MINE: &str = "{description: Mine, levels: [{resolution: 2160p, max: 21GB/h}]}";
        for answer in ["yours", "ours"] {
            let dir = on_version_1(MINE).await;
            let app = start_shipping(dir.path(), &PATCHES[..1], V2).expect("started");
            assert_eq!(max(dir.path()), "21GB/h", "{answer}");
            let open = warnings(&app).await;
            assert_eq!(open.len(), 1, "{open:?}");
            assert_eq!(open[0]["kind"], "update_conflict");
            assert_eq!(open[0]["answers"], json!(["yours", "ours"]));
            assert_eq!(open[0]["item"]["field"], "levels");
            let id = open[0]["id"].clone();
            let held = &updates(&app).await[0]["update"]["held_back"];
            let field = json!({"kind": "profile", "id": PROFILE, "name": PROFILE,
                "field": "levels", "warning_id": id});
            assert_eq!(*held, json!([field]));
            call(&app, "warning_dismiss", json!({})).await;
            assert!(warnings(&app).await[0]["dismissed"].is_null());
            let shown = call(&app, "warning_get", json!({"warning_id": id})).await;
            assert_eq!(shown["yours"][0]["max"], "21GB/h", "{shown}");
            assert_eq!(shown["ours"][0]["max"], LEVELS[1], "{shown}");

            // Not picked: a restart asks once still.
            drop(app);
            let app = start_shipping(dir.path(), &PATCHES[..1], V2).expect("started");
            assert_eq!(warnings(&app).await.len(), 1, "{answer}");

            let pick = json!({"warning_id": id, "answer": answer});
            call(&app, "warning_answer", pick).await;
            assert_eq!(warnings(&app).await, Vec::<Value>::new(), "{answer}");
            let kept = if answer == "ours" {
                LEVELS[1]
            } else {
                "21GB/h"
            };
            assert_eq!(max(dir.path()), kept, "{answer}");
            let item = read_item(&dir.path().join("state"), "profiles", PROFILE).expect("there");
            assert_eq!(item["description"], "Mine", "the other edit stays");
            drop(app);

            let app = start_shipping(dir.path(), &PATCHES, V3).expect("started");
            let (now, asks) = if answer == "ours" {
                (LEVELS[2], 0)
            } else {
                ("21GB/h", 1)
            };
            assert_eq!(max(dir.path()), now, "{answer}");
            assert_eq!(warnings(&app).await.len(), asks, "{answer}");
        }
    }

    /// The event is stored first, so this is a start that stops between the two as well.
    #[tokio::test]
    async fn a_file_that_cannot_be_written_ends_the_start_and_the_next_one_updates_it() {
        let dir = on_version_1(V1).await;
        let folder = dir.path().join("state/config");
        let allow = |mode: u32| {
            let mode = std::fs::Permissions::from_mode(mode);
            std::fs::set_permissions(&folder, mode).expect("permissions");
        };
        allow(0o555);
        let before = texts(dir.path());
        let error = start_shipping(dir.path(), &PATCHES, V3)
            .err()
            .expect("refused");
        allow(0o755);
        let error = error.to_string();
        assert!(error.starts_with("config/profiles.yaml: "), "{error}");
        assert!(error.contains("ermission denied"), "{error}");
        assert_eq!(texts(dir.path()), before);

        let app = start_shipping(dir.path(), &PATCHES, V3).expect("started");
        assert_eq!(max(dir.path()), LEVELS[2]);
        assert_eq!(updates(&app).await.len(), 2, "both starts told of it");
    }

    #[tokio::test]
    async fn a_newer_file_starts_unchanged_with_a_warning_until_bowerbird_is_as_new() {
        let dir = on_version_1(V1).await;
        drop(start_shipping(dir.path(), &PATCHES, V3).expect("started"));
        let before = texts(dir.path());
        let app = start_shipping(dir.path(), &PATCHES[..1], V2).expect("started");
        assert_eq!(texts(dir.path()), before);
        let open = warnings(&app).await;
        assert_eq!(open.len(), 1, "{open:?}");
        assert_eq!(open[0]["kind"], "newer_file");
        let message = open[0]["message"].as_str().expect("a message");
        assert!(
            message.starts_with("profiles.yaml is from Bowerbird "),
            "{message}"
        );
        drop(app);
        let app = start_shipping(dir.path(), &PATCHES, V3).expect("started");
        assert_eq!(warnings(&app).await, Vec::<Value>::new());
    }
}
