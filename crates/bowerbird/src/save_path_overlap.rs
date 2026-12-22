//! No Media path holds the download client's save path or lies inside it (#2206): a save
//! that would make one is refused, and one a hand-edited file or the disk brings raises a
//! `save_path_overlap` Warning. Both ask `bowerbird_library::save_path_overlaps`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use bowerbird_core::id::MediaPathId;
use bowerbird_core::store::Store;
use bowerbird_core::{
    ConfigKind, ErrorKind, Event, EventBus, Library, LoggedEvent, OperationError,
};
use bowerbird_indexers::qbittorrent::QbittorrentSettings;
use bowerbird_library::{LibraryConfig, Overlap, save_path_refusal, save_path_warning};
use bowerbird_settings::config::{Change, Joint, JointCheck, JointSave, SaveFieldError};
use bowerbird_settings::{Live, SettingsSection};
use serde_json::{Map, Value};
use tokio::sync::broadcast::{Receiver, error::RecvError};

/// The save path as Bowerbird sees it, from every section as `values` holds them.
fn save_path_in(values: &Map<String, Value>) -> Option<PathBuf> {
    let section = values.get(QbittorrentSettings::KEY)?.clone();
    serde_json::from_value::<QbittorrentSettings>(section)
        .ok()?
        .local_save_path()
}

/// Refuses a save that moves the save path, or adds or moves a Media path, into an
/// overlap; each under the key the save changed. One already there is the Warning's.
pub(crate) fn joint_check(library: LibraryConfig) -> JointCheck {
    Arc::new(move |save: JointSave| {
        let library = library.clone();
        Box::pin(async move {
            // Blocks on file I/O.
            let refused = tokio::task::spawn_blocking(move || {
                overlaps(&library, &save.before, &save.after, &save.changes)
            })
            .await
            .map_err(|error| OperationError::new(ErrorKind::Internal, error.to_string()))?;
            Ok(Joint {
                refused,
                ..Joint::default()
            })
        })
    })
}

fn overlaps(
    library: &LibraryConfig,
    before: &Map<String, Value>,
    after: &Map<String, Value>,
    changes: &[Change],
) -> Vec<SaveFieldError> {
    let Some(folder) = save_path_in(after) else {
        return Vec::new();
    };
    let current = library.library();
    let saved = changes
        .iter()
        .find(|change| change.kind == Library::KEY && change.id.as_str() == Library::ID);
    let next = match saved {
        Some(change) => (change.item.clone()).and_then(|item| serde_json::from_value(item).ok()),
        None => current.clone(),
    };
    let Some(next) = next else {
        return Vec::new();
    };
    let folder_moved = save_path_in(before).as_ref() != Some(&folder);
    let mut errors = Vec::new();
    for (id, overlap) in bowerbird_library::save_path_overlaps(&next, &folder) {
        let path = next
            .media_path(&id)
            .map(|media_path| media_path.path.as_path());
        let was = (current.as_ref()).and_then(|library| library.media_path(&id));
        let moved = was.map(|media_path| media_path.path.as_path()) != path;
        if folder_moved {
            let media_path = format!("Media path {id}{}", shown(path.filter(|_| !moved)));
            let field = "qbittorrent.save_path";
            errors.push(SaveFieldError::new(
                None,
                None,
                field,
                save_path_refusal(overlap.turned(), &media_path),
            ));
        }
        if let Some(change) = saved.filter(|_| moved) {
            let folder = (!folder_moved).then_some(folder.as_path());
            let save_path = format!("qBittorrent's save path{}", shown(folder));
            errors.push(SaveFieldError::new(
                Some(change.kind.clone()),
                Some(change.id.clone()),
                format!("media_paths.{id}.path"),
                save_path_refusal(overlap, &save_path),
            ));
        }
    }
    errors
}

/// `None` for a path this save typed: a refusal never shows one back (invariant 6).
fn shown(path: Option<&Path>) -> String {
    path.map_or(String::new(), |p| format!(" ({})", p.display()))
}

fn why(id: &MediaPathId, path: Option<&Path>, overlap: Overlap, folder: &Path) -> String {
    let media_path = format!("Media path {id}{}", shown(path));
    let save_path = format!("qBittorrent's save path{}", shown(Some(folder)));
    save_path_warning(&media_path, overlap, &save_path)
}

/// Keeps the `save_path_overlap` Warnings to what the disk and settings say now.
#[derive(Clone)]
pub(crate) struct SavePathOverlap {
    pub(crate) qbittorrent: Live<QbittorrentSettings>,
    pub(crate) library: LibraryConfig,
    pub(crate) store: Store,
    pub(crate) bus: EventBus,
}

impl SavePathOverlap {
    pub(crate) async fn check(&self) -> anyhow::Result<()> {
        let (folder, library) = (
            self.qbittorrent.get().local_save_path(),
            self.library.library(),
        );
        let found = tokio::task::spawn_blocking(move || -> BTreeMap<MediaPathId, String> {
            let (Some(folder), Some(library)) = (folder, library) else {
                return BTreeMap::new();
            };
            let overlaps = bowerbird_library::save_path_overlaps(&library, &folder);
            (overlaps.into_iter())
                .map(|(id, overlap)| {
                    let path = library
                        .media_path(&id)
                        .map(|media_path| media_path.path.as_path());
                    let why = why(&id, path, overlap, &folder);
                    (id, why)
                })
                .collect()
        })
        .await?;
        let logged = (self.store)
            .call(move |connection| {
                let transaction = connection.transaction()?;
                let logged = bowerbird_wants::warning::save_path_overlaps(&transaction, &found)?;
                transaction.commit()?;
                Ok(logged)
            })
            .await?;
        for event in logged {
            self.bus.publish(event);
        }
        Ok(())
    }

    /// A failed check is logged: it must not stop the start.
    /// Subscribes first, so a save or scan during the first check is checked again.
    pub(crate) async fn start(self) {
        let events = self.bus.subscribe();
        if let Err(error) = self.check().await {
            tracing::warn!(%error, "checking the save path against the Media paths");
        }
        self.follow(events);
    }

    /// Checks again after each save, and after each scan, which sees the disk again.
    fn follow(self, mut events: Receiver<LoggedEvent>) {
        tokio::spawn(async move {
            loop {
                match events.recv().await {
                    Ok(logged)
                        if !matches!(
                            logged.event,
                            Event::SettingsSaved { .. }
                                | Event::ConfigApplied { .. }
                                | Event::LibraryScanned { .. }
                        ) => {}
                    Ok(_) | Err(RecvError::Lagged(_)) => {
                        if let Err(error) = self.check().await {
                            tracing::warn!(%error, "checking the save path against the Media paths");
                        }
                    }
                    Err(RecvError::Closed) => break,
                }
            }
        });
    }
}

#[cfg(test)]
#[allow(clippy::disallowed_methods, reason = "tests set up their own files")]
mod tests {
    use std::path::{Path, PathBuf};

    use bowerbird_core::{CallContext, Caller, Event, WarningKind};
    use serde_json::{Value, json};

    async fn call(app: &crate::App, name: &str, input: Value) -> Value {
        let context = CallContext {
            caller: Caller::User(bowerbird_core::id::UserId::generate()),
        };
        (app.registry.call(context, name, input).await).expect("operation answers")
    }

    /// `(field, message)` of each error a save answered.
    fn refusals(answer: &Value) -> Vec<(String, String)> {
        (answer["errors"].as_array().expect("errors").iter())
            .map(|e| {
                let text = |key: &str| e[key].as_str().unwrap_or("").to_owned();
                (text("field"), text("message"))
            })
            .collect()
    }

    /// A folder under `base`, made.
    fn folder(base: &Path, name: &str) -> PathBuf {
        let path = base.join(name);
        std::fs::create_dir_all(&path).expect("folder");
        path
    }

    fn library(media_paths: &[(&str, &Path)]) -> Value {
        let media_paths: Vec<Value> = (media_paths.iter())
            .map(|(id, path)| json!({"id": id, "path": path, "placement": []}))
            .collect();
        let id = media_paths[0]["id"].clone();
        let item =
            json!({"media_paths": media_paths, "default_for_films": id, "default_for_shows": id});
        json!({"config": [{"kind": "library", "id": "library", "item": item}]})
    }

    fn settings_file(base: &Path, text: &str) {
        std::fs::create_dir_all(base.join("state")).expect("state folder");
        std::fs::write(base.join("state/settings.yaml"), text).expect("settings.yaml");
    }

    /// `(media_path_id, reason)` of each open `save_path_overlap`.
    async fn overlaps(app: &crate::App) -> Vec<(String, String)> {
        let listed = call(app, "warning_list", json!({})).await;
        (listed["items"].as_array().expect("items").iter())
            .filter(|warning| warning["kind"] == "save_path_overlap")
            .map(|warning| {
                let text = |key: &str| warning[key].as_str().unwrap_or("").to_owned();
                (text("media_path_id"), text("reason"))
            })
            .collect()
    }

    /// #2206: a Media path that holds the save path, or lies inside it, is refused under its
    /// path, naming the save path but never the path typed; one apart saves. The save path
    /// need not exist yet.
    #[tokio::test]
    async fn a_media_path_overlapping_the_save_path_is_refused_under_its_path() {
        let dir = tempfile::tempdir().expect("temp dir");
        let base = std::fs::canonicalize(dir.path()).expect("resolved");
        let downloads = base.join("library/downloads");
        settings_file(
            &base,
            &format!("qbittorrent:\n  save_path: {}\n", downloads.display()),
        );
        let app = crate::app_in(&base);
        let library_folder = folder(&base, "library");

        let answer = call(&app, "settings_save", library(&[("all", &library_folder)])).await;
        let why = format!(
            "This folder holds qBittorrent's save path ({}), so removing a download there could remove a Library file. Give downloads their own folder.",
            downloads.display()
        );
        assert_eq!(
            refusals(&answer),
            [("media_paths.all.path".to_owned(), why)],
            "{answer}"
        );

        let inside = folder(&base, "library/downloads/films");
        let answer = call(&app, "settings_save", library(&[("films", &inside)])).await;
        let why = format!(
            "This folder is inside qBittorrent's save path ({}), so removing a download there could remove a Library file. Give downloads their own folder.",
            downloads.display()
        );
        assert_eq!(
            refusals(&answer),
            [("media_paths.films.path".to_owned(), why)],
            "{answer}"
        );

        let apart = folder(&base, "films");
        let answer = call(&app, "settings_save", library(&[("films", &apart)])).await;
        assert_eq!(answer["errors"], json!([]), "{answer}");
    }

    /// The folder check, which onboarding asks before any Library exists, says it in the words
    /// of the save's refusal.
    #[tokio::test]
    async fn the_folder_check_names_the_save_path_before_a_library_exists() {
        let dir = tempfile::tempdir().expect("temp dir");
        let base = std::fs::canonicalize(dir.path()).expect("resolved");
        let downloads = folder(&base, "library/downloads");
        settings_file(
            &base,
            &format!(
                "qbittorrent:\n  url: http://127.0.0.1:1\n  save_path: {}\n",
                downloads.display()
            ),
        );
        let app = crate::app_in(&base);
        let typed = [
            folder(&base, "library"),
            downloads.clone(),
            folder(&base, "library/downloads/films"),
        ];
        for path in typed {
            let checked = call(&app, "media_path_check", json!({"path": path})).await;
            let saved = call(&app, "settings_save", library(&[("films", &path)])).await;
            assert_eq!(
                [(
                    "media_paths.films.path".to_owned(),
                    checked["overlaps"].as_str().unwrap_or("").to_owned()
                )],
                refusals(&saved)[..],
                "{checked}"
            );
        }
        let apart = folder(&base, "films");
        let checked = call(&app, "media_path_check", json!({"path": apart})).await;
        assert_eq!(checked.get("overlaps"), None, "{checked}");
    }

    /// #2206: a save path inside a Media path, once `path_mappings` makes it Bowerbird's, is
    /// refused under `qbittorrent.save_path`; one apart saves.
    #[tokio::test]
    async fn a_save_path_inside_a_media_path_is_refused_under_its_key() {
        let dir = tempfile::tempdir().expect("temp dir");
        let base = std::fs::canonicalize(dir.path()).expect("resolved");
        let app = crate::app_in(&base);
        let films = folder(&base, "films");
        let answer = call(&app, "settings_save", library(&[("films", &films)])).await;
        assert_eq!(answer["errors"], json!([]), "{answer}");

        let mapping = json!([{"client": "/downloads", "local": films.join("incoming")}]);
        let save = |save_path: &str| {
            json!({"values": {
                "qbittorrent.save_path": save_path,
                "qbittorrent.path_mappings": mapping,
            }})
        };
        let answer = call(&app, "settings_save", save("/downloads")).await;
        let why = format!(
            "This folder is inside Media path films ({}), so removing a download there could remove a Library file. Give downloads their own folder.",
            films.display()
        );
        assert_eq!(
            refusals(&answer),
            [("qbittorrent.save_path".to_owned(), why)],
            "{answer}"
        );

        let elsewhere = folder(&base, "downloads");
        let answer = call(
            &app,
            "settings_save",
            save(&elsewhere.display().to_string()),
        )
        .await;
        assert_eq!(answer["errors"], json!([]), "{answer}");
    }

    /// #2435: a refusal says what is wrong and names the folder in the way, unless
    /// that folder was typed in the same save.
    #[tokio::test]
    async fn a_refused_folder_says_what_it_takes_and_names_the_folder_in_the_way() {
        let dir = tempfile::tempdir().expect("temp dir");
        let base = std::fs::canonicalize(dir.path()).expect("resolved");
        let downloads = folder(&base, "downloads");
        let films = folder(&base, "downloads/films");
        let app = crate::app_in(&base);
        let answer = call(&app, "settings_save", library(&[("films", &films)])).await;
        assert_eq!(answer["errors"], json!([]), "{answer}");

        let values = json!({"values": {"qbittorrent.save_path": downloads}});
        let answer = call(&app, "settings_save", values).await;
        let why = format!(
            "This folder holds Media path films ({}), so removing a download there could remove a Library file. Give downloads their own folder.",
            films.display()
        );
        assert_eq!(
            refusals(&answer),
            [("qbittorrent.save_path".to_owned(), why)],
            "{answer}"
        );

        let elsewhere = folder(&base, "elsewhere");
        let values = json!({"values": {"qbittorrent.save_path": elsewhere}});
        let answer = call(&app, "settings_save", values).await;
        assert_eq!(answer["errors"], json!([]), "{answer}");
        let answer = call(&app, "settings_save", library(&[("films", &elsewhere)])).await;
        let why = format!(
            "This folder is qBittorrent's save path ({}), so removing a download there could remove a Library file. Give downloads their own folder.",
            elsewhere.display()
        );
        assert_eq!(
            refusals(&answer),
            [("media_paths.films.path".to_owned(), why)],
            "{answer}"
        );

        let other = folder(&base, "other");
        let mut both = library(&[("films", &other)]);
        both["values"] = json!({"qbittorrent.save_path": other});
        let answer = call(&app, "settings_save", both).await;
        assert_eq!(
            refusals(&answer),
            [
                (
                    "qbittorrent.save_path".to_owned(),
                    "This folder is Media path films, so removing a download there could remove a Library file. Give downloads their own folder.".to_owned()
                ),
                (
                    "media_paths.films.path".to_owned(),
                    "This folder is qBittorrent's save path, so removing a download there could remove a Library file. Give downloads their own folder.".to_owned()
                ),
            ],
            "{answer}"
        );
    }

    /// #2206: files written by hand with the save path inside a Media path start, with one
    /// Warning naming both; a second start raises no second, and a save that moves the save
    /// folder out closes it.
    #[tokio::test]
    async fn an_overlap_in_the_files_warns_once_at_start_and_a_fix_closes_it() {
        let dir = tempfile::tempdir().expect("temp dir");
        let base = std::fs::canonicalize(dir.path()).expect("resolved");
        let library_folder = folder(&base, "library");
        let downloads = folder(&base, "library/downloads");
        settings_file(
            &base,
            &format!("qbittorrent:\n  save_path: {}\n", downloads.display()),
        );
        let config = folder(&base, "state/config/library");
        let yaml = format!(
            "media_paths:\n  - id: all\n    path: {}\n",
            library_folder.display()
        );
        std::fs::write(config.join("library.yaml"), yaml).expect("library.yaml");
        let why = format!(
            "Media path all ({}) holds qBittorrent's save path ({}), so removing a download there could remove a Library file. Give downloads their own folder.",
            library_folder.display(),
            downloads.display()
        );

        for _ in 0..2 {
            let app = crate::app_in(&base);
            app.save_path_overlap.clone().start().await;
            assert_eq!(overlaps(&app).await, [("all".to_owned(), why.clone())]);
        }

        let app = crate::app_in(&base);
        app.save_path_overlap.clone().start().await;
        let mut events = app.save_path_overlap.bus.subscribe();
        let elsewhere = folder(&base, "downloads");
        let values = json!({"values": {"qbittorrent.save_path": elsewhere}});
        let answer = call(&app, "settings_save", values).await;
        assert_eq!(answer["errors"], json!([]), "{answer}");
        // The bound only turns a missed close into a failure, not a hang.
        let closed = tokio::time::timeout(std::time::Duration::from_secs(60), async {
            loop {
                let logged = events.recv().await.expect("an event");
                if let Event::WarningClosed { warning } = logged.event
                    && warning.kind == WarningKind::SavePathOverlap
                {
                    break;
                }
            }
        })
        .await;
        assert!(closed.is_ok(), "still open: {:?}", overlaps(&app).await);
        assert_eq!(overlaps(&app).await, []);
    }
}
