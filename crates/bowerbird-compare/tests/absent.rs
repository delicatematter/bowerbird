//! An Import over the hand-written answers and files on disk: a Media path that may not be
//! mounted, where what Radarr or Sonarr hold counts as held, and what they know of a file.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use axum::http::{StatusCode, header};
use axum::response::IntoResponse as _;
use bowerbird_compare::import::{ImportInput, ImportState, Importer};
use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::{IndexerId, LibraryId, MediaPathId};
use bowerbird_core::plugin::IndexerProtocol;
use bowerbird_core::store::Store;
use bowerbird_core::{EventBus, ExternalIds, Kind, Library, Scope, Selection, WarningKind};
use bowerbird_http::HttpClient;
use bowerbird_http::testing::{Answer, Call, replay};
use bowerbird_library::LibraryConfig;
use bowerbird_wants::{want, warning};

const KEY: &str = "hand-written";

/// The hand-written answers, their `/movies` and `/tv` moved under `root`.
fn answer(root: &Path, call: &Call, called: &str) -> Answer {
    let segments: Vec<&str> = call.path.split('/').collect();
    let ["", source, "api", "v3", endpoint] = segments.as_slice() else {
        return Answer::Made(StatusCode::NOT_FOUND.into_response());
    };
    let of = call.query.get("seriesId").or(call.query.get("eventType"));
    let page = call.query.get("page").filter(|page| *page != "1");
    let name: String = [
        Some(*endpoint),
        of.map(|of| &**of),
        page.map(|page| &**page),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join("_");
    let name = format!("{source}/{name}.json");
    // Two series have no episodes written: they read as holding none.
    let body = std::fs::read_to_string(fixtures().join(name)).unwrap_or_else(|_| "[]".into());
    let root = root.display();
    let body = (body.replace("\"/movies/", &format!("\"{root}/movies/")))
        .replace("\"/tv/", &format!("\"{root}/tv/"))
        .replace("Remux-2160p", called);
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
    history_fails: Arc<AtomicBool>,
    /// What Radarr now calls the file it called `Remux-2160p`.
    called: Arc<Mutex<&'static str>>,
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
            &bowerbird_profiles::Profiles::shipped(),
            &LibraryConfig::new(libraries),
            std::sync::Arc::new(bowerbird_core::fake::FakeContainerReader),
        );
        let served = root.clone();
        let history_fails = Arc::<AtomicBool>::default();
        let fails = Arc::clone(&history_fails);
        let called = Arc::new(Mutex::new("Remux-2160p"));
        let now = Arc::clone(&called);
        let answers = move |call: &Call| {
            if call.path.ends_with("/history") && fails.load(Ordering::Relaxed) {
                return Answer::Made(StatusCode::BAD_REQUEST.into_response());
            }
            answer(&served, call, *now.lock().unwrap())
        };
        let url = replay(fixtures(), answers).await.unwrap();
        Self {
            _dir: dir,
            root,
            store,
            importer,
            url,
            history_fails,
            called,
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
        let state = self.importer.run(input).await.unwrap();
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

    /// The one media file whose path holds `name`.
    async fn held(&self, name: &'static str) -> serde_json::Value {
        let read = move |connection: &mut rusqlite::Connection| {
            let like = format!("%{name}%");
            let sql = "SELECT body FROM media_file WHERE path LIKE ?1";
            Ok(connection.query_row(sql, [like], |row| row.get::<_, String>(0))?)
        };
        serde_json::from_str(&self.store.call(read).await.unwrap()).unwrap()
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

/// A missing `tv` folder and one that lists nothing are each read as not mounted: the shows
/// held there want new episodes only, as no season is known whole, and the Warning the scan raises is open. The mounted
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
        assert_eq!(panel, Scope::seasons([].into(), true));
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

/// A file named only by its Title takes from the source what its own name lacks, and its Tracker
/// once that one is here.
#[tokio::test]
async fn a_bare_named_file_takes_what_the_source_knows_of_it() {
    let world = World::new().await;
    put(&named_under(&world.root, "movies"));
    put(&named_under(&world.root, "tv"));
    let general = "The.General.1926.1080p.BluRay.x264-EXAMPLE";
    let metropolis = "Metropolis.1927.1080p.WEB-DL.H.264-EXAMPLE";
    let pack = "Flatmates.S01.1080p.WEB-DL.H.264-EXAMPLE";
    // Its file; its source, resolution and modifier; its Release, whether from `example`, and when.
    type Row = (
        &'static str,
        [Option<&'static str>; 3],
        Option<(&'static str, bool, &'static str)>,
    );
    let rows: [Row; 7] = [
        (
            "Nosferatu (1922)",
            [Some("blu_ray"), Some("2160p"), Some("remux")],
            None,
        ),
        (
            "Metropolis (1927)",
            [Some("web_dl"), Some("1080p"), None],
            Some((metropolis, true, "2026-03-02T10:00:00Z")),
        ),
        (
            "The General (1926)",
            [Some("blu_ray"), Some("1080p"), None],
            Some((general, false, "2026-02-01T10:00:00Z")),
        ),
        ("His Girl Friday (1940)", [None, Some("1080p"), None], None),
        ("Metropolis (2031)", [None, None, None], None),
        (
            "Flatmates - S01E01",
            [Some("blu_ray"), Some("1080p"), Some("remux")],
            None,
        ),
        (
            "Flatmates - S01E04",
            [Some("web_dl"), Some("1080p"), None],
            Some((pack, true, "2026-03-02T10:00:01Z")),
        ),
    ];
    for tracker_here in [false, true] {
        if tracker_here {
            let trackers = BTreeMap::from([("example", ()), ("other", ())].map(|(id, ())| {
                let feed: Arc<dyn IndexerProtocol> = FakeFeed::finding(Vec::new());
                (IndexerId::new(id), feed)
            }));
            world
                .importer
                .name_trackers(Arc::new(move || trackers.clone()));
        }
        world.import().await;
        for (file, quality, grabbed) in &rows {
            let held = world.held(file).await;
            let text = |key: &str| held["quality"][key].as_str();
            assert_eq!(
                ["source", "resolution", "modifier"].map(text),
                *quality,
                "{file}"
            );
            let of = &held["recognized"];
            let read = of["release_name"].as_str().map(|name| {
                let at = held["grabbed_at"].as_str().unwrap();
                (name, of["indexer_id"].as_str(), at)
            });
            let expected = grabbed
                .map(|(name, ours, at)| (name, (ours && tracker_here).then_some("example"), at));
            assert_eq!(read, expected, "{file}, its Tracker here: {tracker_here}");
        }
    }
}

/// Everything else comes in while the history does not answer, and the next run has it.
#[tokio::test]
async fn an_import_goes_on_without_the_history() {
    let world = World::new().await;
    put(&named_under(&world.root, "movies"));
    world.history_fails.store(true, Ordering::Relaxed);
    world.import().await;
    let held = world.held("Metropolis (1927)").await;
    assert_eq!(held["quality"]["source"], "web_dl", "{held}");
    assert!(held["recognized"].is_null(), "{held}");
    world.history_fails.store(false, Ordering::Relaxed);
    world.import().await;
    let held = world.held("Metropolis (1927)").await;
    assert!(held["recognized"].is_object(), "{held}");
}

/// What an import stored of a file stays when a later one hears less, or something else.
#[tokio::test]
async fn a_later_import_drops_no_source() {
    let world = World::new().await;
    put(&named_under(&world.root, "movies"));
    for called in ["Remux-2160p", "Unknown", "WEBDL-2160p"] {
        *world.called.lock().unwrap() = called;
        world.import().await;
        let quality = &world.held("Nosferatu (1922)").await["quality"];
        let kept = (quality["source"].as_str(), quality["modifier"].as_str());
        assert_eq!(kept, (Some("blu_ray"), Some("remux")), "{called}");
    }
}
