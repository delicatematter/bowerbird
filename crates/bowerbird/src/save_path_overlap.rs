//! No Media path holds a folder downloads are saved in, or lies inside it: a save that would make
//! one is refused, and one a hand-edited file, qBittorrent or the disk brings raises a
//! `save_path_overlap` Warning. Such a folder is a Media path's `download_folder`, which each must
//! have. Both ask `bowerbird_library::save_path_overlaps`.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use bowerbird_core::id::MediaPathId;
use bowerbird_core::store::Store;
use bowerbird_core::{
    ConfigKind, ErrorKind, Event, EventBus, Library, LoggedEvent, MediaPath, OperationError,
};
use bowerbird_indexers::qbittorrent::{NOT_MAPPED, QbittorrentSettings};
use bowerbird_library::{
    LibraryConfig, Overlap, download_folder_of, save_path_refusal, save_path_warning,
};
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

/// Refuses a save that adds or edits a Media path without a `download_folder`, or brings a Media
/// path and a `download_folder` into an overlap; each under the key the save changed. One already
/// there is the Warning's.
pub(crate) fn joint_check(library: LibraryConfig) -> JointCheck {
    Arc::new(move |save: JointSave| {
        let library = library.clone();
        Box::pin(async move {
            // Blocks on file I/O.
            let refused = tokio::task::spawn_blocking(move || {
                download_folder_refusals(&library, &settings_in(&save.after), &save.changes)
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

fn download_folder_refusals(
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
            // Of two an older build saved without, each is given one in a save of its own.
            if edited(of) {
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
    pub(crate) library: LibraryConfig,
    pub(crate) store: Store,
    pub(crate) bus: EventBus,
}

impl SavePathOverlap {
    pub(crate) async fn check(&self) -> anyhow::Result<()> {
        let library = self.library.library();
        let found = tokio::task::spawn_blocking(move || -> BTreeMap<MediaPathId, String> {
            let Some(library) = library else {
                return BTreeMap::new();
            };
            let mut found = BTreeMap::new();
            for of in &library.media_paths {
                let Some(folder) = of.own_download_folder() else {
                    continue;
                };
                let name = download_folder_of(&of.id);
                for (id, overlap) in bowerbird_library::save_path_overlaps(&library, folder) {
                    let path = library
                        .media_path(&id)
                        .map(|media_path| media_path.path.as_path());
                    let why = why(&id, path, overlap, (&name, folder));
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

    /// Subscribes first, so a save or scan during the first check is checked again. A slow disk
    /// must not hold the start.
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
                0 => json!({"id": id, "path": path, "download_folder": crate::testing::DOWNLOADS, "films": true, "shows": true}),
                _ => json!({"id": id, "path": path, "download_folder": crate::testing::DOWNLOADS, "films": true, "tags": [["anime"]]}),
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

    /// A Library an older build saved, or a person wrote by hand.
    fn library_file(base: &Path, media_paths: &Value) {
        let config = folder(base, "state/config/library");
        // JSON is YAML.
        let library = json!({"media_paths": media_paths}).to_string();
        std::fs::write(config.join("library.yaml"), library).expect("library.yaml");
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

    /// A Media path that holds another's download folder, is it, or lies inside it is refused under
    /// its path, in the words the folder check says before the save.
    #[tokio::test]
    async fn a_media_path_overlapping_a_download_folder_is_refused_under_its_path() {
        let dir = tempfile::tempdir().expect("temp dir");
        let base = std::fs::canonicalize(dir.path()).expect("resolved");
        let [films, downloads] = ["films", "library/downloads"].map(|name| folder(&base, name));
        let app = crate::app_in(&base);
        let mut save = library(&[("films", &films)]);
        save["config"][0]["item"]["media_paths"][0]["download_folder"] = json!(downloads);
        let answer = call(&app, "settings_save", save).await;
        assert_eq!(answer["errors"], json!([]), "{answer}");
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
            let media_paths = &mut save["config"][0]["item"]["media_paths"];
            media_paths[0]["download_folder"] = json!(apart);
            media_paths[1]["download_folder"] = json!(downloads);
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
            ("the top", PathBuf::from("/"), true),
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
        library_file(
            &base,
            &json!([{"id": "all", "path": all, "download_folder": downloads}]),
        );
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

        let other = json!({"values": {"qbittorrent.category": "tv"}});
        let answer = call(&app, "settings_save", other).await;
        assert_eq!(answer["errors"], json!([]), "another save: {answer}");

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
        use axum::http::{HeaderMap, StatusCode, header};
        use axum::response::IntoResponse;
        let preferences = json!({"save_path": folder, "auto_tmm_enabled": false});
        let login = move |body: String| async move {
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
        url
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

    /// No save takes a new or edited Media path without a download folder, a client set or not. Of
    /// two an older build saved without, each is given one, and either removed, on its own.
    #[tokio::test]
    async fn a_media_path_saves_only_with_a_download_folder() {
        let dir = tempfile::tempdir().expect("temp dir");
        let base = std::fs::canonicalize(dir.path()).expect("resolved");
        let [films, anime, downloads] =
            ["films", "anime", "downloads"].map(|name| folder(&base, name));
        let entry = |id: &str, path: &Path, own: Value| {
            let tags = if id == "anime" {
                json!([["anime"]])
            } else {
                json!([])
            };
            json!({"id": id, "path": path, "films": true, "shows": true, "tags": tags,
                "download_folder": own})
        };
        let none = Value::Null;
        let old = json!([
            entry("anime", &anime, none.clone()),
            entry("films", &films, none.clone())
        ]);
        for (case, before, media_paths, refused) in [
            (
                "added",
                None,
                json!([entry("films", &films, none.clone())]),
                true,
            ),
            (
                "added blank",
                None,
                json!([entry("films", &films, json!(""))]),
                true,
            ),
            (
                "added with one",
                None,
                json!([entry("films", &films, json!(downloads))]),
                false,
            ),
            (
                "edited",
                Some(&old),
                json!([old[0], entry("films", &downloads, none.clone())]),
                true,
            ),
            (
                "one given its own",
                Some(&old),
                json!([old[0], entry("films", &films, json!(downloads))]),
                false,
            ),
            ("the other removed", Some(&old), json!([old[1]]), false),
        ] {
            let state = tempfile::tempdir().expect("temp dir");
            if let Some(before) = before {
                library_file(state.path(), before);
            }
            let app = crate::app_in(state.path());
            let item = json!({"media_paths": media_paths});
            let save = json!({"config": [{"kind": "library", "id": "library", "item": item}]});
            let answer = call(&app, "settings_save", save).await;
            let own = "media_paths.films.download_folder".to_owned();
            let expected = refused.then(|| (own, "required".to_owned()));
            assert_eq!(
                refusals(&answer),
                Vec::from_iter(expected),
                "{case}: {answer}"
            );
        }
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
}
