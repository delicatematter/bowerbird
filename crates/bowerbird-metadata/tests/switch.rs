//! Another source's answer for the same ids keeps the one Title.
#![allow(clippy::unwrap_used, reason = "test helpers; a failure should be loud")]

use bowerbird_core::fake::FakeMetadataSource;
use bowerbird_core::id::{MediaFileId, PartId, ProfileId, TitleId};
use bowerbird_core::plugin::TitleMetadata;
use bowerbird_core::store::Store;
use bowerbird_core::{EventBus, ExternalIds, Kind, Part, Scope};
use bowerbird_titles::want::{self, NewWant};

struct World {
    store: Store,
    bus: EventBus,
}

async fn hold(store: &Store, part_id: &PartId) {
    let part_id = part_id.clone();
    store
        .call(move |connection| {
            connection.execute(
                "INSERT INTO media_file (id, part_id, media_path_id, path, body)
                 VALUES (?1, ?2, 'shows', 'Arrow Lake/film.mkv', '{}')",
                (MediaFileId::generate(), &part_id),
            )?;
            Ok(())
        })
        .await
        .unwrap();
}

async fn parts(store: &Store, title_id: &TitleId) -> Vec<Part> {
    let id = title_id.clone();
    store.call(move |c| want::parts(c, &id)).await.unwrap()
}

/// BEHAVIORS.md 6.5 for a film: another source's answer for the same ids keeps the one
/// Title, its Want and its file's Part.
#[tokio::test]
async fn switching_a_film_between_sources_keeps_its_title_and_file() {
    let dir = tempfile::tempdir().unwrap();
    let world = World {
        store: bowerbird_titles::testing::store(&dir),
        bus: EventBus::default(),
    };
    let film = |name: &str| TitleMetadata {
        kind: Kind::Film,
        status: None,
        name: name.into(),
        year: Some(2019),
        ids: ExternalIds {
            tmdb_id: Some(900_201),
            imdb_id: Some("tt9002010".into()),
            ..ExternalIds::default()
        },
        parts: vec![bowerbird_core::plugin::PartMetadata::default()],
        poster: None,
        aliases: Vec::new(),
        original_name: None,
        overview: None,
        facts: Default::default(),
        orders: Vec::new(),
        tmdb_parts: Vec::new(),
        language_names: Vec::new(),
    };
    let (bus, metadata) = (world.bus.clone(), film("Arrow Lake"));
    let wanted = world
        .store
        .call(move |connection| {
            let want = want::add(
                connection,
                &bus,
                NewWant {
                    kind: Kind::Film,
                    name: "Arrow Lake".into(),
                    year: Some(2019),
                    ids: metadata.ids.clone(),
                    scope: Scope::default(),
                    profile_id: ProfileId::new("any"),
                },
                "local",
            )?;
            want::match_title(
                connection,
                &bus,
                &want.id,
                &metadata,
                None,
                "2026-12-12",
                bowerbird_core::date::now_seconds(),
                &want::adopts_nothing(),
                None,
            )
        })
        .await
        .unwrap();
    let title_id = wanted.title.id.clone();
    let held = parts(&world.store, &title_id).await[0].id.clone();
    hold(&world.store, &held).await;

    let other = FakeMetadataSource {
        titles: vec![film("The Arrow Lake")],
    };
    bowerbird_metadata::refresh(&other, &world.store, &world.bus, title_id.clone())
        .await
        .unwrap();
    let after = parts(&world.store, &title_id).await;
    assert_eq!(after.len(), 1);
    assert_eq!(after[0].id, held, "the file stays on its part");
    let titles = world
        .store
        .call(|c| Ok(want::known_titles(c)?.len()))
        .await
        .unwrap();
    assert_eq!(titles, 1, "one Arrow Lake");
    let want_id = wanted.id.clone();
    let still = world.store.call(move |c| want::get(c, &want_id));
    let still = still.await.unwrap();
    assert_eq!(still.title.id, title_id, "the want keeps its title");
    assert_eq!(still.title.name, "The Arrow Lake");
}
