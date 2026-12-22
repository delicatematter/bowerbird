//! Creating a Title never duplicates an external id, even when the calls that would make
//! them run at once (#570); for a refresh see `held_ids.rs`. Each finds its Title and inserts one
//! in a single call on the store's one connection, so no other call runs between the find and
//! the insert.
#![allow(clippy::unwrap_used, reason = "tests")]

use crate::common;

use bowerbird_compare::import::{FoundFile, Mapped, SourceItem, Upgrades, import_item};
use bowerbird_core::id::{MediaPathId, ProfileId, UserId};
use bowerbird_core::{CallContext, Caller, ExternalIds, Kind, LibraryPath, Registry};
use common::World;
use futures::future::join_all;
use serde_json::{Value, json};

/// Each film's TMDB id and name; made up.
const FILMS: [(u64, &str); 6] = [
    (900_701, "Glass Harbor"),
    (900_702, "Ember Road"),
    (900_703, "The Quiet Lantern"),
    (900_704, "North of Salt"),
    (900_705, "Paper Comet"),
    (900_706, "A Field of Clocks"),
];

async fn want_add(registry: &Registry, tmdb: u64, name: &str) -> Value {
    let caller = Caller::User(UserId::generate());
    let input = json!({
        "kind": "film", "name": name, "year": 2019,
        "ids": {"tmdb_id": tmdb}, "profile_id": "hd",
    });
    registry
        .call(CallContext { caller }, "want_add", input)
        .await
        .unwrap()
}

/// Titles and Wants per TMDB id.
async fn counts(world: &World) -> Vec<(i64, u32, u32)> {
    world
        .store
        .call(|c| {
            let mut statement = c.prepare(
                "SELECT json_extract(t.body, '$.ids.tmdb_id'), count(DISTINCT t.id),
                     count(w.id)
                 FROM title t LEFT JOIN want w ON json_extract(w.body, '$.title_id') = t.id
                 GROUP BY 1 ORDER BY 1",
            )?;
            let rows =
                statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        })
        .await
        .unwrap()
}

fn one_each(wants: u32) -> Vec<(i64, u32, u32)> {
    FILMS
        .iter()
        .map(|&(tmdb, _)| (i64::try_from(tmdb).unwrap(), 1, wants))
        .collect()
}

fn profiles() -> bowerbird_rules::Profiles {
    common::profiles(json!({"hd": {"levels": [{"resolution": "1080p"}]}}))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_want_adds_at_once_make_one_title_and_one_want() {
    let world = World::new();
    let registry = world.registry(&profiles());
    let calls = FILMS
        .iter()
        .flat_map(|&(tmdb, name)| [(tmdb, name), (tmdb, name)])
        .map(|(tmdb, name)| want_add(&registry, tmdb, name));
    let answers = join_all(calls).await;

    assert_eq!(counts(&world).await, one_each(1));
    for pair in answers.chunks(2) {
        assert_eq!(pair[0]["id"], pair[1]["id"], "the one Want: {pair:?}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_want_add_racing_a_scan_that_adopts_the_film_makes_one_title() {
    let world = World::new();
    for (tmdb, name) in FILMS {
        let folder = world
            .path("films")
            .join(format!("{name} (2019) [tmdbid-{tmdb}]"));
        std::fs::create_dir_all(&folder).unwrap();
        let file = format!("{name} (2019) [Bluray-1080p].mkv");
        std::fs::write(folder.join(file), b"video").unwrap();
    }
    let engine = world.engine(world.settings(), world.plugins());
    let registry = world.registry_with(&profiles(), &engine);
    let adds = join_all(FILMS.map(|(tmdb, name)| want_add(&registry, tmdb, name)));
    let (_, scanned) = tokio::join!(adds, engine.scan_library());

    let scanned = scanned.unwrap().unwrap();
    assert_eq!(scanned.media_paths[&MediaPathId::new("films")].adopted, 6);
    assert_eq!(counts(&world).await, one_each(1));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_import_racing_a_want_add_makes_one_title() {
    let world = World::new();
    let registry = world.registry(&profiles());
    let raced = FILMS.iter().enumerate().map(|(at, &(tmdb, name))| {
        let path = format!("{name} (2019)/{name}.2019.1080p.BluRay-GROUP.mkv");
        let on_disk = world.path("films").join(&path);
        std::fs::create_dir_all(on_disk.parent().unwrap()).unwrap();
        std::fs::write(&on_disk, b"video").unwrap();
        let item = radarr_item(tmdb, name);
        let found = vec![FoundFile {
            media_path_id: MediaPathId::new("films"),
            path: LibraryPath::new(path),
            bytes: 5,
            episodes: Vec::new(),
        }];
        let import = world.store.call(move |connection| {
            let transaction = connection.transaction()?;
            let brought = import_item(
                &transaction,
                &item,
                &found,
                &[],
                Mapped {
                    profile_id: &ProfileId::new("hd"),
                    upgrades: Upgrades::On,
                },
                Some("local"),
            )?;
            transaction.commit()?;
            Ok(brought)
        });
        let add = want_add(&registry, tmdb, name);
        // Joined, the import's store call lands before the add's find-and-insert call, so half
        // run the add alone first to cover the other order.
        async move {
            if at % 2 == 0 {
                tokio::join!(add, import).1
            } else {
                add.await;
                import.await
            }
        }
    });

    for brought in join_all(raced).await {
        brought.unwrap();
    }
    assert_eq!(counts(&world).await, one_each(1));
}

/// As Radarr lists a film it holds and monitors.
fn radarr_item(tmdb: u64, name: &str) -> SourceItem {
    SourceItem {
        kind: Kind::Film,
        name: name.into(),
        year: Some(2019),
        ids: ExternalIds {
            tmdb_id: Some(tmdb),
            ..ExternalIds::default()
        },
        monitored: true,
        show: None,
        files: Vec::new(),
        tags: Vec::new(),
        root_folder: None,
        media_path_id: None,
        quality_profile: None,
    }
}
