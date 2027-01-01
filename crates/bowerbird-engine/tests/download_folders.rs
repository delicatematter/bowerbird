//! A Media path's own download folder.
#![allow(clippy::unwrap_used, reason = "tests")]

use crate::common;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use bowerbird_core::fake::{FakeFeed, FakeMetadataSource};
use bowerbird_core::id::LibraryId;
use bowerbird_core::plugin::{PartMetadata, ReleaseDates, TitleFacts, TitleMetadata};
use bowerbird_core::{
    ErrorKind, ExternalIds, InfoHash, Kind, Library, Mode, OperationError, PartState, Tag,
    TagOrigin, WarningKind,
};
use bowerbird_library::LibraryConfig;
use common::{Answering, Rig, World, hd, now, release_from};
use futures::FutureExt as _;
use serde_json::json;

pub(crate) const FILMS: [(&str, u16); 3] = [("Dune", 2021), ("Heat", 1995), ("Arrival", 2016)];

fn rig() -> Rig {
    let releases = (FILMS.iter())
        .map(|(name, year)| release_from("tracker", &format!("{name}.{year}.1080p.WEB-DL-GROUP")))
        .collect();
    let tracker = FakeFeed::finding(releases);
    Rig::with(own_folders(), hd(), |plugins| {
        plugins.indexers = common::indexers(vec![("tracker", tracker)]);
    })
}

/// `films` is the default.
pub(crate) fn own_folders() -> World {
    let mut world = World::with_media_paths(|dir| {
        (["films", "kids", "vault"].into_iter())
            .map(|id| (id, dir.join(id)))
            .collect()
    });
    let library: Library = serde_json::from_value(json!({
        "media_paths": [
            {"id": "kids", "path": world.path("kids"), "download_folder": world.path("on-kids"),
             "films": true, "tags": [["kids"]]},
            {"id": "films", "path": world.path("films"), "download_folder": world.path("on-films"),
             "films": true, "shows": true},
            {"id": "vault", "path": world.path("vault"), "download_folder": world.path("on-vault")},
        ],
    }))
    .unwrap();
    let libraries = Arc::new(BTreeMap::from([(LibraryId::new(Library::ID), library)]));
    world.library_config = LibraryConfig::new(tokio::sync::watch::channel(libraries).1);
    world
}

/// The download folder each add went into, in the Download's own folder there.
fn added_to(rig: &Rig) -> Vec<PathBuf> {
    let own = rig.client.added_to();
    let different: BTreeSet<_> = own.iter().collect();
    assert_eq!(different.len(), own.len(), "one folder each: {own:?}");
    let holder = |own: &PathBuf| {
        let name = own.file_name().unwrap().to_str().unwrap();
        assert!(name.parse::<InfoHash>().is_ok(), "{own:?}");
        own.parent().unwrap().to_owned()
    };
    own.iter().map(holder).collect()
}

/// The folder follows the Media path the file will be placed in, however that is chosen.
#[tokio::test]
async fn a_download_is_saved_in_the_folder_of_its_titles_media_path() {
    let rig = rig();
    for (at, (case, set, folder)) in [
        ("the default", json!({}), "on-films"),
        ("a rule", json!({"tags": {"kids": "automation"}}), "on-kids"),
        (
            "a pick",
            json!({"picked_media_path_id": "vault"}),
            "on-vault",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let (name, year) = FILMS[at];
        let (want, _) = rig
            .matched_film(name, year, "hd", PartState::Missing, None)
            .await;
        let title_id = want.title.id.clone();
        rig.store
            .call(move |c| {
                let sql = "UPDATE title SET body = json_patch(body, ?2) WHERE id = ?1";
                Ok(c.execute(sql, (&title_id, set.to_string()))?)
            })
            .await
            .unwrap();
        rig.engine.search(want.id.clone()).await.unwrap();
        rig.engine.tick().await.unwrap();
        assert_eq!(added_to(&rig).get(at), Some(&rig.path(folder)), "{case}");
    }
}

/// A film of one genre, which a shipped Automation adds as a Tag.
pub(crate) fn film(at: usize, genre: &str) -> TitleMetadata {
    let (name, year) = FILMS[at];
    TitleMetadata {
        ids: ExternalIds {
            tmdb_id: Some(at as u64 + 1),
            ..ExternalIds::default()
        },
        parts: vec![PartMetadata {
            release_dates: ReleaseDates {
                digital: Some("2020-05-01".into()),
                ..ReleaseDates::default()
            },
            ..PartMetadata::default()
        }],
        facts: TitleFacts {
            genres: vec![genre.into()],
            ..TitleFacts::default()
        },
        ..TitleMetadata::new(Kind::Film, name, Some(year))
    }
}

/// Tags given as a film is asked for decide its Media path before anything is downloaded, as
/// metadata_lookup said they would. One saved while the torrent file is fetched counts too.
#[tokio::test]
async fn tags_given_on_asking_pick_the_media_path_and_its_download_folder() {
    let releases: Vec<_> = (FILMS.iter())
        .map(|(name, year)| release_from("tracker", &format!("{name}.{year}.1080p.WEB-DL-GROUP")))
        .collect();
    let tracker = Answering::new(move |_| releases.clone());
    let rig = Rig::with(own_folders(), hd(), |plugins| {
        plugins.metadata_source = Arc::new(FakeMetadataSource {
            titles: vec![film(0, "Drama"), film(1, "Kids"), film(2, "Drama")],
        });
        plugins.indexers = common::indexers(vec![("tracker", tracker.clone())]);
    });
    let mut registry = rig.registry();
    bowerbird_metadata::register(
        &mut registry,
        &rig.plugins.metadata_source,
        &rig.store,
        &rig.bus,
        &rig.library_config,
        &bowerbird_http::cache::Caches::new(rig.path("cache")),
        &bowerbird_wants::testing::served(),
        Mode::Active,
        &bowerbird_wants::testing::no_refresh_queue(),
    )
    .unwrap();
    let kids = json!(["kids"]);
    let none = json!([]);
    for (at, (case, tags, removed, media_path, folder)) in [
        ("a tag added", &kids, &none, "kids", "on-kids"),
        ("the rules' taken off", &none, &kids, "films", "on-films"),
        ("a tag saved at the fetch", &none, &none, "films", "on-kids"),
    ]
    .into_iter()
    .enumerate()
    {
        let (name, year) = FILMS[at];
        let ids = json!({"tmdb_id": at + 1});
        let look = json!({"kind": "film", "ids": ids, "tags": tags, "tags_removed": removed});
        let looked = common::call(&registry, "metadata_lookup", look).await;
        let choice = &looked["media_path_choice"]["media_path_id"];
        assert_eq!(choice, media_path, "{case}");
        let ask = json!({
            "kind": "film", "name": name, "year": year, "ids": ids, "profile_id": "hd",
            "tags": tags, "tags_removed": removed,
        });
        let added = common::call(&registry, "title_create", ask).await;
        if tags == removed {
            let (store, title_id) = (rig.store.clone(), added["title"]["id"].clone());
            let saved = async move {
                let title_id = serde_json::from_value(title_id).unwrap();
                let (tag, origin) = (Tag::new("kids").unwrap(), TagOrigin::Added);
                (store
                    .call(move |c| bowerbird_wants::tag::set(c, &title_id, &tag, origin))
                    .await)
                    .unwrap();
            };
            (tracker.at_fetch.lock().unwrap()).push_back(saved.boxed());
        }
        // The worker matches one Want a minute.
        let at_minute = now() + 120 * (at as i64 + 1);
        for _ in 0..3 {
            rig.pace(at_minute).await;
        }
        assert_eq!(added_to(&rig).get(at), Some(&rig.path(folder)), "{case}");
    }
}

/// Titles whose Media path has no download folder, or one no path mapping gives the client, are
/// held back alone: their files are not fetched, and one Warning says why until that is fixed.
#[tokio::test]
async fn a_title_with_no_folder_to_download_into_waits_and_the_others_go_on() {
    for no_folder in [false, true] {
        let names = FILMS.map(|(name, year)| format!("{name}.{year}.1080p.WEB-DL-GROUP"));
        let tracker =
            FakeFeed::finding((names.iter().map(|name| release_from("tracker", name))).collect());
        let mut world = own_folders();
        let fixed = world.library_config.config().borrow().clone();
        let mut broken = (*fixed).clone();
        if no_folder {
            for library in broken.values_mut() {
                library.media_paths[0].download_folder = None;
            }
        }
        let saved = tokio::sync::watch::Sender::new(Arc::new(broken));
        world.library_config = LibraryConfig::new(saved.subscribe());
        let rig = Rig::with(world, hd(), |plugins| {
            plugins.indexers = common::indexers(vec![("tracker", tracker.clone())]);
        });
        if !no_folder {
            rig.client.unmap(Some(rig.path("on-kids")));
        }
        for (at, tags) in [json!({"kids": "automation"}), json!({})]
            .into_iter()
            .enumerate()
        {
            let (name, year) = FILMS[at];
            let (want, _) = rig
                .matched_film(name, year, "hd", PartState::Missing, None)
                .await;
            let title_id = want.title.id.clone();
            rig.store
                .call(move |c| {
                    let sql =
                        "UPDATE title SET body = json_set(body, '$.tags', json(?2)) WHERE id = ?1";
                    Ok(c.execute(sql, (&title_id, tags.to_string()))?)
                })
                .await
                .unwrap();
            rig.engine.search(want.id.clone()).await.unwrap();
            rig.engine.tick().await.unwrap();
        }
        let start = now();
        let mut warnings = Vec::new();
        for minute in 0..15 {
            rig.engine.tick_at(start + minute * 60).await.unwrap();
            let open = rig.open_warnings(WarningKind::ClientUnavailable).await;
            warnings.extend(open.into_iter().map(|warning| warning.id));
        }
        let case = format!("no folder: {no_folder}");
        assert_eq!(*tracker.fetched.lock().unwrap(), names[1..2], "{case}");
        assert_eq!(added_to(&rig), [rig.path("on-films")], "{case}");
        assert_eq!(warnings.len(), 15, "{case}");
        warnings.dedup();
        assert_eq!(warnings.len(), 1, "{case}");

        rig.client.unmap(None);
        saved.send_replace(fixed);
        rig.engine.tick_at(start + 20 * 60).await.unwrap();
        let added = [rig.path("on-films"), rig.path("on-kids")];
        assert_eq!(added_to(&rig), added, "{case}");
        let open = rig.open_warnings(WarningKind::ClientUnavailable).await;
        assert_eq!(open.len(), 0, "{case}");
    }
}

/// A client that does not answer about a folder is down: no other Job of the round asks it.
#[tokio::test]
async fn a_client_down_is_asked_about_one_folder_only() {
    let rig = rig();
    for (name, year) in &FILMS[..2] {
        let (want, _) = rig
            .matched_film(name, *year, "hd", PartState::Missing, None)
            .await;
        rig.engine.search(want.id.clone()).await.unwrap();
    }
    let down = OperationError::new(ErrorKind::Unavailable, "no answer");
    rig.client.set_down(Some(down));
    rig.engine.tick().await.unwrap();
    assert_eq!(rig.client.folders_asked(), 1);
    rig.client.set_down(None);
    rig.engine.tick().await.unwrap();
    rig.engine.tick().await.unwrap();
    assert_eq!(added_to(&rig), vec![rig.path("on-films"); 2]);
}

/// The folder check of one says whether it is seen here and what it overlaps.
#[tokio::test]
async fn a_download_folder_says_whether_it_is_there_and_what_it_overlaps() {
    let rig = rig();
    let own = rig.path("on-kids");
    let checked = async |path: &Path| {
        let checked = rig.call("media_path_check", json!({"path": path, "downloads": true}));
        let checked = checked.await;
        (checked["folder"] == true, checked["overlaps"].is_string())
    };
    assert_eq!(checked(&own).await, (false, false), "not there");
    std::fs::create_dir_all(&own).unwrap();
    assert_eq!(checked(&own).await, (true, false), "there");
    assert_eq!(
        checked(&rig.path("films")).await,
        (true, true),
        "a media path"
    );
}
