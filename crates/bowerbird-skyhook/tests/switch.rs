//! Switching shows from TMDB to Skyhook and back keeps one Friends: the same Title and
//! Want, the held files on their Parts, and a Warning for any held episode the new
//! source does not list.
#![allow(clippy::unwrap_used, reason = "test helpers; a failure should be loud")]

use bowerbird_cache::Caches;
use bowerbird_core::fake::FakeMetadataSource;
use bowerbird_core::id::{MediaFileId, PartId, ProfileId, TitleId};
use bowerbird_core::plugin::{MetadataSource, TitleMetadata};
use bowerbird_core::{
    EventBus, ExternalIds, Kind, Part, Scope, Selection, WarningAnswer, WarningKind,
};
use bowerbird_http::HttpClient;
use bowerbird_skyhook::{Skyhook, SkyhookSettings};
use bowerbird_store::Store;
use bowerbird_wants::want::{self, NewWant};
use bowerbird_wants::warning;

struct World {
    skyhook: Skyhook,
    store: Store,
    bus: EventBus,
    _dir: tempfile::TempDir,
}

async fn world() -> World {
    let dir = tempfile::tempdir().unwrap();
    let caches = Caches::new(dir.path().join("cache"));
    let http = HttpClient::new().unwrap();
    let settings = SkyhookSettings {
        url: bowerbird_skyhook::testing::serve().await,
        ..SkyhookSettings::default()
    };
    let store = bowerbird_wants::testing::store(&dir);
    World {
        skyhook: Skyhook::new(settings, http, &caches).unwrap(),
        store,
        bus: EventBus::default(),
        _dir: dir,
    }
}

/// TMDB's Friends has 228 episodes where TheTVDB's has 236: it merges some two-part
/// episodes. Which ones is not recorded here, so this stand-in drops the last episode of
/// each of the first eight seasons, which is the shape that matters: numbers Skyhook has
/// and TMDB does not.
fn as_tmdb_numbers_it(skyhook: &TitleMetadata) -> TitleMetadata {
    let mut tmdb = skyhook.clone();
    tmdb.ids.tvdb_id = Some(79168);
    let last = |season: u32| {
        skyhook
            .parts
            .iter()
            .filter(|p| p.season == Some(season))
            .filter_map(|p| p.number)
            .max()
    };
    tmdb.parts.retain(|part| {
        let season = part.season.unwrap_or_default();
        !(1..=8).contains(&season) || part.number != last(season)
    });
    tmdb
}

fn aired(parts: &[Part]) -> Vec<&Part> {
    parts.iter().filter(|p| p.season != Some(0)).collect()
}

fn numbered(parts: &[Part], season: u32, number: u32) -> PartId {
    parts
        .iter()
        .find(|p| p.season == Some(season) && p.number == Some(number))
        .unwrap()
        .id
        .clone()
}

async fn hold(store: &Store, part_id: &PartId) {
    let part_id = part_id.clone();
    store
        .call(move |connection| {
            connection.execute(
                "INSERT INTO media_file (id, part_id, media_path_id, path, body)
                 VALUES (?1, ?2, 'shows', 'Friends/episode.mkv', '{}')",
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

#[tokio::test]
async fn switching_friends_between_sources_keeps_its_title_and_says_what_it_cannot_keep() {
    let world = world().await;
    let skyhook_friends = world
        .skyhook
        .lookup(
            Kind::Show,
            &ExternalIds {
                tmdb_id: Some(1668),
                ..ExternalIds::default()
            },
        )
        .await
        .unwrap();
    let tmdb_friends = as_tmdb_numbers_it(&skyhook_friends);
    let tmdb = FakeMetadataSource {
        titles: vec![tmdb_friends.clone()],
    };
    assert_eq!(aired_count(&tmdb_friends), 228);

    // Wanted and matched under TMDB, two episodes held.
    let (bus, metadata) = (world.bus.clone(), tmdb_friends.clone());
    let wanted = world
        .store
        .call(move |connection| {
            let want = want::add(
                connection,
                &bus,
                NewWant {
                    kind: Kind::Show,
                    name: "Friends".into(),
                    year: Some(1994),
                    ids: ExternalIds {
                        tmdb_id: Some(1668),
                        ..ExternalIds::default()
                    },
                    scope: Scope {
                        selection: Selection::All,
                        future: true,
                        specials: false,
                    },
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
    let before = parts(&world.store, &title_id).await;
    assert_eq!(aired(&before).len(), 228);
    let pilot = numbered(&before, 1, 1);
    let late = numbered(&before, 9, 10);
    hold(&world.store, &pilot).await;
    hold(&world.store, &late).await;

    // Shows switch to Skyhook: the same Title gains TheTVDB's eight extra episodes.
    let refreshed =
        bowerbird_metadata::refresh(&world.skyhook, &world.store, &world.bus, title_id.clone())
            .await
            .unwrap();
    assert_eq!(refreshed.refreshed[0].added.len(), 8);
    assert!(refreshed.refreshed[0].unlisted.is_empty());
    let after = parts(&world.store, &title_id).await;
    assert_eq!(aired(&after).len(), 236);
    assert_eq!(
        numbered(&after, 1, 1),
        pilot,
        "a held file stays on its Part"
    );
    assert_eq!(numbered(&after, 9, 10), late);
    let titles = world
        .store
        .call(|c| Ok(want::known_titles(c)?.len()))
        .await
        .unwrap();
    assert_eq!(titles, 1, "one Friends");
    let want_id = wanted.id.clone();
    let still = world
        .store
        .call(move |c| want::get(c, &want_id))
        .await
        .unwrap();
    assert_eq!(still.title.id, title_id, "the Want keeps its Title");
    assert_eq!(still.title.ids.tvdb_id, Some(79168));

    // An episode only TheTVDB numbers is held, and shows switch back to TMDB.
    let only_tvdb = numbered(&after, 2, 24);
    hold(&world.store, &only_tvdb).await;
    let back = bowerbird_metadata::refresh(&tmdb, &world.store, &world.bus, title_id.clone())
        .await
        .unwrap();
    assert_eq!(back.refreshed[0].unlisted, std::slice::from_ref(&only_tvdb));
    let open = world.store.call(|c| warning::list(c)).await.unwrap();
    let unlisted: Vec<_> = open
        .iter()
        .filter(|w| w.kind == WarningKind::PartsUnlisted)
        .collect();
    assert_eq!(unlisted.len(), 1, "{open:#?}");
    assert!(
        unlisted[0].message.contains("S02E24"),
        "{}",
        unlisted[0].message
    );
    let kept = parts(&world.store, &title_id).await;
    assert!(kept.iter().any(|p| p.id == only_tvdb), "never dropped");

    // Asking again raises nothing new.
    bowerbird_metadata::refresh(&tmdb, &world.store, &world.bus, title_id.clone())
        .await
        .unwrap();
    let open = world.store.call(|c| warning::list(c)).await.unwrap();
    assert_eq!(open.len(), 1);

    // Answered keep, it stays answered.
    let (bus, id) = (world.bus.clone(), open[0].id.clone());
    world
        .store
        .call(move |c| {
            warning::answer(
                c,
                &bus,
                &id,
                WarningAnswer::Keep,
                None,
                ProfileId::new("any"),
                &want::all_placeable(),
                &bowerbird_wants::testing::keep_nowhere(),
                "local",
            )
        })
        .await
        .unwrap();
    let again = bowerbird_metadata::refresh(&tmdb, &world.store, &world.bus, title_id)
        .await
        .unwrap();
    assert!(again.refreshed[0].unlisted.is_empty());
    let open = world.store.call(|c| warning::list(c)).await.unwrap();
    assert!(
        !open.iter().any(|w| w.kind == WarningKind::PartsUnlisted),
        "{open:#?}"
    );
}

/// BEHAVIORS.md 6.5 for a film: another source's answer for the same ids keeps the one
/// Title, its Want and its file's Part.
#[tokio::test]
async fn switching_a_film_between_sources_keeps_its_title_and_file() {
    let world = world().await;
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
    assert_eq!(after[0].id, held, "the file stays on its Part");
    let titles = world
        .store
        .call(|c| Ok(want::known_titles(c)?.len()))
        .await
        .unwrap();
    assert_eq!(titles, 1, "one Arrow Lake");
    let want_id = wanted.id.clone();
    let still = world.store.call(move |c| want::get(c, &want_id));
    let still = still.await.unwrap();
    assert_eq!(still.title.id, title_id, "the Want keeps its Title");
    assert_eq!(still.title.name, "The Arrow Lake");
}

fn aired_count(title: &TitleMetadata) -> usize {
    title.parts.iter().filter(|p| p.season != Some(0)).count()
}
