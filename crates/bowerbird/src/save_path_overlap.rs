//! No Media path holds a folder downloads are saved in, or lies inside it: a save that would make
//! one is refused, and one a hand-edited file, qBittorrent or the disk brings raises a
//! `save_path_overlap` Warning. Such a folder is a Media path's `download_folder`, and qBittorrent's
//! default while a Media path names none. Both ask `bowerbird_library::save_path_overlaps`.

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
use bowerbird_indexers::qbittorrent::{NOT_MAPPED, Qbittorrent, QbittorrentSettings, Tried};
use bowerbird_library::{
    DEFAULT_FOLDER, LibraryConfig, Overlap, download_folder_of, save_path_refusal,
    save_path_warning,
};
use bowerbird_secrets::Secrets;
use bowerbird_settings::SettingsSection;
use bowerbird_settings::config::{Change, Joint, JointCheck, JointSave, SaveFieldError};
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

/// Refuses a save that moves a folder downloads are saved in, or adds or moves a Media path, into
/// an overlap; each under the key the save changed. One already there is the Warning's. With no
/// answer from qBittorrent its default refuses nothing, and is told.
pub(crate) fn joint_check(asking: Asking) -> JointCheck {
    Arc::new(move |save: JointSave| {
        let asking = asking.clone();
        Box::pin(async move {
            let (default, unchecked) = match asking.default_folder(&save).await {
                Ok(default) => (default, None),
                Err(error) => (None, Some(error.message)),
            };
            // Blocks on file I/O.
            let refused = tokio::task::spawn_blocking(move || {
                let mut refused = overlaps(&asking.library, default, &save);
                refused.extend(download_folder_overlaps(
                    &asking.library,
                    &settings_in(&save.after),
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

/// Whether some Media path's downloads go to qBittorrent's default folder.
fn uses_default(library: Option<&Library>) -> bool {
    (library.into_iter())
        .flat_map(|library| &library.media_paths)
        .any(|media_path| media_path.own_download_folder().is_none())
}

impl Asking {
    /// qBittorrent's default folder once the save is written, where a Media path uses it, and
    /// whether the save moved it. Asked only for a save that may bring an overlap, and never for
    /// one refused already or a plan.
    async fn default_folder(
        &self,
        save: &JointSave,
    ) -> Result<Option<(PathBuf, bool)>, OperationError> {
        let next = settings_in(&save.after);
        let typed = next
            .sign_in_secret()
            .and_then(|name| save.secrets.get(name));
        let client_changed = save.before.get(QbittorrentSettings::KEY)
            != save.after.get(QbittorrentSettings::KEY)
            || typed.is_some();
        let current = self.library.library();
        let library = library_after(current.as_ref(), &save.changes);
        let asks = client_changed || paths_of(library.as_ref()) != paths_of(current.as_ref());
        if save.plan || save.refused || !uses_default(library.as_ref()) || !asks {
            return Ok(None);
        }
        let running = (self.client)();
        if !client_changed {
            let Some(client) = running else {
                return Ok(None);
            };
            return Ok(client.default_folder().await?.map(|folder| (folder, false)));
        }
        let client = Qbittorrent::new(next, self.http.clone(), self.secrets.clone())
            .map_err(|error| OperationError::new(ErrorKind::InvalidInput, error.to_string()))?;
        let Some(client) = client.map(|client| client.trial(typed.cloned(), self.tried.clone()))
        else {
            return Ok(None);
        };
        let Some(after) = client.default_folder().await? else {
            return Ok(None);
        };
        // One the old settings cannot tell counts as moved.
        let before = match running {
            Some(client) => client.default_folder().await.ok().flatten(),
            None => None,
        };
        let moved = before.as_ref() != Some(&after);
        Ok(Some((after, moved)))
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

/// The key of `qbittorrent` a save changed that qBittorrent's default folder follows.
fn client_key(save: &JointSave) -> Option<String> {
    let of = |values: &Map<String, Value>, key: &str| {
        (values.get(QbittorrentSettings::KEY)).and_then(|section| section.get(key).cloned())
    };
    (["url", "category", "path_mappings"].into_iter())
        .find(|key| of(&save.before, key) != of(&save.after, key))
        .map(|key| format!("{}.{key}", QbittorrentSettings::KEY))
}

/// What overlaps qBittorrent's default folder: under the Media path the save moves, else under the
/// client's key it changed.
fn overlaps(
    library: &LibraryConfig,
    default: Option<(PathBuf, bool)>,
    save: &JointSave,
) -> Vec<SaveFieldError> {
    let current = library.library();
    let (Some((folder, default_moved)), Some(next)) =
        (default, library_after(current.as_ref(), &save.changes))
    else {
        return Vec::new();
    };
    let folder = folder.as_path();
    let change = library_change(&save.changes);
    let client_key = client_key(save).filter(|_| default_moved);
    let mut errors = Vec::new();
    for (id, overlap) in bowerbird_library::save_path_overlaps(&next, folder) {
        let path = next
            .media_path(&id)
            .map(|media_path| media_path.path.as_path());
        let was = (current.as_ref()).and_then(|library| library.media_path(&id));
        if was.map(|media_path| media_path.path.as_path()) != path {
            let Some(change) = change else { continue };
            let default = format!("{DEFAULT_FOLDER}{}", shown(Some(folder)));
            errors.push(SaveFieldError::new(
                Some(change.kind.clone()),
                Some(change.id.clone()),
                format!("media_paths.{id}.path"),
                save_path_refusal(overlap, &default),
            ));
        } else if let Some(key) = &client_key {
            // The person typed no folder, so the words name both.
            let own = format!("The default folder in qBittorrent{}", shown(Some(folder)));
            let media_path = format!("Media path {id}{}", shown(path));
            errors.push(SaveFieldError::new(
                None,
                None,
                key.clone(),
                save_path_warning(&own, overlap.turned(), &media_path),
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
    // The one left alone takes films and shows from then on: no edit of it.
    let alone = next.media_paths.len() == 1;
    let edited = |of: &MediaPath| {
        was(&of.id).is_none_or(|was| {
            let mut was = was.clone();
            was.films |= alone;
            was.shows |= alone;
            was != *of
        })
    };
    let mut errors = Vec::new();
    let mut refuse = |field: String, message: String| {
        let (kind, id) = (change.kind.clone(), change.id.clone());
        errors.push(SaveFieldError::new(Some(kind), Some(id), field, message));
    };
    for of in &next.media_paths {
        let key = || format!("media_paths.{}.download_folder", of.id);
        let Some(folder) = of.own_download_folder() else {
            // One saved without is left be until it is edited.
            if settings.url.is_some() && edited(of) {
                refuse(key(), "required".to_owned());
            }
            continue;
        };
        let folder_moved = was(&of.id).and_then(MediaPath::own_download_folder) != Some(folder);
        let unusable = || match folder.is_absolute() {
            true => bowerbird_library::unreadable(folder)
                .or_else(|| settings.theirs(folder).is_none().then_some(NOT_MAPPED)),
            false => Some("an absolute path, like /downloads/films"),
        };
        if let Some(why) = folder_moved.then(unusable).flatten() {
            refuse(key(), why.to_owned());
            continue;
        }
        for (id, overlap) in bowerbird_library::save_path_overlaps(&next, folder) {
            let path = (next.media_path(&id)).map(|media_path| media_path.path.as_path());
            let moved = was(&id).map(|media_path| media_path.path.as_path()) != path;
            if folder_moved {
                let media_path = format!("Media path {id}{}", shown(path.filter(|_| !moved)));
                refuse(key(), save_path_refusal(overlap.turned(), &media_path));
            }
            if moved {
                let folder = (!folder_moved).then_some(folder);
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
    pub(crate) library: LibraryConfig,
    pub(crate) store: Store,
    pub(crate) bus: EventBus,
}

impl SavePathOverlap {
    /// While qBittorrent does not say its default folder, the Warnings stay as they are.
    pub(crate) async fn check(&self) -> anyhow::Result<()> {
        let library = self.library.library();
        let default = match (self.client)().filter(|_| uses_default(library.as_ref())) {
            Some(client) => match client.default_folder().await {
                Ok(folder) => folder,
                // Not mapped to a folder here: the Media paths' own are still checked.
                Err(error) if error.kind == ErrorKind::InvalidInput => None,
                Err(error) => {
                    tracing::debug!(%error, "asking qBittorrent for its default folder");
                    return Ok(());
                }
            },
            None => None,
        };
        let found = tokio::task::spawn_blocking(move || -> BTreeMap<MediaPathId, String> {
            let Some(library) = library else {
                return BTreeMap::new();
            };
            let own = library.media_paths.iter().filter_map(|media_path| {
                let folder = media_path.own_download_folder()?;
                Some((download_folder_of(&media_path.id), folder.to_owned()))
            });
            let default = default.map(|folder| (DEFAULT_FOLDER.to_owned(), folder));
            let mut found = BTreeMap::new();
            for (name, folder) in default.into_iter().chain(own) {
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

    /// Subscribes first, so a save or scan during the first check is checked again. Asking
    /// qBittorrent may take seconds, which must not hold the start.
    pub(crate) fn start(self) {
        let events = self.bus.subscribe();
        self.follow(events);
    }

    /// A failed check must not stop the start.
    async fn check_logged(&self) {
        if let Err(error) = self.check().await {
            tracing::warn!(%error, "checking the download folders against the Media paths");
        }
    }

    /// Checks now, after each save, and after each scan, which sees the disk again.
    fn follow(self, mut events: Receiver<LoggedEvent>) {
        tokio::spawn(async move {
            self.check_logged().await;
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
        let mut media_paths: Vec<Value> = (media_paths.iter().enumerate())
            .map(|(at, (id, path))| match at {
                0 => json!({"id": id, "path": path, "films": true, "shows": true}),
                _ => json!({"id": id, "path": path, "films": true, "tags": [["anime"]]}),
            })
            .collect();
        media_paths.rotate_left(1);
        let item = json!({"media_paths": media_paths});
        json!({"config": [{"kind": "library", "id": "library", "item": item}]})
    }

    fn settings_file(base: &Path, text: &str) {
        std::fs::create_dir_all(base.join("state")).expect("state folder");
        std::fs::write(base.join("state/settings.yaml"), text).expect("settings.yaml");
    }

    /// A Library written by hand: the Media path `all` at `path`.
    fn library_file(base: &Path, path: &Path, download_folder: Option<&Path>) {
        let mut yaml = format!("media_paths:\n  - id: all\n    path: {}\n", path.display());
        if let Some(folder) = download_folder {
            yaml.push_str(&format!("    download_folder: {}\n", folder.display()));
        }
        let config = folder(base, "state/config/library");
        std::fs::write(config.join("library.yaml"), yaml).expect("library.yaml");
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

    /// A Media path that holds qBittorrent's default folder, is it, or lies inside it is refused
    /// under its path while a Media path names no folder of its own, in the words the folder check
    /// says before the save.
    #[tokio::test]
    async fn a_media_path_overlapping_the_default_folder_is_refused_under_its_path() {
        let dir = tempfile::tempdir().expect("temp dir");
        let base = std::fs::canonicalize(dir.path()).expect("resolved");
        let [films, downloads] = ["films", "library/downloads"].map(|name| folder(&base, name));
        let url = qbittorrent(&downloads).await;
        let app = crate::app_in(&base);
        for save in [library(&[("films", &films)]), client(&url, "hunter2")] {
            let answer = call(&app, "settings_save", save).await;
            assert_eq!(answer["errors"], json!([]), "{answer}");
        }
        let apart = folder(&base, "apart");
        for (name, overlaps) in [
            ("library", true),
            ("library/downloads", true),
            ("library/downloads/shows", true),
            ("shows", false),
        ] {
            let path = folder(&base, name);
            let checked = call(&app, "media_path_check", json!({"path": path})).await;
            let mut save = library(&[("films", &films), ("shows", &path)]);
            save["config"][0]["item"]["media_paths"][0]["download_folder"] = json!(apart);
            let saved = call(&app, "settings_save", save).await;
            let said = checked["overlaps"].as_str().map(|why| {
                assert!(why.contains(&downloads.display().to_string()), "{why}");
                ("media_paths.shows.path".to_owned(), why.to_owned())
            });
            assert_eq!(said.is_some(), overlaps, "{name}: {checked}");
            assert_eq!(refusals(&saved), Vec::from_iter(said), "{name}: {saved}");
        }
    }

    /// A Media path's `download_folder` is held apart from every Media path:
    /// refused under the key a save changed, and warned of when the disk brings the overlap.
    #[tokio::test]
    async fn a_download_folder_overlapping_a_media_path_is_refused_and_warned_of() {
        let dir = tempfile::tempdir().expect("temp dir");
        let base = std::fs::canonicalize(dir.path()).expect("resolved");
        let [films, shows] = ["films", "shows"].map(|name| folder(&base, name));
        let mapped = folder(&base, "torrents");
        folder(&mapped, "tv");
        settings_file(
            &base,
            &format!(
                "qbittorrent:\n  path_mappings:\n    - client: /torrents\n      local: {}\n",
                mapped.display()
            ),
        );
        let app = crate::app_in(&base);
        let with = |shows: &Path, download_folder: Value| {
            let mut save = library(&[("films", &films), ("shows", shows)]);
            save["config"][0]["item"]["media_paths"][0]["download_folder"] = download_folder;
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
            ("relative", PathBuf::from("tv"), true),
            (
                "no path of qBittorrent's",
                PathBuf::from("/torrents/tv"),
                true,
            ),
            ("apart, as mapped", mapped.join("tv"), false),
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
        let answer = call(
            &app,
            "settings_save",
            with(&moved, json!(mapped.join("tv"))),
        )
        .await;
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

    /// Files written by hand with a download folder inside a Media path start, with one Warning
    /// naming both; a second check raises no second, and a save that moves the folder out closes it.
    #[tokio::test]
    async fn an_overlap_in_the_files_warns_once_and_a_fix_closes_it() {
        let dir = tempfile::tempdir().expect("temp dir");
        let base = std::fs::canonicalize(dir.path()).expect("resolved");
        let all = folder(&base, "library");
        let downloads = folder(&base, "library/downloads");
        library_file(&base, &all, Some(&downloads));
        let app = crate::app_in(&base);
        let why = format!(
            "Media path all ({}) holds the download folder of Media path all ({}). Give downloads their own folder.",
            all.display(),
            downloads.display()
        );
        for _ in 0..2 {
            app.save_path_overlap.check().await.expect("checked");
            assert_eq!(overlaps(&app).await, [("all".to_owned(), why.clone())]);
        }

        let mut events = app.save_path_overlap.bus.subscribe();
        app.save_path_overlap.clone().start();
        let mut save = library(&[("all", &all)]);
        save["config"][0]["item"]["media_paths"][0]["download_folder"] =
            json!(folder(&base, "downloads"));
        let answer = call(&app, "settings_save", save).await;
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
            .route("/api/v2/app/preferences", axum::routing::get(answer))
            .route(
                "/api/v2/torrents/categories",
                axum::routing::get(async || axum::Json(json!({"movies": {"savePath": "movies"}}))),
            );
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

    /// While a Media path names no folder of its own, a save that brings qBittorrent's default
    /// into a Media path is refused under the key it changed. With a client set, one edited needs
    /// its own.
    #[tokio::test]
    async fn a_default_folder_a_save_brings_into_a_media_path_is_refused_under_its_key() {
        let dir = tempfile::tempdir().expect("temp dir");
        let base = std::fs::canonicalize(dir.path()).expect("resolved");
        let [films, apart] = ["films", "apart"].map(|name| folder(&base, name));
        let downloads = folder(&base, "films/downloads");
        let url = qbittorrent(&downloads).await;
        let app = crate::app_in(&base);
        let films_with = |own: Option<&Path>| {
            let mut save = library(&[("films", &films)]);
            if let Some(own) = own {
                save["config"][0]["item"]["media_paths"][0]["download_folder"] = json!(own);
            }
            save
        };
        let answer = call(&app, "settings_save", films_with(None)).await;
        assert_eq!(answer["errors"], json!([]), "{answer}");

        let why = format!(
            "The default folder in qBittorrent ({}) is inside Media path films ({}). Give downloads their own folder.",
            downloads.display(),
            films.display()
        );
        let refused = |field: &str| [(field.to_owned(), why.clone())];
        let answer = call(&app, "settings_save", client(&url, "hunter2")).await;
        assert_eq!(refusals(&answer), refused("qbittorrent.url"), "{answer}");

        let answer = call(&app, "settings_save", films_with(Some(&apart))).await;
        assert_eq!(answer["errors"], json!([]), "{answer}");
        let answer = call(&app, "settings_save", client(&url, "hunter2")).await;
        assert_eq!(answer["errors"], json!([]), "not used: {answer}");
        assert_eq!(answer.get("unchecked"), None, "{answer}");

        let answer = call(&app, "settings_save", films_with(None)).await;
        let own = "media_paths.films.download_folder".to_owned();
        assert_eq!(
            refusals(&answer),
            [(own, "required".to_owned())],
            "{answer}"
        );
    }

    /// The Media path left alone takes films and shows from then on, which is no edit of it: saved
    /// before there was a client, it needs no `download_folder` for the other one to go.
    #[tokio::test]
    async fn a_media_path_without_a_download_folder_lets_the_other_be_removed() {
        let dir = tempfile::tempdir().expect("temp dir");
        let base = std::fs::canonicalize(dir.path()).expect("resolved");
        let [films, anime] = ["films", "anime"].map(|name| folder(&base, name));
        let url = qbittorrent(&folder(&base, "downloads")).await;
        let app = crate::app_in(&base);
        let both = library(&[("films", &films), ("anime", &anime)]);
        for save in [both.clone(), client(&url, "hunter2")] {
            let answer = call(&app, "settings_save", save).await;
            assert_eq!(answer["errors"], json!([]), "{answer}");
        }
        let mut left = both;
        let media_paths = &mut left["config"][0]["item"]["media_paths"];
        media_paths.as_array_mut().expect("media paths").pop();
        // As the page sends it, and as the save would make it.
        media_paths[0]["shows"] = json!(true);
        let answer = call(&app, "settings_save", left).await;
        assert_eq!(answer["errors"], json!([]), "{answer}");
    }

    /// Setup offers the folders the imported Radarr's and Sonarr's categories have.
    #[tokio::test]
    async fn the_folders_radarr_and_sonarr_use_are_listed_beside_the_default() {
        let dir = tempfile::tempdir().expect("temp dir");
        let base = std::fs::canonicalize(dir.path()).expect("resolved");
        let app = crate::app_in(&base);
        let list = async || call(&app, "download_folder_list", json!({})).await;
        let none = json!({"default": null, "radarr": null, "sonarr": null});
        assert_eq!(list().await, none, "no client");

        let downloads = folder(&base, "downloads");
        let url = qbittorrent(&downloads).await;
        call(&app, "settings_save", client(&url, "hunter2")).await;
        (app.save_path_overlap.store)
            .call(|c| {
                for (source, category) in [("radarr", "movies"), ("sonarr", "gone")] {
                    let body = json!({"client": {"url": "http://q", "category": category}, "trackers": []});
                    let sql = "INSERT INTO import_offered (source, body) VALUES (?1, ?2)";
                    c.execute(sql, (source, body.to_string()))?;
                }
                Ok(())
            })
            .await
            .expect("offered");
        let listed = json!({
            "default": downloads, "radarr": downloads.join("movies"), "sonarr": null,
        });
        assert_eq!(list().await, listed);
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
        let mut save = library(&[("films", &films), ("shows", &shows)]);
        save["config"][0]["item"]["media_paths"][0]["download_folder"] =
            json!(folder(&base, "downloads"));
        let answer = call(&app, "settings_save", save).await;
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
        let url = qbittorrent(&folder(&base, "films/downloads")).await;
        let app = crate::app_in(&base);
        let answer = call(&app, "settings_save", client(&url, "hunter2")).await;
        assert_eq!(answer["errors"], json!([]), "{answer}");
        drop(app);
        library_file(&base, &folder(&base, "films"), None);
        let app = crate::app_in(&base);
        app.save_path_overlap.check().await.expect("checked");
        assert_eq!(overlaps(&app).await.len(), 1);
        let other = json!({"values": {"qbittorrent.category": "tv"}});
        let answer = call(&app, "settings_save", other).await;
        assert_eq!(answer["errors"], json!([]), "{answer}");
    }
}
