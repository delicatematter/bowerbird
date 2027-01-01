//! Setup's Import while Radarr and Sonarr name folders Bowerbird sees somewhere else
//! (BEHAVIORS.md 8.7).
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use axum::Json;
use axum::response::IntoResponse as _;
use bowerbird_compare::import::{ImportInput, Importer, register};
use bowerbird_core::id::{LibraryId, ProfileId, UserId};
use bowerbird_core::plugin::{Container, ContainerReader, Picture, ReadFailure};
use bowerbird_core::store::Store;
use bowerbird_core::{
    CallContext, Caller, ErrorKind, EventBus, Library, Nudge, OperationError, Profile, Registry,
};
use bowerbird_http::HttpClient;
use bowerbird_http::testing::{Answer, Call, replay};
use bowerbird_library::LibraryConfig;
use bowerbird_profiles::{Profiles, shipped_profiles};
use serde_json::{Value, json};

/// A film as Radarr names it: its folder's name and its file's size.
type Film = (&'static str, u64);

const HEAT: Film = ("Heat (1995)", 5);
const RONIN: Film = ("Ronin (1998)", 6);
const FLOW: Film = ("Flow (2024)", 7);

/// Ends the name of a film Radarr keeps in `/data/copies`, its folder named without it.
const COPY: &str = " copy";

/// What Radarr and Sonarr give in place of a password or a key.
const MASK: &str = "********";

struct World {
    dir: tempfile::TempDir,
    store: Store,
    bus: EventBus,
    importer: Importer,
    registry: Registry,
    library_config: LibraryConfig,
    libraries: tokio::sync::watch::Sender<Arc<BTreeMap<LibraryId, Library>>>,
    profiles_config: Profiles,
    profiles: tokio::sync::watch::Sender<Arc<BTreeMap<ProfileId, Profile>>>,
    url: String,
    /// Calls for one show's episodes.
    read_episodes: Arc<std::sync::atomic::AtomicU32>,
}

impl World {
    /// Setup with the Media paths `movies`, `more` and `tv`, a Radarr with `films` in
    /// `/data/movies` and a Sonarr with `shows` in `/data/tv`, one episode each.
    async fn new(films: &[Film], shows: &[Film]) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let ids = ["movies", "more", "tv"];
        let media_paths = ids.map(|id| {
            std::fs::create_dir_all(dir.path().join(id)).unwrap();
            json!({"id": id, "path": dir.path().join(id)})
        });
        let store = bowerbird_wants::testing::store(dir.path());
        let library: Library =
            serde_json::from_value(json!({"media_paths": media_paths.to_vec()})).unwrap();
        let libraries = BTreeMap::from([(LibraryId::new(Library::ID), library)]);
        let bus = EventBus::default();
        let (libraries, read) = tokio::sync::watch::channel(Arc::new(libraries));
        let library_config = LibraryConfig::new(read);
        let (profiles, read) = tokio::sync::watch::channel(Arc::new(shipped_profiles()));
        let profiles_config = Profiles::new(read);
        let (importer, registry) = started(&store, &bus, &library_config, &profiles_config);
        let begin = |c: &mut rusqlite::Connection| bowerbird_library::onboarding::begin(c, Some(0));
        store.call(begin).await.unwrap();
        let (films, shows) = (films.to_vec(), shows.to_vec());
        let read_episodes = Arc::<std::sync::atomic::AtomicU32>::default();
        let reads = Arc::clone(&read_episodes);
        let url = replay(dir.path().to_owned(), move |call| {
            if call.query.contains_key("seriesId") {
                reads.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            }
            answer(&films, &shows, call)
        });
        let url = url.await.unwrap();
        Self {
            dir,
            store,
            bus,
            importer,
            registry,
            library_config,
            libraries,
            profiles_config,
            profiles,
            url,
            read_episodes,
        }
    }

    /// A new process on the same store, with Radarr and Sonarr gone; the state once it settles.
    async fn restart(&mut self) -> Value {
        self.url = "http://127.0.0.1:9".to_owned();
        self.bus = EventBus::default();
        (self.importer, self.registry) = started(
            &self.store,
            &self.bus,
            &self.library_config,
            &self.profiles_config,
        );
        let mut nudges = self.bus.subscribe_nudges();
        self.importer.resume().await.unwrap();
        let state = self.call("import_get", json!({})).await.unwrap();
        if state["running"] == true {
            while nudges.recv().await.unwrap() != (Nudge::Import { running: false }) {}
        }
        self.call("import_get", json!({})).await.unwrap()
    }

    fn at(&self, path: &str) -> PathBuf {
        self.dir.path().join(path)
    }

    /// Writes each film's file under `folder`.
    fn put(&self, folder: &str, films: &[Film]) {
        for (name, bytes) in films {
            write(&self.at(folder).join(name).join("film.mkv"), *bytes);
        }
    }

    async fn call(&self, name: &str, input: Value) -> Result<Value, OperationError> {
        let caller = Caller::User(UserId::generate());
        self.registry
            .call(CallContext { caller }, name, input)
            .await
    }

    fn input(&self) -> Value {
        json!({
            "radarr_url": format!("{}/radarr", self.url), "radarr_api_key": "hand-written",
            "sonarr_url": format!("{}/sonarr", self.url), "sonarr_api_key": "hand-written",
        })
    }

    /// Makes the call, then waits until the import it starts ends or waits.
    async fn settled(&self, name: &str, input: Value) -> Value {
        let mut nudges = self.bus.subscribe_nudges();
        let answer = self.call(name, input).await.unwrap();
        if answer["running"] == true {
            while nudges.recv().await.unwrap() != (Nudge::Import { running: false }) {}
        }
        self.call("import_get", json!({})).await.unwrap()
    }

    /// An import_run, up to where it ends or waits.
    async fn import(&self) -> Value {
        self.settled("import_run", self.input()).await
    }

    async fn titles(&self) -> u32 {
        let count = |c: &mut rusqlite::Connection| {
            Ok(c.query_row("SELECT count(*) FROM title", [], |row| row.get(0))?)
        };
        self.store.call(count).await.unwrap()
    }

    async fn run_sql(&self, sql: &'static str) {
        let run = move |c: &mut rusqlite::Connection| Ok(c.execute_batch(sql)?);
        self.store.call(run).await.unwrap();
    }

    /// What `/data/movies` is suggested to be, under the temp folder.
    fn suggested(&self, state: &Value) -> Option<String> {
        let unseen = state["unseen"].as_array().unwrap();
        assert_eq!(unseen[0]["folder"], "/data/movies", "{state}");
        let path = unseen[0]["suggested"]["path"].as_str()?;
        let inside = Path::new(path).strip_prefix(self.dir.path()).unwrap();
        Some(inside.display().to_string())
    }
}

/// Reads every file as 2160p.
struct Pictures;

impl ContainerReader for Pictures {
    fn read<'a>(
        &'a self,
        _: &'a Path,
    ) -> futures::future::BoxFuture<'a, Result<Option<Container>, ReadFailure>> {
        let picture = Some(Picture {
            width: 3840,
            height: 1608,
        });
        let container = Container {
            picture,
            ..Container::default()
        };
        Box::pin(std::future::ready(Ok(Some(container))))
    }
}

fn started(
    store: &Store,
    bus: &EventBus,
    library: &LibraryConfig,
    profiles: &Profiles,
) -> (Importer, Registry) {
    let importer = Importer::new(
        &HttpClient::new().unwrap(),
        store,
        bus,
        profiles,
        library,
        Arc::new(Pictures),
    );
    let mut registry = Registry::default();
    register(&mut registry, &importer).unwrap();
    (importer, registry)
}

fn write(path: &Path, bytes: u64) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::File::create(path).unwrap().set_len(bytes).unwrap();
}

fn answer(films: &[Film], shows: &[Film], call: &Call) -> Answer {
    let numbered = |all: &[Film], one: &dyn Fn(usize, &Film) -> Value| -> Value {
        all.iter()
            .enumerate()
            .map(|(at, film)| one(at + 1, film))
            .collect()
    };
    let show = call
        .query
        .get("seriesId")
        .and_then(|id| id.parse::<usize>().ok());
    let show = show.map(|id| shows[id - 1]);
    let body = match call.path.rsplit('/').next().unwrap() {
        "movie" => numbered(films, &|id, (name, bytes)| {
            let root = name
                .strip_suffix(COPY)
                .map_or("/data/movies", |_| "/data/copies");
            let folder = format!("{root}/{}", name.trim_end_matches(COPY));
            json!({
                "title": name, "tmdbId": id, "monitored": true, "rootFolderPath": root,
                "path": folder, "qualityProfileId": 4,
                "movieFile": {
                    "path": format!("{folder}/film.mkv"), "size": bytes,
                    "quality": {"quality": {"name": "Remux-2160p"}},
                },
            })
        }),
        "series" => numbered(shows, &|id, (name, _)| {
            json!({
                "id": id, "title": name, "tvdbId": id, "monitored": true,
                "rootFolderPath": "/data/tv", "path": format!("/data/tv/{name}"),
                "statistics": {"episodeFileCount": id},
                "seasons": [{"seasonNumber": 1, "monitored": true}],
            })
        }),
        "qualityprofile" => json!([{"id": 4, "name": "Ultra-HD"}]),
        "episode" => json!([{
            "seasonNumber": 1, "episodeNumber": 1, "monitored": true, "hasFile": true,
            "episodeFileId": 1,
        }]),
        "episodefile" => show.map_or(json!([]), |(name, bytes)| {
            let path = format!("/data/tv/{name}/Season 1/S01E01.mkv");
            json!([{"id": 1, "path": path, "size": bytes}])
        }),
        "tag" => json!([{"id": 1, "label": "kept"}]),
        "autotagging" => {
            let source = call.path.split('/').nth(1).unwrap();
            json!([{"name": source, "tags": [1]}])
        }
        "downloadclient" => json!([{"implementation": "QBittorrent", "enable": true, "fields": [
            {"name": "host", "value": "qbittorrent"}, {"name": "port", "value": 8080},
            {"name": "username", "value": "someone"}, {"name": "password", "value": MASK},
        ]}]),
        // Sonarr's answer cannot be read.
        "indexer" if call.path.starts_with("/sonarr/") => json!({}),
        "indexer" => json!([{"name": "Quay", "implementation": "Torznab", "enableRss": true,
            "fields": [
                {"name": "baseUrl", "value": "https://quay.example"},
                {"name": "apiKey", "value": MASK},
            ],
        }, {"name": "Harbor", "implementation": "Harbor", "protocol": "torrent", "enableRss": true}]),
        _ => json!([]),
    };
    Answer::Made(Json(body).into_response())
}

/// The import waits with nothing brought in, suggests both folders, and once they are
/// confirmed brings everything in at once. An import after setup still finds the files, and
/// asks nothing.
#[tokio::test]
async fn a_confirmed_folder_brings_in_everything_that_was_missing_under_it() {
    let shows = [("Andor", 8), ("Severance", 9)];
    let world = World::new(&[HEAT, RONIN], &shows).await;
    // Inside its Media path, at another name.
    world.put("movies/films", &[HEAT, RONIN]);
    for (name, bytes) in shows {
        write(&world.at(&format!("tv/{name}/Season 1/S01E01.mkv")), bytes);
    }

    let state = world.import().await;
    assert_eq!(
        (world.titles().await, &state["finished_at"]),
        (0, &Value::Null)
    );
    let folder = |source: &str, folder: &str, here: &str| {
        json!({
            "source": source, "folder": folder, "titles": 2, "files": 2,
            "suggested": {
                "path": world.at(here), "files_found": 2, "files_differ": 0, "refused": null,
            },
        })
    };
    let films = folder("radarr", "/data/movies", "movies/films");
    let tv = folder("sonarr", "/data/tv", "tv");
    assert_eq!(state["unseen"], json!([films, tv]));
    let shadow: ImportInput = serde_json::from_value(world.input()).unwrap();
    let refused = world.importer.run(shadow).await.unwrap_err();
    assert_eq!(
        refused.kind,
        ErrorKind::Conflict,
        "Shadow's own run leaves it waiting"
    );

    let confirm = json!({"folders": [
        {"source": "radarr", "folder": "/data/movies", "path": world.at("movies/films")},
        {"source": "sonarr", "folder": "/data/tv", "path": world.at("tv")},
    ]});
    let state = world.settled("import_rescan", confirm).await;
    let counts = |state: &Value| {
        let counts = &state["counts"];
        let held = ["files_adopted", "files_known", "files_outside"];
        (
            state["unseen"].clone(),
            held.map(|key| counts[key].as_u64().unwrap()),
        )
    };
    assert_eq!(counts(&state), (json!([]), [4, 0, 0]), "{state}");
    assert_eq!(world.titles().await, 4);
    let read = world.store.call(|c| {
        let count = "SELECT count(*) FROM media_file
             WHERE json_extract(body, '$.quality.resolution') = '2160p'";
        Ok(c.query_row(count, [], |row| row.get::<_, u32>(0))?)
    });
    assert_eq!(read.await.unwrap(), 4, "read before any scan");
    let remuxes = world.store.call(|c| {
        let count = "SELECT count(*) FROM media_file
             WHERE json_extract(body, '$.quality.modifier') = 'remux'";
        Ok(c.query_row(count, [], |row| row.get::<_, u32>(0))?)
    });
    assert_eq!(remuxes.await.unwrap(), 2, "as Radarr called them");

    world
        .run_sql("INSERT INTO onboarding_skipped (id) VALUES (1)")
        .await;
    let mut later = world.input();
    later["radarr_root_folders"] = json!({"/data/movies": "movies"});
    let state = world.settled("import_run", later).await;
    assert_eq!(counts(&state), (json!([]), [0, 4, 0]), "kept: {state}");
}

/// Only files that cannot be there by chance suggest a folder.
#[tokio::test]
async fn a_folder_is_suggested_only_when_its_files_prove_it() {
    let other_size = (RONIN.0, 60);
    type Case<'a> = (&'a str, &'a [(&'a str, &'a [Film])], Option<&'a str>);
    let cases: &[Case] = &[
        (
            "proven",
            &[("movies", &[HEAT, RONIN, FLOW])],
            Some("movies"),
        ),
        (
            "more than half",
            &[("movies", &[HEAT, RONIN])],
            Some("movies"),
        ),
        ("one film only", &[("movies", &[HEAT])], None),
        (
            "one at another size",
            &[("movies", &[HEAT, FLOW, other_size])],
            None,
        ),
        (
            "two folders alike",
            &[("movies", &[HEAT, RONIN]), ("more", &[HEAT, RONIN])],
            None,
        ),
        (
            "the fuller of two",
            &[("movies", &[HEAT, RONIN]), ("more", &[HEAT, RONIN, FLOW])],
            Some("more"),
        ),
        ("nowhere", &[], None),
    ];
    for (case, here, expected) in cases {
        let world = World::new(&[HEAT, RONIN, FLOW], &[]).await;
        for (folder, films) in *here {
            world.put(folder, films);
        }
        let state = world.import().await;
        assert_eq!(world.suggested(&state).as_deref(), *expected, "{case}");
    }
    let films = [HEAT, RONIN, FLOW, ("Up (2009)", 8)];
    let world = World::new(&films, &[]).await;
    world.put("movies", &films[..2]);
    let state = world.import().await;
    assert_eq!(world.suggested(&state), None, "only half");
}

/// A folder a person types is taken by the same files. Refused, it changes nothing.
#[tokio::test]
async fn a_typed_folder_is_checked_before_it_is_taken() {
    let world = World::new(&[HEAT, RONIN, FLOW], &[]).await;
    world.put("movies/same", &[HEAT, RONIN, (FLOW.0, 70)]);
    world.put("movies/other", &[(HEAT.0, 50), RONIN]);
    world.put("outside", &[HEAT, RONIN]);
    let state = world.import().await;
    assert_eq!(world.suggested(&state), None, "Flow is another size");
    let answered = |path: &str| {
        let path = world.at(path);
        json!({"source": "radarr", "folder": "/data/movies", "path": path})
    };
    let cases = [
        ("movies/same", 2, 1, None),
        (
            "movies/other",
            1,
            1,
            Some("most of the files have another size here"),
        ),
        ("movies", 0, 0, Some("none of the files are in this folder")),
        ("movies/gone", 0, 0, Some("no such folder")),
        ("outside", 0, 0, Some("in no media path")),
    ];
    for (path, found, differ, refused) in cases {
        let looked = world
            .call("import_folder_check", answered(path))
            .await
            .unwrap();
        let expected = json!({
            "path": world.at(path), "files_found": found, "files_differ": differ,
            "refused": refused,
        });
        assert_eq!(looked, expected, "{path}");
        if refused.is_some() {
            let input = json!({"folders": [answered(path)]});
            let error = world.call("import_rescan", input).await.unwrap_err();
            assert_eq!(error.kind, ErrorKind::InvalidInput, "{path}");
        }
    }
    let forgotten = json!({"folders": [{"source": "radarr", "folder": "/data/movies"}]});
    let error = world.call("import_rescan", forgotten).await.unwrap_err();
    assert_eq!(
        error.kind,
        ErrorKind::InvalidInput,
        "no path is not leaving it out"
    );
    let state = world.call("import_get", json!({})).await.unwrap();
    assert_eq!(state["unseen"].as_array().unwrap().len(), 1, "{state}");
    let input = json!({"folders": [answered("movies/same")]});
    let state = world.settled("import_rescan", input).await;
    assert_eq!(state["counts"]["files_adopted"], 3, "{state}");
}

/// Files a film in the Library holds are never a second film's.
#[tokio::test]
async fn a_folder_with_another_titles_files_is_refused() {
    let world = World::new(&[HEAT, RONIN], &[HEAT, RONIN]).await;
    world.put("movies", &[HEAT, RONIN]);
    let folder = |source: &str, folder: &str| json!({"source": source, "folder": folder, "path": world.at("movies")});
    let state = world.import().await;
    assert_eq!(world.suggested(&state).as_deref(), Some("movies"));
    let input = json!({"folders": [folder("radarr", "/data/movies")]});
    let state = world.settled("import_rescan", input).await;
    assert_eq!(state["unseen"][0]["folder"], "/data/tv", "{state}");
    let aside = json!({"folders": [{"source": "sonarr", "folder": "/data/tv", "path": null}]});
    world.settled("import_rescan", aside).await;

    // The two films now read as other ones, and their folder as not placed.
    world
        .run_sql(
            "UPDATE title SET body = json_set(body, '$.ids.tmdb_id', 900 + rowid);
             DELETE FROM import_root_folder;",
        )
        .await;
    let state = world.import().await;
    assert_eq!(world.suggested(&state), None);
    let looked = world.call("import_folder_check", folder("radarr", "/data/movies"));
    let refused = looked.await.unwrap()["refused"].clone();
    assert_eq!(refused, "another film or show has files here");
}

/// Two folders of Radarr's with the same films: the files here are one's, so neither is
/// suggested, and only one can take them.
#[tokio::test]
async fn two_folders_never_take_the_same_files() {
    let copies = [("Heat (1995) copy", HEAT.1), ("Ronin (1998) copy", RONIN.1)];
    let world = World::new(&[HEAT, RONIN, copies[0], copies[1]], &[]).await;
    world.put("movies", &[HEAT, RONIN]);
    let suggested = |state: &Value| -> Vec<Value> {
        let unseen = state["unseen"].as_array().unwrap().iter();
        unseen
            .map(|one| json!([one["folder"], one["suggested"]]))
            .collect()
    };
    let state = world.import().await;
    let neither = [json!(["/data/copies", null]), json!(["/data/movies", null])];
    assert_eq!(suggested(&state), neither);

    let place =
        |folder: &str| json!({"source": "radarr", "folder": folder, "path": world.at("movies")});
    let both = json!({"folders": [place("/data/movies"), place("/data/copies")]});
    let error = world.call("import_rescan", both).await.unwrap_err();
    assert_eq!(error.kind, ErrorKind::InvalidInput);
    let named = error.message.starts_with("folders.1.path: ");
    assert!(named, "the page shows it under that row: {error:?}");
    let state = world.call("import_get", json!({})).await.unwrap();
    assert_eq!(suggested(&state), neither, "refused, it kept neither");

    let one = json!({"folders": [place("/data/movies")]});
    let state = world.settled("import_rescan", one).await;
    assert_eq!(suggested(&state), [json!(["/data/copies", null])]);
    let error = world
        .call("import_rescan", json!({"folders": [place("/data/copies")]}))
        .await;
    assert_eq!(error.unwrap_err().kind, ErrorKind::InvalidInput);
}

/// Set aside, the import goes on without the files. A rescan alone finds a folder that is there
/// by now, and an import a person starts asks again.
#[tokio::test]
async fn a_folder_set_aside_stops_nothing_until_a_person_imports_again() {
    let world = World::new(&[HEAT, RONIN], &[]).await;
    let aside = json!({"folders": [{"source": "radarr", "folder": "/data/movies", "path": null}]});
    world.import().await;
    let state = world.settled("import_rescan", aside.clone()).await;
    assert_eq!(
        (&state["unseen"], &state["counts"]["files_outside"]),
        (&json!([]), &json!(2))
    );
    let shadow: ImportInput = serde_json::from_value(world.input()).unwrap();
    let ran = world.importer.run(shadow).await.unwrap();
    assert!(
        ran.unseen.is_empty() && ran.finished_at.is_some(),
        "{ran:?}"
    );

    let state = world.import().await;
    assert_eq!(world.suggested(&state), None, "asked again");
    world.put("movies", &[HEAT, RONIN]);
    let state = world.settled("import_rescan", json!({})).await;
    assert_eq!(world.suggested(&state).as_deref(), Some("movies"));
}

/// After setup an import neither waits nor suggests: the files count as outside.
#[tokio::test]
async fn an_import_after_setup_asks_about_no_folder() {
    let world = World::new(&[HEAT, RONIN], &[]).await;
    world.put("movies", &[HEAT, RONIN]);
    world
        .run_sql("INSERT INTO onboarding_skipped (id) VALUES (1)")
        .await;
    let state = world.import().await;
    assert_eq!(
        (&state["unseen"], &state["counts"]["files_outside"]),
        (&json!([]), &json!(2))
    );
    assert_eq!(state["offers"], Value::Null);
}

/// A restart keeps the wait: the folders, their suggestions and what was answered. It keeps the download client
/// and Trackers to offer, also from one source alone. The import then goes on without asking Radarr or Sonarr
/// again, and once all of it is in, no restart runs it again.
#[tokio::test]
async fn a_restart_keeps_what_an_import_waits_for() {
    let films = [HEAT, RONIN, ("Up (2009) copy", 8), ("Coco (2017) copy", 9)];
    let shows = [("Andor", 10), ("Severance", 11)];
    let mut world = World::new(&films, &shows).await;
    world.put("movies/films", &[HEAT, RONIN]);
    let waits = world.import().await;
    let folders = |state: &Value| -> Vec<Value> {
        let unseen = state["unseen"].as_array().unwrap().iter();
        unseen.map(|one| one["folder"].clone()).collect()
    };
    assert_eq!(
        folders(&waits),
        ["/data/copies", "/data/movies", "/data/tv"]
    );
    let offers = json!({
        "client": {"kind": "qbittorrent", "url": "http://qbittorrent:8080", "username": "someone", "from": ["radarr"]},
        "prowlarr": null,
        "trackers": [{"name": "Quay", "url": "https://quay.example", "path": "api",
            "has_key": true, "here": false, "from": ["radarr"]}],
        "direct": [],
        "left_out": [{"name": "Harbor", "left_out": "kind", "from": ["radarr"]}],
    });
    assert_eq!(waits["offers"], offers);
    let state = world.restart().await;
    assert_eq!(state["offers"], offers);
    assert_eq!(state["unseen"], waits["unseen"], "suggestions too");
    assert_eq!(
        (&state["counts"]["films"], &state["counts"]["shows"]),
        (&json!(4), &json!(2))
    );

    let movies = world.at("movies/films");
    let confirm = json!({"folders": [
        {"source": "radarr", "folder": "/data/movies", "path": movies},
        {"source": "sonarr", "folder": "/data/tv", "path": null},
    ]});
    let state = world.settled("import_rescan", confirm).await;
    assert_eq!(folders(&state), ["/data/copies"], "two answered");
    let state = world.restart().await;
    assert_eq!(
        (folders(&state), world.titles().await),
        (vec![json!("/data/copies")], 0)
    );

    let aside = json!({"folders": [{"source": "radarr", "folder": "/data/copies", "path": null}]});
    let state = world.settled("import_rescan", aside).await;
    let adopted = |state: &Value| state["counts"]["files_adopted"].clone();
    assert_eq!(
        (adopted(&state), world.titles().await),
        (json!(2), 4),
        "{state}"
    );
    let state = world.restart().await;
    assert_eq!(state["started_at"], Value::Null, "it is over: {state}");
}

/// Stopped after its last answer, an import goes on by itself. One that takes the place of
/// another leaves nothing of it.
#[tokio::test]
async fn a_restart_finishes_an_import_whose_folders_are_answered() {
    let mut world = World::new(&[HEAT, RONIN], &[]).await;
    let waits = world.import().await;
    assert_eq!(world.suggested(&waits), None);
    // The folder is there at the next start: with nothing unseen left, the import goes on.
    world
        .run_sql(
            "INSERT INTO import_root_folder VALUES ('radarr', '/data/movies', 'more');
             INSERT INTO import_unseen_folder VALUES ('radarr', '/data/movies', '');",
        )
        .await;
    world.put("more", &[HEAT, RONIN]);
    let state = world.restart().await;
    assert_eq!(
        (&state["unseen"], &state["counts"]["files_adopted"]),
        (&json!([]), &json!(2)),
        "{state}"
    );

    let mut world = World::new(&[HEAT, RONIN], &[]).await;
    world.import().await;
    let mut gone = world.input();
    gone["radarr_url"] = json!("http://127.0.0.1:9");
    let state = world.settled("import_run", gone).await;
    assert!(state["error"].is_object(), "{state}");
    let state = world.restart().await;
    assert_eq!(state["started_at"], Value::Null, "{state}");
}

/// With no Media path yet, setup's import brings in the Titles alone and lists the root folders.
/// Once there is one it goes on from what it read, also after a restart with Radarr and Sonarr gone.
#[tokio::test]
async fn with_no_media_path_titles_come_first_and_their_files_once_there_is_one() {
    for restarted in [false, true] {
        let mut world = World::new(&[HEAT, RONIN], &[("Andor", 8)]).await;
        world.put("movies", &[HEAT, RONIN]);
        write(&world.at("tv/Andor/Season 1/S01E01.mkv"), 8);
        let saved = world.libraries.send_replace(Arc::default());
        let wants = async |world: &World| {
            let count = |c: &mut rusqlite::Connection| {
                Ok(c.query_row("SELECT count(*) FROM want", [], |row| row.get::<_, u32>(0))?)
            };
            world.store.call(count).await.unwrap()
        };

        let mut state = world.import().await;
        assert_eq!(state["counts"]["titles_added"], 3, "{state}");
        if restarted {
            state = world.restart().await;
        }
        assert_eq!((world.titles().await, wants(&world).await), (3, 0));
        let folders = |state: &Value| {
            let of = |source: &str| state["found"][source]["root_folders"][0].clone();
            (of("radarr")["path"].clone(), of("sonarr")["titles"].clone())
        };
        assert_eq!(folders(&state), (json!("/data/movies"), json!(1)));
        assert_eq!(state["unseen"], json!([]), "nothing to look in yet");
        let error = world.call("import_run", json!({})).await.unwrap_err();
        assert_eq!(error.kind, ErrorKind::Conflict, "still no media path");

        world.libraries.send_replace(saved);
        let confirmed = json!({
            "radarr_root_folders": {"/data/movies": "movies"},
            "sonarr_root_folders": {"/data/tv": "tv"},
        });
        let state = world.settled("import_run", confirmed).await;
        assert_eq!(state["counts"]["files_adopted"], 3, "{state}");
        assert_eq!(state["waits_for_path"], json!(false));
        assert_eq!((world.titles().await, wants(&world).await), (3, 3));
    }
}

/// A Profile deleted or renamed while an import waits is on no Title it brings in.
#[tokio::test]
async fn an_import_puts_no_title_on_a_profile_that_is_gone() {
    let world = World::new(&[HEAT, RONIN], &[("Andor", 8)]).await;
    let saved = world.libraries.send_replace(Arc::default());
    world.import().await;
    let mut shipped = shipped_profiles().into_values();
    let mine = BTreeMap::from([(ProfileId::new("mine"), shipped.next().unwrap())]);
    world.profiles.send_replace(Arc::new(mine));
    world.libraries.send_replace(saved);
    world.put("movies", &[HEAT, RONIN]);
    let confirmed = json!({
        "radarr_root_folders": {"/data/movies": "movies"},
        "sonarr_root_folders": {"/data/tv": "tv"},
    });
    world.settled("import_run", confirmed).await;
    assert_eq!(world.titles().await, 3);
    let profiles = |c: &mut rusqlite::Connection| {
        let mut read =
            c.prepare("SELECT DISTINCT json_extract(body, '$.profile_id') FROM title")?;
        let rows = read.query_map([], |row| row.get::<_, String>(0))?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    };
    assert_eq!(world.store.call(profiles).await.unwrap(), ["mine"]);
}

/// Sonarr connected after Radarr's part was read and waits: both come in, and each one's Tag
/// rules are offered.
#[tokio::test]
async fn an_app_connected_later_leaves_what_waits_of_the_other() {
    let mut world = World::new(&[HEAT, RONIN], &[("Andor", 8)]).await;
    world.put("movies", &[HEAT, RONIN]);
    write(&world.at("tv/Andor/Season 1/S01E01.mkv"), 8);
    let saved = world.libraries.send_replace(Arc::default());
    let only = |source: &str| {
        let mut input = world.input();
        (input.as_object_mut().unwrap()).retain(|key, _| key.starts_with(source));
        input
    };
    let (radarr, sonarr) = (only("radarr"), only("sonarr"));
    world.settled("import_run", radarr).await;
    let state = world.settled("import_run", sonarr).await;
    assert_eq!(
        (&state["counts"]["films"], &state["counts"]["shows"]),
        (&json!(2), &json!(1))
    );
    let state = world.restart().await;
    for source in ["radarr", "sonarr"] {
        let rule = &state["found"][source]["automations"][0]["automation"]["name"];
        assert_eq!(rule, source, "{state}");
    }
    world.libraries.send_replace(saved);
    let confirmed = json!({
        "radarr_root_folders": {"/data/movies": "movies"},
        "sonarr_root_folders": {"/data/tv": "tv"},
    });
    let state = world.settled("import_run", confirmed).await;
    assert_eq!(state["counts"]["files_adopted"], 3, "{state}");
}

/// Setup left with a folder unseen: the import goes on at the next start, as none waits after
/// setup, and skips only what is in that folder.
#[tokio::test]
async fn an_import_that_waits_comes_in_once_setup_has_ended() {
    let mut world = World::new(&[HEAT, RONIN], &[("Andor", 8)]).await;
    world.put("movies", &[HEAT, RONIN]);
    let waits = world.import().await;
    assert_ne!(waits["unseen"], json!([]), "{waits}");
    world
        .run_sql("INSERT INTO onboarding_skipped (id) VALUES (1)")
        .await;
    let state = world.restart().await;
    assert_eq!(state["unseen"], json!([]), "{state}");
    let skipped = &state["counts"]["skipped_by"];
    assert_eq!(skipped, &json!({"files_elsewhere": 2}));
    assert_eq!(world.titles().await, 1, "Andor");
}

/// Setup ended with no Media path: what the import read comes in as soon as one is saved.
#[tokio::test]
async fn an_import_that_waits_comes_in_once_a_media_path_is_added_after_setup() {
    let world = World::new(&[HEAT, RONIN], &[]).await;
    world.put("movies", &[HEAT, RONIN]);
    let saved = world.libraries.send_replace(Arc::default());
    world.importer.resume().await.unwrap();
    world.import().await;
    world
        .run_sql("INSERT INTO onboarding_skipped (id) VALUES (1)")
        .await;
    let mut nudges = world.bus.subscribe_nudges();
    world.libraries.send_replace(saved);
    let ended =
        async { while nudges.recv().await.unwrap() != (Nudge::Import { running: false }) {} };
    (tokio::time::timeout(std::time::Duration::from_secs(10), ended).await).unwrap();
    let state = world.call("import_get", json!({})).await.unwrap();
    assert_eq!(state["waits_for_path"], false, "{state}");
    assert_eq!(world.titles().await, 2);
}

/// The step shows what was connected after the import too, and after a restart: the counts, and
/// each quality profile with the Profile a person gave it since.
#[tokio::test]
async fn what_setup_read_is_shown_again_once_it_is_in() {
    let mut world = World::new(&[HEAT, RONIN], &[("Andor", 8)]).await;
    world.put("movies", &[HEAT, RONIN]);
    write(&world.at("tv/Andor/Season 1/S01E01.mkv"), 8);
    let read = world.import().await["found"].clone();
    assert_eq!(
        (&read["radarr"]["titles"], &read["sonarr"]["titles"]),
        (&json!(2), &json!(1))
    );
    let picked = json!({"keep_only": true, "radarr_profiles": {"Ultra-HD": "any"}});
    world.call("import_run", picked).await.unwrap();

    let state = world.restart().await;
    assert_eq!(state["found"]["radarr"]["files"], read["radarr"]["files"]);
    assert_eq!(
        state["found"]["radarr"]["profiles"][0]["profile_id"],
        json!("any")
    );
    assert_eq!(state["found"]["sonarr"], read["sonarr"]);
}

/// A Check reads the lists alone, never a show's episodes, so a large Sonarr answers at once.
#[tokio::test]
async fn a_check_counts_from_the_lists_alone() {
    let world = World::new(&[HEAT], &[("Andor", 8), ("Severance", 9)]).await;
    let found = world.call("import_check", world.input()).await.unwrap();
    let counts = |source: &str| {
        let of = &found[source];
        ["titles", "files", "wanted", "locked"].map(|key| of[key].as_u64().unwrap())
    };
    assert_eq!(counts("radarr"), [1, 1, 1, 0]);
    assert_eq!(counts("sonarr"), [2, 3, 2, 0]);
    assert_eq!(
        world
            .read_episodes
            .load(std::sync::atomic::Ordering::Relaxed),
        0
    );
}
