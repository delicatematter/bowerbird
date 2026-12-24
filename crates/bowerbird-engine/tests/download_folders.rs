//! A Media path's own download folder.
#![allow(clippy::unwrap_used, reason = "tests")]

use crate::common;

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::LibraryId;
use bowerbird_core::{Library, PartState};
use bowerbird_library::LibraryConfig;
use common::{Rig, World, hd, release_from};
use serde_json::json;

const FILMS: [(&str, u16); 3] = [("Dune", 2021), ("Heat", 1995), ("Arrival", 2016)];

fn rig() -> Rig {
    let releases = (FILMS.iter())
        .map(|(name, year)| release_from("tracker", &format!("{name}.{year}.1080p.WEB-DL-GROUP")))
        .collect();
    let tracker = FakeFeed::finding(releases);
    Rig::with(own_folders(), hd(), |plugins| {
        plugins.indexers = common::indexers(vec![("tracker", tracker)]);
    })
}
/// `films`, the default, names no download folder; `kids` and `vault` have their own.
fn own_folders() -> World {
    let mut world = World::with_media_paths(|dir| {
        (["films", "kids", "vault"].into_iter())
            .map(|id| (id, dir.join(id)))
            .collect()
    });
    let library: Library = serde_json::from_value(json!({
        "media_paths": [
            {"id": "kids", "path": world.path("kids"), "download_folder": world.path("on-kids"),
             "placement": [{"kind": "film", "tags": ["kids"]}]},
            {"id": "films", "path": world.path("films"), "download_folder": "", "placement": []},
            {"id": "vault", "path": world.path("vault"), "download_folder": world.path("on-vault"),
             "placement": []},
        ],
        "default_for_films": "films",
        "default_for_shows": "films",
    }))
    .unwrap();
    let libraries = Arc::new(BTreeMap::from([(LibraryId::new(Library::ID), library)]));
    world.library_config = LibraryConfig::new(tokio::sync::watch::channel(libraries).1);
    world
}

/// The folder follows the Media path the file will be placed in, however that is chosen.
#[tokio::test]
async fn a_download_is_saved_in_the_folder_of_its_titles_media_path() {
    let rig = rig();
    for (at, (case, set, folder)) in [
        ("the default, with none of its own", json!({}), None),
        (
            "a rule",
            json!({"tags": {"kids": "classifier"}}),
            Some("on-kids"),
        ),
        (
            "a pick",
            json!({"picked_media_path_id": "vault"}),
            Some("on-vault"),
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
        let folder = folder.map(|folder| rig.path(folder));
        assert_eq!(rig.client.added_to().get(at), Some(&folder), "{case}");
    }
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
        "a Media path"
    );
}
