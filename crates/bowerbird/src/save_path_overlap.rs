//! No Media path holds a folder downloads are saved in, the download client's save path or a
//! Media path's own `download_folder`, or lies inside it: a save
//! that would make one is refused, and one a hand-edited file or the disk brings raises a
//! `save_path_overlap` Warning. With no save path set, qBittorrent says its own. Both ask `bowerbird_library::save_path_overlaps`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use bowerbird_core::id::MediaPathId;
use bowerbird_core::plugin::DownloadClient;
use bowerbird_core::store::Store;
use bowerbird_core::{
    ConfigKind, ErrorKind, Event, EventBus, Library, LoggedEvent, MediaPath, OperationError,
};
use bowerbird_engine::DownloadClientNow;
use bowerbird_http::HttpClient;
use bowerbird_indexers::qbittorrent::{Qbittorrent, QbittorrentSettings, Tried};
use bowerbird_library::{
    CLIENT_SAVE_PATH, LibraryConfig, Overlap, download_folder_of, save_path_refusal,
    save_path_warning,
};
use bowerbird_secrets::Secrets;
use bowerbird_settings::config::{Change, Joint, JointCheck, JointSave, SaveFieldError};
use bowerbird_settings::{Live, SettingsSection};
use serde_json::{Map, Value};
use tokio::sync::broadcast::{Receiver, error::RecvError};

/// `qbittorrent` as `values` holds it among every section.
fn settings_in(values: &Map<String, Value>) -> QbittorrentSettings {
    (values.get(QbittorrentSettings::KEY))
        .and_then(|section| serde_json::from_value(section.clone()).ok())
        .unwrap_or_default()
}

/// What a save's check asks qBittorrent with.
#[derive(Clone)]
pub(crate) struct Asking {
    pub(crate) library: LibraryConfig,
    /// The client the saved settings name.
    pub(crate) client: Arc<DownloadClientNow>,
    pub(crate) http: HttpClient,
    pub(crate) secrets: Secrets,
    pub(crate) tried: Tried,
}

/// Refuses a save that moves the save path or a `download_folder`, or adds or moves a Media
/// path, into an overlap; each under the key the save changed. One already there is the Warning's.
/// With `save_path` unset it asks qBittorrent; no answer refuses nothing and is told.
pub(crate) fn joint_check(asking: Asking) -> JointCheck {
    Arc::new(move |save: JointSave| {
        let asking = asking.clone();
        Box::pin(async move {
            let ((before, after), unchecked) = match asking.save_paths(&save).await {
                Ok(paths) => (paths, None),
                Err(error) => ((None, None), Some(error.message)),
            };
            // Blocks on file I/O.
            let refused = tokio::task::spawn_blocking(move || {
                let mut refused = after.map_or_else(Vec::new, |after| {
                    overlaps(&asking.library, before.as_deref(), &after, &save.changes)
                });
                let settings = settings_in(&save.after);
                refused.extend(download_folder_overlaps(
                    &asking.library,
                    &settings,
                    &save.changes,
                ));
                refused
            })
            .await
            .map_err(|error| OperationError::new(ErrorKind::Internal, error.to_string()))?;
            Ok(Joint {
                refused,
                unchecked,
                ..Joint::default()
            })
        })
    })
}

/// Where Downloads are saved once a save is written.
struct SavePath {
    folder: PathBuf,
    /// qBittorrent said it: `save_path` is empty.
    asked: bool,
}

impl Asking {
    /// The save path before `save` and after it. qBittorrent is asked only for a save that
    /// may bring an overlap, and never for one refused already or a plan.
    async fn save_paths(
        &self,
        save: &JointSave,
    ) -> Result<(Option<PathBuf>, Option<SavePath>), OperationError> {
        let (was, next) = (settings_in(&save.before), settings_in(&save.after));
        if next.names_save_path() {
            let folder = next.local_save_path();
            let after = folder.map(|folder| SavePath {
                folder,
                asked: false,
            });
            return Ok((was.local_save_path(), after));
        }
        let typed = next
            .sign_in_secret()
            .and_then(|name| save.secrets.get(name));
        let client_changed = save.before.get(QbittorrentSettings::KEY)
            != save.after.get(QbittorrentSettings::KEY)
            || typed.is_some();
        let current = self.library.library();
        let library = library_after(current.as_ref(), &save.changes);
        let pathless = (library.as_ref()).is_none_or(|library| library.media_paths.is_empty());
        let asks = client_changed || paths_of(library.as_ref()) != paths_of(current.as_ref());
        if save.plan || save.refused || pathless || !asks {
            return Ok((None, None));
        }
        let running = (self.client)();
        if !client_changed {
            let folder = match running {
                Some(client) => client.save_path(None).await?,
                None => None,
            };
            let after = (folder.clone()).map(|folder| SavePath {
                folder,
                asked: true,
            });
            return Ok((folder, after));
        }
        let client = Qbittorrent::new(next, self.http.clone(), self.secrets.clone())
            .map_err(|error| OperationError::new(ErrorKind::InvalidInput, error.to_string()))?;
        let Some(client) = client.map(|client| client.trial(typed.cloned(), self.tried.clone()))
        else {
            return Ok((None, None));
        };
        let Some(folder) = client.save_path(None).await? else {
            return Ok((None, None));
        };
        // One the old settings cannot tell counts as moved.
        let before = match running {
            Some(client) => client.save_path(None).await.ok().flatten(),
            None => None,
        };
        Ok((
            before,
            Some(SavePath {
                folder,
                asked: true,
            }),
        ))
    }
}

/// The Library's change among `changes`.
fn library_change(changes: &[Change]) -> Option<&Change> {
    (changes.iter()).find(|change| change.kind == Library::KEY && change.id.as_str() == Library::ID)
}

/// The Library once `changes` are written; `None` when there is none, or it is unreadable.
fn library_after(current: Option<&Library>, changes: &[Change]) -> Option<Library> {
    match library_change(changes) {
        Some(change) => (change.item.clone()).and_then(|item| serde_json::from_value(item).ok()),
        None => current.cloned(),
    }
}

fn paths_of(library: Option<&Library>) -> Vec<(&MediaPathId, &Path)> {
    (library.into_iter())
        .flat_map(|library| &library.media_paths)
        .map(|media_path| (&media_path.id, media_path.path.as_path()))
        .collect()
}

fn overlaps(
    library: &LibraryConfig,
    before: Option<&Path>,
    SavePath { folder, asked }: &SavePath,
    changes: &[Change],
) -> Vec<SaveFieldError> {
    let current = library.library();
    let Some(next) = library_after(current.as_ref(), changes) else {
        return Vec::new();
    };
    let folder_moved = before != Some(folder);
    let mut errors = Vec::new();
    for (id, overlap) in bowerbird_library::save_path_overlaps(&next, folder) {
        let path = next
            .media_path(&id)
            .map(|media_path| media_path.path.as_path());
        let was = (current.as_ref()).and_then(|library| library.media_path(&id));
        let moved = was.map(|media_path| media_path.path.as_path()) != path;
        if folder_moved {
            let media_path = format!("Media path {id}{}", shown(path.filter(|_| !moved)));
            // The field is empty, so the words name the folder.
            let message = if *asked {
                let own = format!("The default folder in qBittorrent{}", shown(Some(folder)));
                save_path_warning(&own, overlap.turned(), &media_path)
            } else {
                save_path_refusal(overlap.turned(), &media_path)
            };
            let field = "qbittorrent.save_path";
            errors.push(SaveFieldError::new(None, None, field, message));
        }
        if let Some(change) = library_change(changes).filter(|_| moved) {
            // Typed in this save, unless qBittorrent said it.
            let folder = (*asked || !folder_moved).then_some(folder.as_path());
            let save_path = format!("{CLIENT_SAVE_PATH}{}", shown(folder));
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

/// [`overlaps`] for each `download_folder`, under the key the save changed.
fn download_folder_overlaps(
    library: &LibraryConfig,
    settings: &QbittorrentSettings,
    changes: &[Change],
) -> Vec<SaveFieldError> {
    let current = library.library();
    let (Some(change), Some(next)) = (
        library_change(changes),
        library_after(current.as_ref(), changes),
    ) else {
        return Vec::new();
    };
    let was = |id: &MediaPathId| (current.as_ref()).and_then(|library| library.media_path(id));
    let mut errors = Vec::new();
    let mut refuse = |field: String, message: String| {
        let (kind, id) = (change.kind.clone(), change.id.clone());
        errors.push(SaveFieldError::new(Some(kind), Some(id), field, message));
    };
    for of in &next.media_paths {
        let own = of.own_download_folder();
        let Some(folder) = own.and_then(|own| settings.local(own)) else {
            continue;
        };
        let folder_moved = was(&of.id).and_then(MediaPath::own_download_folder) != own;
        for (id, overlap) in bowerbird_library::save_path_overlaps(&next, &folder) {
            let path = (next.media_path(&id)).map(|media_path| media_path.path.as_path());
            let moved = was(&id).map(|media_path| media_path.path.as_path()) != path;
            if folder_moved {
                let media_path = format!("Media path {id}{}", shown(path.filter(|_| !moved)));
                refuse(
                    format!("media_paths.{}.download_folder", of.id),
                    save_path_refusal(overlap.turned(), &media_path),
                );
            }
            if moved {
                let folder = (!folder_moved).then_some(folder.as_path());
                let name = format!("{}{}", download_folder_of(&of.id), shown(folder));
                refuse(
                    format!("media_paths.{id}.path"),
                    save_path_refusal(overlap, &name),
                );
            }
        }
    }
    errors
}

/// `None` for a path this save typed: a refusal never shows one back (invariant 6).
fn shown(path: Option<&Path>) -> String {
    path.map_or(String::new(), |p| format!(" ({})", p.display()))
}

/// `name`: whose `folder` it is.
fn why(
    id: &MediaPathId,
    path: Option<&Path>,
    overlap: Overlap,
    (name, folder): (&str, &Path),
) -> String {
    let media_path = format!("Media path {id}{}", shown(path));
    let save_path = format!("{name}{}", shown(Some(folder)));
    save_path_warning(&media_path, overlap, &save_path)
}

/// Keeps the `save_path_overlap` Warnings to what the disk and settings say now.
#[derive(Clone)]
pub(crate) struct SavePathOverlap {
    pub(crate) client: Arc<DownloadClientNow>,
    pub(crate) qbittorrent: Live<QbittorrentSettings>,
    pub(crate) library: LibraryConfig,
    pub(crate) store: Store,
    pub(crate) bus: EventBus,
}

impl SavePathOverlap {
    /// With no `save_path` set, qBittorrent is asked; while it does not answer, the Warnings
    /// stay as they are.
    pub(crate) async fn check(&self) -> anyhow::Result<()> {
        let settings = self.qbittorrent.get();
        let asked = (self.client)().filter(|_| !settings.names_save_path());
        let folder = match asked {
            Some(client) => match client.save_path(None).await {
                Ok(folder) => folder,
                Err(error) => {
                    tracing::debug!(%error, "asking qBittorrent for its save path");
                    return Ok(());
                }
            },
            None => settings.local_save_path(),
        };
        let library = self.library.library();
        let found = tokio::task::spawn_blocking(move || -> BTreeMap<MediaPathId, String> {
            let Some(library) = library else {
                return BTreeMap::new();
            };
            let own = library.media_paths.iter().filter_map(|media_path| {
                let folder = settings.local(media_path.own_download_folder()?)?;
                Some((download_folder_of(&media_path.id), folder))
            });
            let folder = folder.map(|folder| (CLIENT_SAVE_PATH.to_owned(), folder));
            let mut found = BTreeMap::new();
            for (name, folder) in folder.into_iter().chain(own) {
                for (id, overlap) in bowerbird_library::save_path_overlaps(&library, &folder) {
                    let path = library
                        .media_path(&id)
                        .map(|media_path| media_path.path.as_path());
                    let why = why(&id, path, overlap, (&name, &folder));
                    found.entry(id).or_insert(why);
                }
            }
            found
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

    /// Subscribes first, so a save or scan during the first check is checked again.
    pub(crate) async fn start(self) {
        let events = self.bus.subscribe();
        // Asking qBittorrent may take seconds, which must not hold the start.
        let asks = !self.qbittorrent.get().names_save_path();
        if !asks {
            self.check_logged().await;
        }
        self.follow(events, asks);
    }

    /// A failed check must not stop the start.
    async fn check_logged(&self) {
        if let Err(error) = self.check().await {
            tracing::warn!(%error, "checking the save path against the Media paths");
        }
    }

    /// Checks again after each save, and after each scan, which sees the disk again; `first`
    /// checks at once too.
    fn follow(self, mut events: Receiver<LoggedEvent>, first: bool) {
        tokio::spawn(async move {
            if first {
                self.check_logged().await;
            }
            loop {
                match events.recv().await {
                    Ok(logged)
                        if !matches!(
                            logged.event,
                            Event::SettingsSaved { .. }
                                | Event::ConfigApplied { .. }
                                | Event::LibraryScanned { .. }
                        ) => {}
                    Ok(_) | Err(RecvError::Lagged(_)) => self.check_logged().await,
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
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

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

    /// A Media path that holds the save path, or lies inside it, is refused under its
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
            "This folder holds qBittorrent's save path ({}). Give downloads their own folder.",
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
            "This folder is inside qBittorrent's save path ({}). Give downloads their own folder.",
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

    /// A save path inside a Media path, once `path_mappings` makes it Bowerbird's, is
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
            "This folder is inside Media path films ({}). Give downloads their own folder.",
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

    /// A Media path's `download_folder` is held apart from every Media path as the save path is:
    /// refused under the key a save changed, and warned of when the disk brings the overlap.
    #[tokio::test]
    async fn a_download_folder_overlapping_a_media_path_is_refused_and_warned_of() {
        let dir = tempfile::tempdir().expect("temp dir");
        let base = std::fs::canonicalize(dir.path()).expect("resolved");
        let [films, shows] = ["films", "shows"].map(|name| folder(&base, name));
        let mapped = folder(&base, "torrents");
        settings_file(
            &base,
            &format!(
                "qbittorrent:\n  save_path: {}\n  path_mappings:\n    - client: /torrents\n      local: {}\n",
                folder(&base, "downloads").display(),
                mapped.display()
            ),
        );
        let app = crate::app_in(&base);
        let with = |shows: &Path, download_folder: Value| {
            let mut save = library(&[("films", &films), ("shows", shows)]);
            save["config"][0]["item"]["media_paths"][1]["download_folder"] = download_folder;
            save
        };
        let fields = |answer: &Value| -> Vec<String> {
            refusals(answer)
                .into_iter()
                .map(|(field, _)| field)
                .collect()
        };
        let own = "media_paths.shows.download_folder";
        for (case, typed, refused) in [
            ("inside another Media path", films.join("incoming"), true),
            ("holding both", base.clone(), true),
            ("apart, as mapped", PathBuf::from("/torrents/tv"), false),
        ] {
            let answer = call(&app, "settings_save", with(&shows, json!(typed))).await;
            let refusals = fields(&answer);
            assert_eq!(
                refusals.iter().any(|field| field == own),
                refused,
                "{case}: {answer}"
            );
            assert_eq!(refusals.is_empty(), !refused, "{case}: {answer}");
        }

        let moved = folder(&mapped, "tv/library");
        let answer = call(&app, "settings_save", with(&moved, json!("/torrents/tv"))).await;
        assert_eq!(fields(&answer), ["media_paths.shows.path"], "{answer}");

        app.save_path_overlap.check().await.expect("checked");
        assert_eq!(overlaps(&app).await, [], "apart");
        std::fs::remove_dir_all(mapped.join("tv")).expect("removed");
        std::os::unix::fs::symlink(&films, mapped.join("tv")).expect("linked");
        app.save_path_overlap.check().await.expect("checked");
        let warned: Vec<String> = (overlaps(&app).await.into_iter())
            .map(|(id, _)| id)
            .collect();
        assert_eq!(warned, ["films"], "now a link into films");
    }

    /// A refusal says what is wrong and names the folder in the way, unless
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
            "This folder holds Media path films ({}). Give downloads their own folder.",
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
            "This folder is qBittorrent's save path ({}). Give downloads their own folder.",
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
                    "This folder is Media path films. Give downloads their own folder.".to_owned()
                ),
                (
                    "media_paths.films.path".to_owned(),
                    "This folder is qBittorrent's save path. Give downloads their own folder."
                        .to_owned()
                ),
            ],
            "{answer}"
        );
    }

    /// Files written by hand with the save path inside a Media path start, with one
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
            "Media path all ({}) holds qBittorrent's save path ({}). Give downloads their own folder.",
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

    /// A qBittorrent that logs `admin` in with `hunter2` and saves in `folder`.
    async fn qbittorrent(folder: &Path) -> String {
        counting(folder).await.0
    }

    /// [`qbittorrent`], and how many sign-ins it was sent.
    async fn counting(folder: &Path) -> (String, Arc<AtomicUsize>) {
        use axum::http::{HeaderMap, StatusCode, header};
        use axum::response::IntoResponse;
        let preferences = json!({"save_path": folder, "auto_tmm_enabled": false});
        let logins = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&logins);
        let login = move |body: String| async move {
            counted.fetch_add(1, Ordering::Relaxed);
            match body == "username=admin&password=hunter2" {
                true => ([(header::SET_COOKIE, "SID=1")], "Ok.").into_response(),
                false => StatusCode::UNAUTHORIZED.into_response(),
            }
        };
        let answer = move |headers: HeaderMap| async move {
            match headers
                .get(header::COOKIE)
                .is_some_and(|sent| sent == "SID=1")
            {
                true => axum::Json(preferences).into_response(),
                false => StatusCode::FORBIDDEN.into_response(),
            }
        };
        let app = axum::Router::new()
            .route("/api/v2/auth/login", axum::routing::post(login))
            .route("/api/v2/app/preferences", axum::routing::get(answer));
        let listener = (tokio::net::TcpListener::bind("127.0.0.1:0").await).expect("a port");
        let url = format!("http://{}", listener.local_addr().expect("address"));
        tokio::spawn(async move { axum::serve(listener, app).await });
        (url, logins)
    }

    /// Sets the client as onboarding does: the password typed in the same save.
    fn client(url: &str, password: &str) -> Value {
        json!({
            "values": {
                "qbittorrent.url": url,
                "qbittorrent.username": "admin",
                "qbittorrent.password": "qbittorrent.password",
            },
            "secrets": {"qbittorrent.password": password},
        })
    }

    /// With `save_path` empty qBittorrent says where it saves, both when the client is
    /// set and when a Media path is added after it.
    #[tokio::test]
    async fn with_no_save_path_set_qbittorrents_own_folder_is_held_apart() {
        let dir = tempfile::tempdir().expect("temp dir");
        let base = std::fs::canonicalize(dir.path()).expect("resolved");
        let (films, downloads) = (folder(&base, "films"), folder(&base, "films/downloads"));
        let url = qbittorrent(&downloads).await;
        let app = crate::app_in(&base);
        let answer = call(&app, "settings_save", library(&[("films", &films)])).await;
        assert_eq!(answer["errors"], json!([]), "{answer}");

        let answer = call(&app, "settings_save", client(&url, "hunter2")).await;
        let why = format!(
            "The default folder in qBittorrent ({}) is inside Media path films ({}). Give downloads their own folder.",
            downloads.display(),
            films.display()
        );
        assert_eq!(
            refusals(&answer),
            [("qbittorrent.save_path".to_owned(), why)],
            "{answer}"
        );

        let apart = folder(&base, "shows");
        let answer = call(&app, "settings_save", library(&[("films", &apart)])).await;
        assert_eq!(answer["errors"], json!([]), "{answer}");
        let answer = call(&app, "settings_save", client(&url, "hunter2")).await;
        assert_eq!(answer["errors"], json!([]), "{answer}");
        assert_eq!(answer.get("unchecked"), None, "{answer}");

        let checked = call(&app, "media_path_check", json!({"path": films})).await;
        let saved = call(&app, "settings_save", library(&[("films", &films)])).await;
        let why = format!(
            "This folder holds qBittorrent's save path ({}). Give downloads their own folder.",
            downloads.display()
        );
        assert_eq!(checked["overlaps"], json!(why), "{checked}");
        assert_eq!(
            refusals(&saved),
            [("media_paths.films.path".to_owned(), why)],
            "{saved}"
        );
    }

    /// A qBittorrent that does not answer refuses nothing, and is never passed over in
    /// silence.
    #[tokio::test]
    async fn a_qbittorrent_that_does_not_answer_is_told() {
        let dir = tempfile::tempdir().expect("temp dir");
        let base = std::fs::canonicalize(dir.path()).expect("resolved");
        let (films, shows) = (folder(&base, "films"), folder(&base, "shows"));
        let app = crate::app_in(&base);
        let answer = call(&app, "settings_save", library(&[("films", &films)])).await;
        assert_eq!(answer.get("unchecked"), None, "no client is set: {answer}");

        let url = qbittorrent(&folder(&base, "downloads")).await;
        for (url, password) in [(url.as_str(), "wrong"), ("http://127.0.0.1:9", "hunter2")] {
            let answer = call(&app, "settings_save", client(url, password)).await;
            assert_eq!(answer["errors"], json!([]), "{answer}");
            assert!(answer["unchecked"].is_string(), "{answer}");
        }
        let checked = call(&app, "media_path_check", json!({"path": shows})).await;
        assert_eq!(checked["folder"], true, "{checked}");
        assert!(checked["save_path_unknown"].is_string(), "{checked}");
        let answer = call(&app, "settings_save", library(&[("shows", &shows)])).await;
        assert_eq!(answer["errors"], json!([]), "{answer}");
        assert!(answer["unchecked"].is_string(), "{answer}");
    }

    /// A save signs in once: the client it makes takes over the session, or the refusal, since
    /// qBittorrent bans an address after five.
    #[tokio::test]
    async fn a_save_signs_in_to_qbittorrent_once() {
        let dir = tempfile::tempdir().expect("temp dir");
        let base = std::fs::canonicalize(dir.path()).expect("resolved");
        let (films, shows) = (folder(&base, "films"), folder(&base, "shows"));
        let app = crate::app_in(&base);
        call(&app, "settings_save", library(&[("films", &films)])).await;
        let (url, logins) = counting(&folder(&base, "downloads")).await;
        // The second wrong one changes only the Secret, so the client is not built again.
        for (n, password) in ["wrong", "wrong too", "hunter2"].into_iter().enumerate() {
            let answer = call(&app, "settings_save", client(&url, password)).await;
            assert_eq!(answer["errors"], json!([]), "{answer}");
            let checked = call(&app, "media_path_check", json!({"path": shows})).await;
            let right = password == "hunter2";
            assert_eq!(
                checked.get("save_path_unknown").is_none(),
                right,
                "{checked}"
            );
            assert_eq!(logins.load(Ordering::Relaxed), n + 1, "after {password}");
        }
    }

    /// An overlap already there raises the Warning, and does not hold up a save of the
    /// client's other settings.
    #[tokio::test]
    async fn an_overlap_qbittorrent_picked_warns_and_leaves_other_saves_alone() {
        let dir = tempfile::tempdir().expect("temp dir");
        let base = std::fs::canonicalize(dir.path()).expect("resolved");
        let films = folder(&base, "films");
        let url = qbittorrent(&folder(&base, "films/downloads")).await;
        let app = crate::app_in(&base);
        let mut both = client(&url, "hunter2");
        both["values"]["qbittorrent.save_path"] = json!(folder(&base, "downloads"));
        let answer = call(&app, "settings_save", both).await;
        assert_eq!(answer["errors"], json!([]), "{answer}");
        let answer = call(&app, "settings_save", library(&[("films", &films)])).await;
        assert_eq!(answer["errors"], json!([]), "{answer}");
        let reset = json!({"reset": ["qbittorrent.save_path"]});
        let answer = call(&app, "settings_save", reset).await;
        assert_eq!(refusals(&answer).len(), 1, "{answer}");

        drop(app);
        let settings = std::fs::read_to_string(base.join("state/settings.yaml")).expect("settings");
        let kept: Vec<&str> = (settings.lines())
            .filter(|line| !line.contains("save_path"))
            .collect();
        settings_file(&base, &kept.join("\n"));
        let app = crate::app_in(&base);
        app.save_path_overlap.check().await.expect("checked");
        assert_eq!(overlaps(&app).await.len(), 1);
        let answer = call(
            &app,
            "settings_save",
            json!({"values": {"qbittorrent.category": "tv"}}),
        )
        .await;
        assert_eq!(answer["errors"], json!([]), "{answer}");
    }
}
