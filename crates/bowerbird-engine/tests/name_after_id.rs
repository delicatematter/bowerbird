//! BEHAVIORS.md 3.32 (#2636): a film asked by id and not found is asked once more by name.
#![allow(clippy::unwrap_used, reason = "tests")]

use crate::common;

use std::sync::{Arc, Mutex};

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::TitleId;
use bowerbird_core::{PartState, Release};
use common::{Rig, hd, now};
use serde_json::json;

const NAME: &str = "Hollow Lantern";
const IMDB: &str = "tt0000042";
const FOUND: &str = "Hollow.Lantern.2022.1080p.WEB.h264-GRP";

/// A Tracker that answers `by_id` when asked by id and the film by name.
fn tracker(by_id: Vec<Release>) -> FakeFeed {
    FakeFeed {
        found: Mutex::new(vec![common::release_from("tracker", FOUND)]),
        by_id: Some(by_id),
        ..FakeFeed::default()
    }
}

/// The film wanted and matched with its IMDb id.
async fn wanted(rig: &Rig) -> TitleId {
    let missing = PartState::Missing;
    let (want, _) = rig.matched_film(NAME, 2022, "hd", missing, None).await;
    let title_id = want.title.id.clone();
    (rig.store)
        .call(move |c| {
            c.execute(
                "UPDATE title SET body = json_set(body, '$.ids.imdb_id', ?2) WHERE id = ?1",
                (&title_id, IMDB),
            )?;
            Ok(())
        })
        .await
        .unwrap();
    want.title.id
}

/// `title_id` searched until its Job ends.
async fn search(rig: &Rig, title_id: TitleId) {
    rig.engine.search_title(title_id).await.unwrap();
    let start = now();
    for at in [start, start + 1, start + 2] {
        rig.engine.tick_at(at).await.unwrap();
    }
}

/// An id search that answers nothing is asked again by name and year. The pick list says each
/// query it asked and how many Releases each brought, and a search takes the film found by
/// name: two requests.
#[tokio::test]
async fn a_film_not_found_by_id_is_found_by_name() {
    let tracker = Arc::new(tracker(Vec::new()));
    let rig = Rig::new(hd(), &tracker);
    let title_id = wanted(&rig).await;
    let listed = rig
        .call("release_list", json!({"title_id": title_id}))
        .await;
    assert_eq!(
        listed["terms"],
        json!([
            {"indexer_id": "tracker", "terms": IMDB, "releases": 0},
            {"indexer_id": "tracker", "terms": "Hollow Lantern 2022", "releases": 1},
        ]),
        "listed"
    );

    let before = tracker.searches();
    search(&rig, title_id).await;
    let asked: Vec<_> = (tracker.queries().into_iter().skip(before))
        .map(|query| query.ids.imdb_id)
        .collect();
    assert_eq!(asked, [Some(IMDB.to_owned()), None], "searched");
    assert_eq!(rig.taken(), [FOUND], "searched");
}

/// One request: the id search answers a Release of the film, or nothing says a name search
/// would differ.
#[tokio::test]
async fn a_tracker_with_nothing_more_to_ask_is_asked_once() {
    let by_id = "Hollow.Lantern.2022.1080p.BluRay.x264-OTHER";
    let same_words = FakeFeed {
        terms: Some(NAME.into()),
        ..FakeFeed::default()
    };
    for (what, tracker, taken) in [
        (
            "found by id",
            tracker(vec![common::release_from("tracker", by_id)]),
            vec![by_id],
        ),
        ("the same words with or without the id", same_words, vec![]),
        ("no words named", FakeFeed::default(), vec![]),
    ] {
        let tracker = Arc::new(tracker);
        let rig = Rig::new(hd(), &tracker);
        search(&rig, wanted(&rig).await).await;
        assert_eq!(tracker.searches(), 1, "{what}");
        assert_eq!(rig.taken(), taken, "{what}");
    }
}
