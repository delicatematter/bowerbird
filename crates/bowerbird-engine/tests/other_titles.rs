//! A Release of another show reads as another title at every size, and is never
//! a Want's closest (BEHAVIORS.md 4.51).
#![allow(clippy::unwrap_used, reason = "tests")]

use crate::common;

use std::sync::Arc;

use bowerbird_core::fake::{FakeFeed, FakeMetadataSource};
use bowerbird_core::plugin::{ShowStatus, TitleMetadata};
use common::{Rig, World, now, unsized_release as release};
use serde_json::{Value, json};

const MINUTE: i64 = 60;
const SHOW: u64 = 700_221;
/// Another show whose name holds the wanted show's one word: one fits a Level, one none.
const OTHER: &str = "Lantern.Hill.S01E01.1080p.WEB-DL-GROUP";
const OTHER_UHD: &str = "Lantern.Hill.S01E01.2160p.WEB-DL-GROUP";

/// With only another show's Releases seen, one fitting a Level and one none, the Want's miss
/// counts both as another title and names no closest, and the pick list labels both Other
/// Title.
#[tokio::test(start_paused = true)]
async fn another_shows_releases_are_never_the_closest_and_never_pickable() {
    let episodes = [(1, 1, "2021-03-01")];
    let lantern = TitleMetadata {
        status: None,
        year: Some(2021),
        ..common::show("Lantern", SHOW, ShowStatus::Continuing, &episodes)
    };
    let h = Rig::with(World::new(), common::hd(), |plugins| {
        plugins.metadata_source = Arc::new(FakeMetadataSource {
            titles: vec![lantern],
        });
        let found = FakeFeed::finding(vec![release(OTHER), release(OTHER_UHD)]);
        plugins.indexers = common::indexers(vec![("tracker", found)]);
    });
    let input = json!({
        "kind": "show", "name": "Lantern", "year": 2021, "ids": {"tmdb_id": SHOW},
        "profile_id": "hd",
        "scope": {"selection": {"seasons": [1]}, "future": false},
    });
    let added = h.call("title_create", input).await;
    let start = now();
    for minute in 0..3 {
        h.run(start + minute * MINUTE).await;
    }

    let got = h.call("title_read", json!({"want_id": added["id"]})).await;
    let missed = &got["want"]["missed"][0];
    assert_eq!(
        missed["causes"],
        json!([{ "ruled_out": "rules", "rule": "title_match", "releases": 2 }]),
        "searched: {missed:#}"
    );
    assert_eq!(missed["best"], Value::Null, "searched: {missed:#}");
    assert_eq!(
        missed["lead"], "2 for another show or film",
        "searched: {missed:#}"
    );
    assert_eq!(got["want"]["best_seen"], json!([]), "searched: {got:#}");

    let input = json!({"title_id": got["want"]["title"]["id"], "season": 1});
    let listed = h.call("title_list_releases", input).await;
    let rows = listed["releases"].as_array().unwrap();
    assert_eq!(rows.len(), 2, "listed: {rows:#?}");
    for row in rows {
        assert_eq!(row["ruled_out"], "Other Title", "listed: {row:#}");
        assert_eq!(row["pickable"], false, "listed: {row:#}");
        assert_eq!(row["best"], false, "listed: {row:#}");
    }
}
