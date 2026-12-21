//! An Import while a Media path may not be mounted (#1456): what Radarr or Sonarr hold there
//! counts as held.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use axum::http::{StatusCode, header};
use axum::response::IntoResponse as _;
use bowerbird_compare::import::{ImportInput, ImportState, Importer};
use bowerbird_core::id::{LibraryId, MediaPathId};
use bowerbird_core::store::Store;
use bowerbird_core::{EventBus, ExternalIds, Kind, Library, Scope, Selection, WarningKind};
use bowerbird_http::HttpClient;
use bowerbird_http::testing::{Answer, Call, replay};
use bowerbird_library::LibraryConfig;
use bowerbird_wants::{want, warning};

const KEY: &str = "hand-written";

/// The hand-written answers, their `/movies` and `/tv` moved under `root`.
fn answer(root: &Path, call: &Call) -> Answer {
    let segments: Vec<&str> = call.path.split('/').collect();
    let ["", source, "api", "v3", endpoint] = segments.as_slice() else {
        return Answer::Made(StatusCode::NOT_FOUND.into_response());
    };
    let name = match call.query.get("seriesId") {
        Some(id) => format!("{source}/{endpoint}_{id}.json"),
        None => format!("{source}/{endpoint}.json"),
    };
    // Two series have no episodes written: they read as holding none.
    let body = std::fs::read_to_string(fixtures().join(name)).unwrap_or_else(|_| "[]".into());
    let root = root.display();
    let body = (body.replace("\"/movies/", &format!("\"{root}/movies/")))
        .replace("\"/tv/", &format!("\"{root}/tv/"));
    Answer::Made(([(header::CONTENT_TYPE, "application/json")], body).into_response())
}

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/import/hand-written")
}

/// Every file the source names under `root/<media_path>`.
fn named_under(root: &Path, media_path: &str) -> Vec<PathBuf> {
    let mut named = Vec::new();
    for entry in std::fs::read_dir(fixtures().join(source_of(media_path))).unwrap() {
        let body = std::fs::read_to_string(entry.unwrap().path()).unwrap();
        let prefix = format!("\"path\": \"/{media_path}/");
        for (at, _) in body.match_indices(&prefix) {
            let rest = &body[at + prefix.len()..];
            let path = &rest[..rest.find('"').unwrap()];
            named.push(root.join(media_path).join(path));
        }
    }
    named
}

fn source_of(media_path: &str) -> &'static str {
    if media_path == "movies" {
        "radarr"
    } else {
        "sonarr"
    }
}

fn put(paths: &[PathBuf]) {
    for path in paths {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, b"video").unwrap();
    }
}

struct World {
    _dir: tempfile::TempDir,
    root: PathBuf,
    store: Store,
    importer: Importer,
    url: String,
}

impl World {
    /// `movies` and `tv` Media paths under a temp folder, neither created.
    async fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("library");
        let store = bowerbird_wants::testing::store(dir.path());
        let library: Library = serde_json::from_value(serde_json::json!({
            "media_paths": [
                {"id": "movies", "path": root.join("movies")},
                {"id": "tv", "path": root.join("tv")},
            ],
        }))
        .unwrap();
        let libraries = BTreeMap::from([(LibraryId::new(Library::ID), library)]);
        let libraries = tokio::sync::watch::channel(Arc::new(libraries)).1;
        let importer = Importer::new(
            &HttpClient::new().unwrap(),
            &store,
            &EventBus::default(),
            &bowerbird_rules::Profiles::builtin(),
            &LibraryConfig::new(libraries),
        );
        let served = root.clone();
        let url = replay(fixtures(), move |call| answer(&served, call))
            .await
            .unwrap();
        Self {
            _dir: dir,
            root,
            store,
            importer,
            url,
        }
    }

    async fn import(&self) -> ImportState {
        let input: ImportInput = serde_json::from_value(serde_json::json!({
            "radarr_url": format!("{}/radarr", self.url),
            "radarr_api_key": KEY,
            "sonarr_url": format!("{}/sonarr", self.url),
            "sonarr_api_key": KEY,
        }))
        .unwrap();
        let (state, _) = self.importer.run(input).await.unwrap();
        assert!(
            state.error.is_none(),
            "the run went to its end: {:?}",
            state.error
        );
        state
    }

    /// The Scope of the Want of the show or film with this TVDB or TMDB id.
    async fn wanted(&self, kind: Kind, id: u64) -> Option<Scope> {
        let ids = match kind {
            Kind::Show => ExternalIds {
                tvdb_id: Some(id),
                ..ExternalIds::default()
            },
            Kind::Film => ExternalIds {
                tmdb_id: Some(id),
                ..ExternalIds::default()
            },
        };
        self.store
            .call(move |connection| {
                let Some(title) = want::find(connection, kind, "-", None, &ids)? else {
                    return Ok(None);
                };
                Ok(want::of_title(connection, &title.id)?.map(|held| held.scope))
            })
            .await
            .unwrap()
    }

    /// The open `scan_refused` Warnings, by Media path.
    async fn refused(&self) -> Vec<(Option<MediaPathId>, String)> {
        self.store
            .call(|connection| {
                Ok(warning::list(connection)?
                    .into_iter()
                    .filter(|open| open.kind == WarningKind::ScanRefused)
                    .map(|open| (open.media_path_id, open.message))
                    .collect())
            })
            .await
            .unwrap()
    }
}

/// Example Panel Show (tvdb 800238): every season but the specials, four episodes missing.
const PANEL_SHOW: u64 = 800_238;

fn all() -> Scope {
    Scope {
        selection: Selection::All,
        future: true,
        specials: false,
    }
}

fn seasons_of(scope: &Scope) -> Vec<u32> {
    let Selection::Chosen { seasons, parts, .. } = &scope.selection else {
        panic!("chosen by episode: {scope:?}");
    };
    assert!(seasons.is_empty(), "{scope:?}");
    parts.iter().map(|part| part.season).collect()
}

/// A missing `tv` folder and one that lists nothing are each read as not mounted: the shows
/// held there want only what Sonarr lacks, and the Warning the scan raises is open. The mounted
/// `movies` beside it is imported as usual.
#[tokio::test]
async fn an_import_while_a_media_path_is_not_mounted_wants_nothing_held_there() {
    for empty in [false, true] {
        let world = World::new().await;
        let films = named_under(&world.root, "movies");
        put(&films);
        if empty {
            std::fs::create_dir_all(world.root.join("tv")).unwrap();
        }
        let tv_files = named_under(&world.root, "tv").len();

        let state = world.import().await;
        let panel = world.wanted(Kind::Show, PANEL_SHOW).await.unwrap();
        assert_eq!(seasons_of(&panel), [2, 3, 3, 4], "only the four missing");
        assert_eq!(state.counts.files_absent, tv_files as u32, "{state:?}");
        assert_eq!(state.counts.files_not_found, 0, "{state:?}");
        assert_eq!(state.counts.files_adopted, films.len() as u32, "{state:?}");
        let refused = world.refused().await;
        assert_eq!(refused.len(), 1, "{refused:?}");
        assert_eq!(refused[0].0, Some(MediaPathId::new("tv")));

        // Nearest: a film Radarr lacks on the mounted Media path is still wanted.
        let charade = world.wanted(Kind::Film, 900_007).await;
        assert!(charade.is_some(), "a missing film beside it is wanted");
    }
}

/// A film held on a Media path not mounted gets no Want either. When the Media paths are back,
/// the next Import adopts their files and the usual rules apply.
#[tokio::test]
async fn once_the_media_path_is_back_the_usual_rules_apply() {
    let world = World::new().await;
    let state = world.import().await;
    assert_eq!(world.wanted(Kind::Film, METROPOLIS).await, None);
    assert_eq!(world.refused().await.len(), 2);
    let films = named_under(&world.root, "movies");
    let tv = named_under(&world.root, "tv");
    assert_eq!(state.counts.files_absent as usize, films.len() + tv.len());
    put(&films);
    put(&tv);

    let state = world.import().await;
    assert_eq!(state.counts.files_absent, 0, "{state:?}");
    let adopted = state.counts.files_adopted as usize;
    assert_eq!(adopted, films.len() + tv.len(), "{state:?}");
    assert_eq!(world.wanted(Kind::Show, PANEL_SHOW).await, Some(all()));
    let film = Scope {
        selection: Selection::All,
        future: false,
        specials: false,
    };
    assert_eq!(world.wanted(Kind::Film, METROPOLIS).await, Some(film));
}

/// Metropolis (1927), monitored and held.
const METROPOLIS: u64 = 900_002;

/// A mounted Media path with one held file deleted is not read as unmounted: that file is not
/// on disk, and nothing raises a Warning.
#[tokio::test]
async fn a_mounted_media_path_missing_one_file_is_not_unmounted() {
    let world = World::new().await;
    put(&named_under(&world.root, "movies"));
    let mut tv = named_under(&world.root, "tv");
    tv.pop();
    put(&tv);

    let state = world.import().await;
    assert_eq!(state.counts.files_absent, 0, "{state:?}");
    assert_eq!(state.counts.files_not_found, 1, "{state:?}");
    assert!(world.refused().await.is_empty());
}

/// A monitored film Radarr says it holds, whose file is gone from a mounted Media path,
/// is missing here and is asked for, as a show's missing episode is.
#[tokio::test]
async fn a_monitored_films_file_gone_from_a_mounted_media_path_is_wanted() {
    let world = World::new().await;
    let mut films = named_under(&world.root, "movies");
    // The second film Radarr lists: monitored and held.
    films.remove(1);
    put(&films);
    put(&named_under(&world.root, "tv"));

    let state = world.import().await;
    assert_eq!(state.counts.files_not_found, 1, "{state:?}");
    assert!(world.refused().await.is_empty());
    assert!(
        world.wanted(Kind::Film, METROPOLIS).await.is_some(),
        "the monitored film whose file is gone is asked for: {state:?}"
    );
}
