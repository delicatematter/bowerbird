//! Switching shows from TMDB to TheTVDB and back keeps one Title: the same Title and Want,
//! the held files on their Parts, and a Warning for any held episode the new source does not
//! list.
#![allow(clippy::unwrap_used, reason = "test helpers; a failure should be loud")]

use bowerbird_core::fake::FakeMetadataSource;
use bowerbird_core::id::{MediaFileId, PartId, ProfileId, TitleId};
use bowerbird_core::plugin::{MetadataSource, TitleMetadata};
use bowerbird_core::store::Store;
use bowerbird_core::{
    EventBus, ExternalIds, Kind, Part, Scope, Selection, WarningAnswer, WarningKind,
};
use bowerbird_http::HttpClient;
use bowerbird_http::cache::Caches;
use bowerbird_metadata::tvdb::testing::{self, KEY};
use bowerbird_metadata::tvdb::{Tvdb, TvdbSettings};
use bowerbird_titles::want::{self, NewWant};
use bowerbird_titles::warning;

struct World {
    tvdb: Tvdb,
    store: Store,
    bus: EventBus,
    _dirs: (tempfile::TempDir, tempfile::TempDir, tempfile::TempDir),
}

async fn world() -> World {
    let dir = tempfile::tempdir().unwrap();
    let (secrets_dir, secrets) = bowerbird_secrets::testing::secrets_with(&[("tvdb.api_key", KEY)]);
    let settings = TvdbSettings {
        api_key: Some("tvdb.api_key".parse().unwrap()),
        ..TvdbSettings::default()
    };
    let (settings_dir, _, live) = bowerbird_config::testing::started(&settings);
    let caches = Caches::new(dir.path().join("cache"));
    let url = testing::serve().await;
    World {
        tvdb: Tvdb::new(live, &url, HttpClient::new().unwrap(), &caches, secrets).unwrap(),
        store: bowerbird_titles::testing::store(&dir),
        bus: EventBus::default(),
        _dirs: (dir, secrets_dir, settings_dir),
    }
}

/// TMDB merges some two-part episodes, so it lists fewer than TheTVDB (Friends: 228 to 236).
/// This stand-in drops the last episode of each season: numbers TheTVDB has and TMDB does not.
fn as_tmdb_numbers_it(tvdb: &TitleMetadata) -> TitleMetadata {
    let mut tmdb = tvdb.clone();
    tmdb.orders.clear();
    let last = |season: u32| {
        (tvdb.parts.iter())
            .filter(|p| p.season == Some(season))
            .filter_map(|p| p.number)
            .max()
    };
    tmdb.parts.retain(|part| {
        let season = part.season.unwrap_or_default();
        season == 0 || part.number != last(season)
    });
    for part in &mut tmdb.parts {
        part.tvdb_id = None;
    }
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
                 VALUES (?1, ?2, 'shows', 'Harbor Lights/episode.mkv', '{}')",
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
async fn switching_a_show_between_sources_keeps_its_title_and_says_what_it_cannot_keep() {
    let world = world().await;
    let tvdb_show = world
        .tvdb
        .lookup(
            Kind::Show,
            &ExternalIds {
                tvdb_id: Some(900001),
                ..ExternalIds::default()
            },
        )
        .await
        .unwrap();
    let tmdb_show = as_tmdb_numbers_it(&tvdb_show);
    let tmdb = FakeMetadataSource {
        titles: vec![tmdb_show.clone()],
    };

    // Wanted and matched under TMDB, two episodes held.
    let (bus, metadata) = (world.bus.clone(), tmdb_show.clone());
    let wanted = world
        .store
        .call(move |connection| {
            let want = want::add(
                connection,
                &bus,
                NewWant {
                    kind: Kind::Show,
                    name: "Harbor Lights".into(),
                    year: Some(2019),
                    ids: metadata.ids.clone(),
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
    assert_eq!(aired(&before).len(), 3);
    let pilot = numbered(&before, 1, 1);
    let late = numbered(&before, 2, 1);
    hold(&world.store, &pilot).await;
    hold(&world.store, &late).await;

    // Shows switch to TheTVDB: the same Title gains its two extra episodes.
    let refreshed =
        bowerbird_metadata::refresh(&world.tvdb, &world.store, &world.bus, title_id.clone())
            .await
            .unwrap();
    assert_eq!(refreshed.refreshed[0].added.len(), 2);
    assert!(refreshed.refreshed[0].unlisted.is_empty());
    let after = parts(&world.store, &title_id).await;
    assert_eq!(aired(&after).len(), 5);
    assert_eq!(
        numbered(&after, 1, 1),
        pilot,
        "a held file stays on its part"
    );
    assert_eq!(numbered(&after, 2, 1), late);
    let titles = world
        .store
        .call(|c| Ok(want::known_titles(c)?.len()))
        .await
        .unwrap();
    assert_eq!(titles, 1, "one Harbor Lights");
    let want_id = wanted.id.clone();
    let still = world
        .store
        .call(move |c| want::get(c, &want_id))
        .await
        .unwrap();
    assert_eq!(still.title.id, title_id, "the want keeps its title");
    assert_eq!(still.title.ids.tvdb_id, Some(900001));

    // An episode only TheTVDB numbers is held, and shows switch back to TMDB.
    let only_tvdb = numbered(&after, 1, 3);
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
        unlisted[0].message.contains("S01E03"),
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
                &bowerbird_titles::testing::keep_nowhere(),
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
