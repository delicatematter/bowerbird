//! One film Want end to end over the real crates: TMDB and Torznab replayed from recorded
//! responses by a local server, the built-in `1080p` Profile, the Film matcher and the
//! file Placer on disk. Only the download client is a fake.
#![allow(clippy::unwrap_used, reason = "test helpers; a failure should be loud")]

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use axum::Router;
use axum::extract::RawQuery;
use axum::routing::get;
use bowerbird_cache::{CacheSettings, Caches};
use bowerbird_core::fake::{FakeDownloadClient, FakeMetadataSource};
use bowerbird_core::id::{IndexerId, LibraryId, WantId};
use bowerbird_core::plugin::{ClientDownloadId, DownloadFile};
use bowerbird_core::{
    CallContext, Caller, Event, EventBus, FilesystemPreset, Library, PartState, Registry, Storage,
};
use bowerbird_engine::{Engine, EngineSettings, Indexers, Plugins};
use bowerbird_http::{HttpClient, HttpSettings};
use bowerbird_rules::Profiles;
use bowerbird_script::ScriptHost;
use bowerbird_store::{Store, StoreSettings};
use bowerbird_tmdb::{Tmdb, TmdbSettings};
use bowerbird_torznab::Indexer;
use serde_json::{Value, json};
use tokio::sync::watch;

fn fixture(path: &str) -> String {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    std::fs::read_to_string(root.join(path)).unwrap()
}

/// TMDB under `/3`, a Prowlarr Indexer under `/prowlarr/1`.
async fn fake_upstreams() -> String {
    let tmdb = |name: &'static str| {
        get(move || async move {
            let body = fixture(&format!("bowerbird-tmdb/tests/fixtures/{name}"));
            ([("content-type", "application/json")], body)
        })
    };
    let torznab = get(|RawQuery(query): RawQuery| async move {
        let query = query.unwrap_or_default();
        let body = if query.contains("t=caps") {
            fixture("bowerbird-torznab/fixtures/prowlarr_caps.xml")
        } else {
            assert!(
                query.contains("imdbid=1160419"),
                "Search asks by the id TMDB matched: {query}"
            );
            fixture("bowerbird/tests/fixtures/prowlarr_search_dune.xml")
        };
        ([("content-type", "application/rss+xml")], body)
    });
    let app = Router::new()
        .route("/3/search/movie", tmdb("search_movie_dune_2021.json"))
        .route("/3/movie/438631", tmdb("movie_438631.json"))
        .route("/prowlarr/1/api", torznab);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await });
    url
}

async fn call(registry: &Registry, name: &str, args: Value) -> Value {
    let context = CallContext {
        caller: Caller::Local,
    };
    registry.call(context, name, args).await.unwrap()
}

#[tokio::test]
async fn a_film_want_is_matched_decided_fetched_and_placed() {
    let dir = tempfile::tempdir().unwrap();
    let upstream = fake_upstreams().await;
    let http = HttpClient::new(&HttpSettings {
        per_host_interval_ms: 0,
        ..HttpSettings::default()
    })
    .unwrap();
    let caches = Caches::new(CacheSettings {
        dir: dir.path().join("cache"),
        ..CacheSettings::default()
    });
    let store = Store::new(
        StoreSettings {
            path: dir.path().join("bowerbird.db"),
        },
        &[bowerbird_engine::MIGRATIONS, bowerbird_library::MIGRATIONS],
    );
    let bus = EventBus::default();
    let mut events = bus.subscribe();

    let (indexer_config, indexer_receiver) = watch::channel(Arc::new(BTreeMap::new()));
    let torznab = bowerbird_torznab::Indexers::new(indexer_receiver, http.clone());
    let indexers: Arc<dyn Indexers> = Arc::new(move || torznab.indexers());
    let (_, profile_config) = watch::channel(Arc::new(BTreeMap::new()));
    let profiles = Profiles::new(
        profile_config,
        &Arc::new(ScriptHost::new(Default::default())),
    );
    let library_root = dir.path().join("films");
    let (_, libraries) = watch::channel(Arc::new(BTreeMap::from([(
        LibraryId::new("films"),
        Library {
            path: library_root.clone(),
            naming: Default::default(),
            // Hardlinks work on any test machine's temp dir.
            storage: Storage {
                filesystem: FilesystemPreset::Plain,
                placement_methods: None,
            },
        },
    )])));
    let client = Arc::new(FakeDownloadClient::default());
    let plugins = Plugins {
        // Matching goes through want_match here, not the schedule.
        metadata_source: Arc::new(FakeMetadataSource::default()),
        indexers,
        parser: Arc::new(bowerbird_parser::FilmParser),
        profiles,
        download_client: Some(client.clone()),
        processors: Vec::new(),
        matcher: Arc::new(bowerbird_library::FilmMatcher),
        placer: Arc::new(bowerbird_placer::FilePlacer),
    };
    let engine = |shadow: bool| {
        let settings = EngineSettings {
            shadow,
            workspace_dir: dir.path().join("workspaces"),
            ..EngineSettings::default()
        };
        Engine::new(
            settings,
            store.clone(),
            bus.clone(),
            plugins.clone(),
            libraries.clone(),
        )
    };
    let shadow = engine(true);

    let mut registry = Registry::default();
    bowerbird_store::register(&mut registry, &store, &bus, &plugins.profiles, &libraries).unwrap();
    let key_file = dir.path().join("tmdb_key");
    std::fs::write(&key_file, "k3y\n").unwrap();
    let tmdb = Tmdb::new(
        TmdbSettings {
            api_key: Some(serde_json::from_value(json!({"file": key_file})).unwrap()),
            url: format!("{upstream}/3"),
            ..TmdbSettings::default()
        },
        http,
        &caches,
    )
    .unwrap();
    bowerbird_tmdb::register(&mut registry, &tmdb, &store, &bus).unwrap();
    bowerbird_engine::register(&mut registry, &shadow, &store).unwrap();

    // Match: TMDB fills in the Title and its one Part, out since 2021.
    let add = json!({"kind": "film", "name": "dune", "year": 2021,
                     "profile_id": "1080p", "library_id": "films"});
    let want = call(&registry, "want_add", add).await;
    let want_id: WantId = serde_json::from_value(want["id"].clone()).unwrap();
    let matched = call(&registry, "want_match", json!({"want_id": want_id})).await;
    assert_eq!(matched["parts"][0]["state"], "missing", "{matched}");

    // An Indexer applied after the engine started is used by the next Search.
    indexer_config.send_replace(Arc::new(BTreeMap::from([(
        IndexerId::new("prowlarr"),
        serde_json::from_value::<Indexer>(json!({"url": format!("{upstream}/prowlarr/1/")}))
            .unwrap(),
    )])));

    // Shadow mode: Search and Decide, nothing grabbed.
    let started = call(&registry, "want_search", json!({"want_id": want_id})).await;
    shadow.tick().await.unwrap();
    let job = call(
        &registry,
        "job_get",
        json!({"job_id": started["jobs"][0]["id"]}),
    )
    .await;
    assert_eq!(job["job"]["state"], "shadowed", "{job}");
    assert!(client.added().is_empty(), "shadow mode grabbed");
    let steps = job["steps"].as_array().unwrap();
    let step = |name: &str| {
        let found = steps.iter().find(|s| s["release_name"] == name);
        found.unwrap_or_else(|| panic!("no step for {name}: {steps:#?}"))
    };
    assert_eq!(steps[0]["step"], "indexer prowlarr");
    assert_eq!(steps[0]["reason"], "4 Releases");
    assert_eq!(
        step("Dune.2021.CAM.x264-NOGRP")["outcome"],
        "rejected",
        "a cam"
    );
    assert_eq!(
        step("Dune.2021.2160p.UHD.BluRay.REMUX.HDR.HEVC.Atmos-GROUP")["outcome"],
        "rejected",
        "not 1080p"
    );
    let choose = steps.last().unwrap();
    assert_eq!(choose["step"], "choose");
    assert_eq!(
        choose["release_name"], "Dune.2021.1080p.BluRay.x264-GROUP",
        "BluRay outscores WEB-DL"
    );

    // Live: the same Want fetched, then placed by the Library's naming scheme.
    let live = engine(false);
    let jobs = live.search(want_id).await.unwrap();
    assert_eq!(jobs.len(), 1);
    live.tick().await.unwrap();
    let added = client.added();
    assert_eq!(added.len(), 1);
    assert_eq!(added[0].name, "Dune.2021.1080p.BluRay.x264-GROUP");

    let download = dir
        .path()
        .join("downloads/Dune.2021.1080p.BluRay.x264-GROUP");
    std::fs::create_dir_all(&download).unwrap();
    let film = download.join("dune.2021.1080p.bluray.x264-group.mkv");
    std::fs::write(&film, vec![0u8; 4096]).unwrap();
    let sample = download.join("sample.mkv");
    std::fs::write(&sample, vec![0u8; 16]).unwrap();
    client.complete(
        &ClientDownloadId::new("fake-1"),
        vec![
            DownloadFile {
                path: sample,
                bytes: 16,
            },
            DownloadFile {
                path: film,
                bytes: 4096,
            },
        ],
    );
    live.tick().await.unwrap();

    let placed = "Dune (2021)/Dune (2021) [Bluray-1080p].mkv";
    let on_disk = std::fs::metadata(library_root.join(placed)).unwrap();
    assert_eq!(on_disk.len(), 4096);
    let recorded: (String, i64, String) = store
        .call(|c| {
            Ok(c.query_row(
                "SELECT path, bytes, (SELECT state FROM part WHERE id = part_id) FROM media_file",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )?)
        })
        .await
        .unwrap();
    assert_eq!(recorded, (placed.to_owned(), 4096, "available".to_owned()));

    let mut published = Vec::new();
    while let Ok(logged) = events.try_recv() {
        published.push(logged.event);
    }
    assert!(
        matches!(published.first(), Some(Event::WantAdded { .. })),
        "{published:?}"
    );
    assert!(
        published
            .iter()
            .any(|e| matches!(e, Event::WantMatched { .. })),
        "{published:?}"
    );
    assert!(
        matches!(
            published.last(),
            Some(Event::PartAvailable { part, .. }) if part.state == PartState::Available
        ),
        "{published:?}"
    );
}
