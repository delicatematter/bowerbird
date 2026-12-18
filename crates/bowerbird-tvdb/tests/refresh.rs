//! A show first read from Skyhook, refreshed once TheTVDB's key is set, gains its episode
//! ids and orders and keeps its Parts, files and Want; a wrong key raises a Warning.
#![allow(clippy::unwrap_used, reason = "test helpers; a failure should be loud")]

use std::sync::Arc;

use bowerbird_cache::Caches;
use bowerbird_core::id::{MediaFileId, PartId, ProfileId, TitleId};
use bowerbird_core::plugin::{EpisodeOrderName, MetadataSource, MetadataSourceName, TitleQuery};
use bowerbird_core::{EventBus, ExternalIds, Kind, Part, Scope, Selection, WarningKind};
use bowerbird_http::HttpClient;
use bowerbird_metadata::{MetadataSettings, Routing, ShowSource, Watched};
use bowerbird_settings::Live;
use bowerbird_store::Store;
use bowerbird_tvdb::testing::{self, KEY};
use bowerbird_tvdb::{Tvdb, TvdbSettings};
use bowerbird_wants::want::{self, NewWant};
use bowerbird_wants::warning;

struct World {
    tvdb: Tvdb,
    store: Store,
    bus: EventBus,
    _dirs: (tempfile::TempDir, tempfile::TempDir, tempfile::TempDir),
}

async fn world(key: &str) -> World {
    let dir = tempfile::tempdir().unwrap();
    let (secrets_dir, secrets) = bowerbird_secrets::testing::secrets_with(&[("tvdb.api_key", key)]);
    let settings = TvdbSettings {
        api_key: Some("tvdb.api_key".parse().unwrap()),
        ..TvdbSettings::default()
    };
    let (settings_dir, _, live) = bowerbird_settings::testing::started(&settings);
    let caches = Caches::new(dir.path().join("cache"));
    let url = testing::serve().await;
    World {
        tvdb: Tvdb::new(live, &url, HttpClient::new().unwrap(), &caches, secrets).unwrap(),
        store: bowerbird_wants::testing::store(&dir),
        bus: EventBus::default(),
        _dirs: (dir, secrets_dir, settings_dir),
    }
}

async fn parts(store: &Store, title_id: &TitleId) -> Vec<Part> {
    let id = title_id.clone();
    store.call(move |c| want::parts(c, &id)).await.unwrap()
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

#[tokio::test]
async fn a_show_read_from_skyhook_gains_episode_ids_and_orders_and_keeps_its_files() {
    let world = world(KEY).await;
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
    // Skyhook's answer as the frozen store kept it: the same numbers, no ids, no orders.
    let mut skyhook_show = tvdb_show.clone();
    skyhook_show.orders.clear();
    for part in &mut skyhook_show.parts {
        part.tvdb_id = None;
    }
    let (bus, metadata) = (world.bus.clone(), skyhook_show);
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
                "2026-12-15",
                bowerbird_core::date::now_seconds(),
                &want::adopts_nothing(),
                None,
            )
        })
        .await
        .unwrap();
    let title_id = wanted.title.id.clone();
    let before = parts(&world.store, &title_id).await;
    assert!(before.iter().all(|part| part.tvdb_id.is_none()));
    let id = title_id.clone();
    let none = world
        .store
        .call(move |c| want::orders(c, &id))
        .await
        .unwrap();
    assert!(none.is_empty());
    let pilot = before
        .iter()
        .find(|p| (p.season, p.number) == (Some(1), Some(1)))
        .unwrap();
    hold(&world.store, &pilot.id).await;

    bowerbird_metadata::refresh(&world.tvdb, &world.store, &world.bus, title_id.clone())
        .await
        .unwrap();

    let after = parts(&world.store, &title_id).await;
    let kept: Vec<(&PartId, _)> = before.iter().map(|p| (&p.id, p.state)).collect();
    let now: Vec<(&PartId, _)> = after.iter().map(|p| (&p.id, p.state)).collect();
    assert_eq!(now, kept, "the same Parts in the same states");
    let ids: Vec<Option<u64>> = after.iter().map(|part| part.tvdb_id).collect();
    let expected: Vec<Option<u64>> = tvdb_show.parts.iter().map(|part| part.tvdb_id).collect();
    assert_eq!(ids, expected);
    let id = title_id.clone();
    let orders = world
        .store
        .call(move |c| want::orders(c, &id))
        .await
        .unwrap();
    let names: Vec<EpisodeOrderName> = orders.iter().map(|order| order.order).collect();
    assert_eq!(names, [EpisodeOrderName::Alternate, EpisodeOrderName::Dvd]);
    let pilot_id = pilot.id.clone();
    let held = world
        .store
        .call(move |c| {
            Ok(c.query_row(
                "SELECT count(*) FROM media_file WHERE part_id = ?1",
                [&pilot_id],
                |row| row.get::<_, i64>(0),
            )?)
        })
        .await
        .unwrap();
    assert_eq!(held, 1, "the file stays on its Part");
    let want_id = wanted.id.clone();
    let still = world
        .store
        .call(move |c| want::get(c, &want_id))
        .await
        .unwrap();
    assert_eq!(
        (still.title.id, still.state),
        (title_id, wanted.state),
        "the Want is as it was"
    );
}

#[tokio::test]
async fn a_wrong_key_raises_a_warning_naming_thetvdb() {
    let world = world("made-up-wrong-key").await;
    // Skyhook chosen and keyed: shows go to TheTVDB.
    let chosen = MetadataSettings {
        shows: ShowSource::Skyhook,
        ..MetadataSettings::default()
    };
    let routing = Routing::new(Live::fixed(chosen), || true);
    let watched = Watched::new(
        MetadataSourceName::Tvdb,
        Arc::new(world.tvdb),
        routing,
        world.store.clone(),
        world.bus.clone(),
    );
    let query = TitleQuery {
        kind: Kind::Show,
        name: "Harbor Lights".into(),
        year: None,
    };
    watched.search(&query).await.unwrap_err();
    let open = world.store.call(|c| warning::list(c)).await.unwrap();
    assert_eq!(open.len(), 1, "{open:?}");
    let raised = &open[0];
    assert_eq!(raised.kind, WarningKind::MetadataUnavailable);
    assert_eq!(raised.metadata_source, Some(MetadataSourceName::Tvdb));
    assert!(
        raised.message.starts_with("TheTVDB: "),
        "{}",
        raised.message
    );
    assert!(
        raised.message.contains("tvdb.api_key"),
        "{}",
        raised.message
    );
    assert!(!format!("{open:?}").contains("made-up-wrong-key"));
}
