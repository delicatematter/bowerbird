//! Titles a Library scan adopted get their metadata from the worker, as a Want's would.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use bowerbird_core::fake::{FakeContainerReader, FakeMatcher, FakeMetadataSource, FakePlacer};
use bowerbird_core::id::{LibraryId, MediaFileId, ProfileId, RootId, TitleId};
use bowerbird_core::plugin::{
    MetadataSource, PartMetadata, ReleaseDates, TitleFacts, TitleMetadata,
};
use bowerbird_core::{
    CallContext, Caller, EventBus, ExternalIds, Kind, Library, Registry, Root, Scope, Storage, Tag,
    Title,
};
use bowerbird_engine::{
    DownloadSettings, Engine, EngineSettings, IndexerSettings, Indexers, Plugins,
};
use bowerbird_library::PlacementScript;
use bowerbird_rules::Profiles;
use bowerbird_script::ScriptHost;
use bowerbird_store::want::{self, NewWant};
use bowerbird_store::{Store, StoreSettings, WantSettings};
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::sync::watch;

fn film(name: &str, year: u16, tmdb_id: u64, imdb_id: &str) -> TitleMetadata {
    TitleMetadata {
        kind: Kind::Film,
        status: None,
        name: name.into(),
        year: Some(year),
        ids: ExternalIds {
            tmdb_id: Some(tmdb_id),
            imdb_id: Some(imdb_id.into()),
            ..ExternalIds::default()
        },
        parts: vec![PartMetadata {
            running_minutes: None,
            release_dates: ReleaseDates {
                cinema: Some(format!("{year}-06-01")),
                ..ReleaseDates::default()
            },
            ..PartMetadata::default()
        }],
        poster: Some(format!("https://image.example/{tmdb_id}.jpg")),
        aliases: Vec::new(),
        original_name: None,
        overview: None,
        facts: TitleFacts {
            genres: vec!["Science Fiction".into()],
            ..TitleFacts::default()
        },
    }
}

/// Two films called Dune years apart; two called Halloween the same year; Die Hard, which
/// an IMDb id finds whatever the file is called.
fn catalogue() -> Arc<dyn MetadataSource> {
    Arc::new(FakeMetadataSource {
        titles: vec![
            film("Dune", 2021, 438_631, "tt1160419"),
            film("Dune", 1984, 841, "tt0087182"),
            film("Halloween", 2007, 2082, "tt0373883"),
            film("Halloween", 2007, 900_001, "tt9000001"),
            film("Die Hard", 1988, 562, "tt0095016"),
        ],
    })
}

fn placement(path: PathBuf) -> PlacementScript {
    let library = Library {
        roots: BTreeMap::from([(
            RootId::new("films"),
            Root {
                path,
                storage: Storage::default(),
            },
        )]),
        default_root: RootId::new("films"),
        placement_script: String::new(),
        naming: Default::default(),
        max_gone_percent: 10,
        scan_interval_hours: 6.0,
        auto_import: true,
        adopted_profile: None,
        adopted_follow: false,
    };
    let items = BTreeMap::from([(LibraryId::new(Library::ID), library)]);
    let scripts = Arc::new(ScriptHost::new(Default::default()));
    PlacementScript::new(&scripts, watch::channel(Arc::new(items)).1)
}

struct Harness {
    dir: TempDir,
    store: Store,
    bus: EventBus,
    settings: EngineSettings,
    catalogue: Arc<dyn MetadataSource>,
}

impl Harness {
    /// `start_spacing_seconds` apart, as many per poll as `poll_interval_seconds` allows.
    fn new(start_spacing_seconds: u64) -> Self {
        let dir = TempDir::new().unwrap();
        let store = Store::new(
            StoreSettings {
                path: dir.path().join("bowerbird.db"),
            },
            &[bowerbird_engine::MIGRATIONS, bowerbird_library::MIGRATIONS],
        );
        let settings = EngineSettings {
            start_spacing_seconds,
            workspace_dir: dir.path().join("workspaces"),
            place_unchecked: true,
            ..EngineSettings::default()
        };
        Self {
            dir,
            store,
            bus: EventBus::default(),
            settings,
            catalogue: catalogue(),
        }
    }

    /// A fresh Engine over the same store, as after a restart.
    fn engine(&self) -> Engine {
        let scripts = Arc::new(ScriptHost::new(Default::default()));
        let indexers: Arc<dyn Indexers> = Arc::new(BTreeMap::new);
        let plugins = Plugins {
            metadata_source: self.catalogue.clone(),
            indexers,
            profiles: Profiles::new(watch::channel(Arc::new(BTreeMap::new())).1, &scripts),
            download_client: None,
            processors: Vec::new(),
            matcher: Arc::new(FakeMatcher),
            container_reader: Arc::new(FakeContainerReader),
            placer: Arc::new(FakePlacer::default()),
        };
        Engine::new(
            self.settings.clone(),
            DownloadSettings::default(),
            WantSettings::default(),
            IndexerSettings::default(),
            self.store.clone(),
            self.bus.clone(),
            plugins,
            placement(self.dir.path().join("films")),
        )
    }

    fn registry(&self, engine: &Engine) -> Registry {
        let mut registry = Registry::default();
        bowerbird_engine::register(&mut registry, engine, &self.store).unwrap();
        bowerbird_metadata::register(
            &mut registry,
            &catalogue(),
            &self.store,
            &self.bus,
            &placement(self.dir.path().join("films")),
            &bowerbird_cache::Caches::new(bowerbird_cache::CacheSettings::default()),
        )
        .unwrap();
        registry
    }

    /// As a scan adopts a film: a Title by name and year, its Part, a file on disk.
    async fn adopt(&self, name: &str, year: u16, ids: ExternalIds) -> TitleId {
        let name = name.to_owned();
        self.store
            .call(move |c| {
                let (title_id, _) = want::film_title(c, &name, year, &ids)?.unwrap();
                let part_id = want::film_part(c, &title_id)?;
                c.execute(
                    "UPDATE part SET state = 'available' WHERE id = ?1",
                    [&part_id],
                )?;
                c.execute(
                    "INSERT INTO media_file (id, part_id, root_id, path, bytes, quality)
                     VALUES (?1, ?2, 'films', ?3, 4, ?4)",
                    (
                        MediaFileId::generate(),
                        &part_id,
                        format!("{name} ({year})/{name}.mkv"),
                        r#"{"source":"web_dl","resolution":"1080p","modifier":null}"#,
                    ),
                )?;
                Ok(title_id)
            })
            .await
            .unwrap()
    }

    async fn title(&self, id: &TitleId) -> Title {
        let id = id.clone();
        self.store.call(move |c| want::title(c, &id)).await.unwrap()
    }
}

async fn call(registry: &Registry, name: &str, input: Value) -> Result<Value, String> {
    let context = CallContext {
        caller: Caller::Local,
    };
    registry
        .call(context, name, input)
        .await
        .map_err(|error| format!("{error:?}"))
}

fn now() -> i64 {
    bowerbird_core::date::now_seconds()
}

#[tokio::test]
async fn one_fit_by_name_and_year_gets_its_ids_poster_and_tags() {
    let h = Harness::new(1);
    let engine = h.engine();
    let id = h.adopt("dune", 2021, ExternalIds::default()).await;
    let mut events = h.bus.subscribe();

    engine.schedule_at(now()).await;

    let title = h.title(&id).await;
    assert_eq!(title.name, "Dune");
    assert_eq!(title.ids.tmdb_id, Some(438_631), "{title:?}");
    assert_eq!(title.ids.imdb_id.as_deref(), Some("tt1160419"));
    assert!(title.poster.is_some(), "{title:?}");
    assert!(
        title.tags.contains(&Tag::new("science fiction").unwrap()),
        "{title:?}"
    );
    assert_eq!(events.recv().await.unwrap().event.name(), "title_changed");
    let part = h
        .store
        .call(move |c| want::parts(c, &id))
        .await
        .unwrap()
        .remove(0);
    assert_eq!(
        part.state.as_str(),
        "available",
        "a file on disk stays available"
    );
    assert_eq!(part.release_dates.cinema.as_deref(), Some("2021-06-01"));
    let listed = call(&h.registry(&engine), "match_attempt_list", json!({}))
        .await
        .unwrap();
    assert_eq!(listed["adopted_waiting"], 0, "{listed:#}");
}

#[tokio::test]
async fn an_id_read_from_the_file_is_looked_up_whatever_the_name() {
    let h = Harness::new(1);
    let engine = h.engine();
    let ids = ExternalIds {
        imdb_id: Some("tt0095016".into()),
        ..ExternalIds::default()
    };
    let id = h.adopt("stirb langsam", 1988, ids).await;

    engine.schedule_at(now()).await;

    let title = h.title(&id).await;
    assert_eq!(title.name, "Die Hard");
    assert_eq!(title.ids.tmdb_id, Some(562));
}

#[tokio::test]
async fn several_fits_wait_for_a_pick_and_take_one() {
    let h = Harness::new(1);
    let engine = h.engine();
    let registry = h.registry(&engine);
    let id = h.adopt("Halloween", 2007, ExternalIds::default()).await;

    engine.schedule_at(now()).await;

    let title = h.title(&id).await;
    assert!(title.needs_pick, "{title:?}");
    assert_eq!(title.ids, ExternalIds::default(), "nothing guessed");
    let listed = call(&registry, "match_attempt_list", json!({}))
        .await
        .unwrap();
    assert_eq!(
        (&listed["adopted_waiting"], &listed["adopted_needs_pick"]),
        (&json!(1), &json!(1)),
        "{listed:#}"
    );
    let attempt = &listed["items"][0];
    assert_eq!(attempt["title_id"], id.as_str());
    assert_eq!(attempt["want_id"], Value::Null);
    assert_eq!(attempt["reason"], "2 results have this name and year");
    assert_eq!(attempt["candidates"].as_array().map(Vec::len), Some(2));
    assert!(attempt["file"]["path"].is_string(), "{attempt:#}");
    let picks = call(&registry, "match_attempt_list", json!({"needs_pick": true}))
        .await
        .unwrap();
    assert_eq!(picks["total"], 1, "{picks:#}");
    let not_found = call(&registry, "match_attempt_list", json!({"not_found": true}))
        .await
        .unwrap();
    assert_eq!(not_found["total"], 0, "a pick is not a miss: {not_found:#}");

    // Asking again only asks the same question: no second try, even a day later.
    engine.schedule_at(now() + 86_400).await;
    let listed = call(&registry, "match_attempt_list", json!({}))
        .await
        .unwrap();
    assert_eq!(listed["items"][0]["attempts"], 1, "{listed:#}");

    let unpicked = call(&registry, "title_refresh", json!({"title_id": id})).await;
    assert!(unpicked.unwrap_err().contains("Conflict"));
    let picked = json!({"title_id": id, "tmdb_id": 2082});
    call(&registry, "title_refresh", picked).await.unwrap();
    let title = h.title(&id).await;
    assert_eq!((title.ids.tmdb_id, title.needs_pick), (Some(2082), false));
    let listed = call(&registry, "match_attempt_list", json!({}))
        .await
        .unwrap();
    assert_eq!(listed["items"], json!([]), "{listed:#}");
}

/// #265: title_refresh, before the worker gets to it, records the attempt with the mark, so
/// the On disk page has the candidates to pick from.
#[tokio::test]
async fn title_refresh_that_needs_a_pick_records_the_attempt() {
    let h = Harness::new(1);
    let engine = h.engine();
    let registry = h.registry(&engine);
    let id = h.adopt("Halloween", 2007, ExternalIds::default()).await;

    let unpicked = call(&registry, "title_refresh", json!({"title_id": id})).await;
    assert!(unpicked.unwrap_err().contains("Conflict"));

    assert!(h.title(&id).await.needs_pick);
    let picks = call(&registry, "match_attempt_list", json!({"needs_pick": true}))
        .await
        .unwrap();
    assert_eq!(picks["total"], 1, "{picks:#}");
    let candidates = &picks["items"][0]["candidates"];
    assert_eq!(candidates.as_array().map(Vec::len), Some(2), "{picks:#}");
}

/// The usual flow on a film the library already holds: title_search, then want_add with the
/// chosen ids. The Want is matched even though the adopted Title was waiting for a pick.
#[tokio::test]
async fn a_want_with_ids_on_a_title_waiting_for_a_pick_is_matched() {
    let h = Harness::new(1);
    let engine = h.engine();
    let id = h.adopt("Halloween", 2007, ExternalIds::default()).await;
    engine.schedule_at(now()).await;
    assert!(h.title(&id).await.needs_pick);

    let bus = h.bus.clone();
    let added = h
        .store
        .call(move |c| {
            want::add(
                c,
                &bus,
                NewWant {
                    kind: Kind::Film,
                    name: "Halloween".into(),
                    year: Some(2007),
                    ids: ExternalIds {
                        tmdb_id: Some(2082),
                        ..ExternalIds::default()
                    },
                    scope: Scope::default(),
                    profile_id: ProfileId::new("hd"),
                },
            )
        })
        .await
        .unwrap();
    assert_eq!(added.title.id, id, "the adopted Title is reused");

    engine.schedule_at(now() + 1).await;

    let title = h.title(&id).await;
    assert!(title.poster.is_some(), "matched: {title:?}");
    assert_eq!((title.ids.tmdb_id, title.needs_pick), (Some(2082), false));
    // Matched, and its one Part is already on disk.
    let gone = h.store.call(move |c| want::get(c, &added.id)).await;
    assert!(gone.is_err(), "fulfilled: {gone:?}");
}

#[tokio::test]
async fn no_fit_leaves_it_as_it_is_with_the_reason() {
    let h = Harness::new(1);
    let engine = h.engine();
    let registry = h.registry(&engine);
    let id = h.adopt("Home Video", 2019, ExternalIds::default()).await;
    let before = h.title(&id).await;
    let at = now();

    engine.schedule_at(at).await;
    // Not due again until the match backoff has passed.
    engine.schedule_at(at + 1).await;

    assert_eq!(h.title(&id).await, before);
    let listed = call(&registry, "match_attempt_list", json!({}))
        .await
        .unwrap();
    let attempt = &listed["items"][0];
    assert_eq!(attempt["reason"], "the metadata source found nothing");
    assert_eq!(attempt["attempts"], 1, "{listed:#}");
    assert_eq!(attempt["not_found"], true, "{listed:#}");
    assert_eq!(listed["adopted_waiting"], 1);
    let not_found = json!({"not_found": true, "title_id": id});
    let not_found = call(&registry, "match_attempt_list", not_found)
        .await
        .unwrap();
    assert_eq!(not_found["total"], 1, "{not_found:#}");
    let picks = call(&registry, "match_attempt_list", json!({"needs_pick": true}))
        .await
        .unwrap();
    assert_eq!(picks["total"], 0, "{picks:#}");

    // #345: its only file gone, nobody is asked what it is; file_gone asks the rest.
    let gone_id = id.clone();
    h.store
        .call(move |c| {
            Ok(c.execute(
                "UPDATE media_file SET gone_at = '2026-12-12T00:00:00Z' WHERE part_id IN
                     (SELECT id FROM part WHERE title_id = ?1)",
                [&gone_id],
            )?)
        })
        .await
        .unwrap();
    let not_found = call(&registry, "match_attempt_list", json!({"not_found": true}))
        .await
        .unwrap();
    assert_eq!(not_found["total"], 0, "{not_found:#}");
}

/// #255: a library of a thousand films fills in within minutes on the default budget, oldest
/// first, never faster than it, and a Want added meanwhile is matched at its own pace.
#[tokio::test]
async fn a_large_library_fills_in_within_minutes_and_wants_still_go_first() {
    let mut h = Harness::new(60);
    let mut titles = vec![film("Dune", 2021, 438_631, "tt1160419")];
    for n in 0..650 {
        let name = format!("Film {n}");
        titles.push(film(
            &name,
            2000,
            1_000_000 + n,
            &format!("tt{}", 9_000_000 + n),
        ));
    }
    h.catalogue = Arc::new(FakeMetadataSource { titles });
    let mut ids = Vec::new();
    for n in 0..650 {
        ids.push(
            h.adopt(&format!("Film {n}"), 2000, ExternalIds::default())
                .await,
        );
    }
    let waiting = || async {
        let progress = h.store.call(|c| want::adopted_progress(c)).await.unwrap();
        progress.waiting
    };
    let engine = h.engine();
    let at = now();

    let mut want = None;
    let mut done = None;
    for second in 0..=20 * 60 {
        engine.schedule_at(at + second).await;
        if second == 60 {
            assert!(waiting().await > 500, "a burst, then the budget's pace");
            want = Some(h.want_dune().await);
        }
        if second == 60 + 70 {
            let want = want.clone().unwrap();
            let matched = h.store.call(move |c| want::get(c, &want)).await;
            assert!(matched.unwrap().matched, "the Want was not starved");
        }
        if second % 30 == 0 && waiting().await == 0 {
            done = Some(second);
            break;
        }
    }
    let done = done.expect("all matched within twenty minutes");
    // Two calls each (a search, then the film) at 100 a minute, after a burst of 10.
    assert!((12 * 60..=14 * 60).contains(&done), "matched at {done} s");
    let first = h.title(&ids[0]).await;
    assert_eq!(first.ids.tmdb_id, Some(1_000_000), "{first:?}");
}

impl Harness {
    async fn want_dune(&self) -> bowerbird_core::id::WantId {
        let bus = self.bus.clone();
        let added = self
            .store
            .call(move |c| {
                let new = NewWant {
                    kind: Kind::Film,
                    name: "Dune".into(),
                    year: Some(2021),
                    ids: ExternalIds::default(),
                    scope: Scope::default(),
                    profile_id: ProfileId::new("hd"),
                };
                want::add(c, &bus, new)
            })
            .await
            .unwrap();
        added.id
    }
}
