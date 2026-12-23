//! BEHAVIORS.md 3.33 (#2643): a name search sends the name as Release names spell it.
#![allow(clippy::unwrap_used, reason = "tests")]

use crate::common;

use std::sync::Arc;

use bowerbird_core::PartState;
use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::TitleId;
use common::{Answering, Rig, World, hd, now};
use futures::FutureExt as _;
use futures::future;
use serde_json::json;

const FILM: &str = "Nora Quill: What's in a Lantern?";
const IMDB: &str = "tt99300021";
/// The only words the Tracker answers the film for.
const WORDS: &str = "Nora Quill Whats in a Lantern";
const FOUND: &str = "Nora.Quill.Whats.in.a.Lantern.2021.1080p.WEB.h264-GRP";

/// `title_id` searched until its Job ends.
async fn search(rig: &Rig, title_id: TitleId) {
    rig.engine.search_title(title_id).await.unwrap();
    let start = now();
    for at in [start, start + 1, start + 2] {
        rig.engine.tick_at(at).await.unwrap();
    }
}

/// A Tracker that finds the film only by [`WORDS`], never by id or by the
/// name with its punctuation, is asked by id, then by those words and the year. The pick list
/// says the words sent, not the Title's name, and a search takes the film.
#[tokio::test]
async fn a_film_with_punctuation_is_found_by_its_release_spelling() {
    // Its terms are the id, else the name and year.
    let terms = Arc::new(FakeFeed {
        by_id: Some(Vec::new()),
        ..FakeFeed::default()
    });
    let tracker = Answering::over(terms, |query| {
        let found = (query.ids.imdb_id.is_none() && query.name == WORDS)
            .then(|| common::release_from("tracker", FOUND));
        future::ready(Ok(found.into_iter().collect())).boxed()
    });
    let rig = Rig::with(World::new(), hd(), |plugins| {
        plugins.indexers = common::indexers(vec![("tracker", tracker.clone())]);
    });
    let missing = PartState::Missing;
    let (want, _) = rig.matched_film(FILM, 2021, "hd", missing, None).await;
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

    let at = json!({"title_id": want.title.id});
    let listed = rig.call("release_list", at).await;
    assert_eq!(
        listed["terms"],
        json!([
            {"indexer_id": "tracker", "terms": IMDB, "releases": 0},
            {"indexer_id": "tracker", "terms": format!("{WORDS} 2021"), "releases": 1},
        ]),
        "listed"
    );

    let before = tracker.asked().len();
    search(&rig, want.title.id).await;
    let asked: Vec<_> = (tracker.asked().into_iter().skip(before))
        .map(|query| (query.ids.imdb_id, query.name, query.year))
        .collect();
    let words = || WORDS.to_owned();
    assert_eq!(
        asked,
        [
            (Some(IMDB.to_owned()), words(), Some(2021)),
            (None, words(), Some(2021)),
        ],
        "searched"
    );
    assert_eq!(rig.taken(), [FOUND], "searched");
}

/// A show is asked by name too, and its name goes out spelled as its Releases are.
#[tokio::test]
async fn a_show_is_asked_by_its_release_spelling() {
    let tracker = FakeFeed::finding(Vec::new());
    let rig = Rig::new(hd(), &tracker);
    let name = "Marvel's Agents of S.H.I.E.L.D.";
    let want = rig
        .matched_show(name, 2013, "hd", &[(1, 1)], Some(45))
        .await;
    search(&rig, want.title.id).await;
    let names: Vec<_> = (tracker.queries().into_iter())
        .map(|query| query.name)
        .collect();
    // The episode, then its season (#2784).
    assert_eq!(names, ["Marvels Agents of S H I E L D"; 2]);
}
