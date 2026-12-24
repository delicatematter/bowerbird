//! A pick reopens the Title's one request (BEHAVIORS.md 4.8), through title_create too.
#![allow(clippy::unwrap_used, reason = "tests")]

use crate::common;

use std::ops::Deref;
use std::sync::Arc;

use bowerbird_core::fake::{FakeFeed, FakeMetadataSource};
use bowerbird_core::plugin::{PartMetadata, ReleaseDates, ShowStatus, TitleMetadata};
use bowerbird_core::{ErrorKind, ExternalIds, Kind, Release};
use common::{Rig, World, now, unsized_release as release};
use serde_json::{Value, json};

const MINUTE: i64 = 60;
const SHOW: u64 = 700_102;
const S1: &str = "Fernhollow.S01.1080p.WEB-DL-GROUP";
const S2: &str = "Fernhollow.S02.1080p.WEB-DL-GROUP";
const FILM: u64 = 700_103;
const LOW: &str = "Saltmarsh.2020.720p.WEB-DL-GROUP";
const BEST: &str = "Saltmarsh.2020.1080p.WEB-DL-GROUP";

/// Two seasons of two episodes, all out.
fn fernhollow() -> TitleMetadata {
    let episodes = [
        (1, 1, "2021-03-01"),
        (1, 2, "2021-03-02"),
        (2, 1, "2022-03-01"),
        (2, 2, "2022-03-02"),
    ];
    TitleMetadata {
        status: None,
        year: Some(2021),
        ..common::show("Fernhollow", SHOW, ShowStatus::Continuing, &episodes)
    }
}

fn saltmarsh() -> TitleMetadata {
    TitleMetadata {
        ids: ExternalIds {
            tmdb_id: Some(FILM),
            ..ExternalIds::default()
        },
        parts: vec![PartMetadata {
            release_dates: ReleaseDates {
                digital: Some("2020-05-01".into()),
                ..ReleaseDates::default()
            },
            ..PartMetadata::default()
        }],
        ..TitleMetadata::new(Kind::Film, "Saltmarsh", Some(2020))
    }
}

struct Harness {
    rig: Rig,
    tracker: Arc<FakeFeed>,
}

impl Deref for Harness {
    type Target = Rig;

    fn deref(&self) -> &Rig {
        &self.rig
    }
}

impl Harness {
    fn new(found: Vec<Release>) -> Self {
        let tracker = FakeFeed::new(true);
        tracker.find(found);
        let rig = Rig::with(World::new(), common::hd(), |plugins| {
            plugins.metadata_source = Arc::new(FakeMetadataSource {
                titles: vec![fernhollow(), saltmarsh()],
            });
            plugins.indexers = common::indexers(vec![("tracker", tracker.clone())]);
        });
        Self { rig, tracker }
    }

    async fn minutes(&self, start: i64, minutes: std::ops::Range<i64>) {
        for minute in minutes {
            self.run(start + minute * MINUTE).await;
        }
    }

    /// Saltmarsh wanted, nothing found, and its Want canceled; the Title's id.
    async fn canceled_film(start: i64) -> (Self, Value) {
        let h = Self::new(vec![]);
        let input = json!({
            "kind": "film", "name": "Saltmarsh", "year": 2020, "ids": {"tmdb_id": FILM},
            "profile_id": "hd",
        });
        let title_id = h.call("title_create", input).await["title"]["id"].clone();
        h.minutes(start, 0..3).await;
        h.call("title_cancel", json!({ "title_id": title_id }))
            .await;
        (h, title_id)
    }

    /// Fernhollow wanted for season 1 alone, its pack [`S1`] downloading.
    async fn season_1_running(start: i64) -> Self {
        let h = Self::new(vec![release(S1), release(S2)]);
        let input = json!({
            "kind": "show", "name": "Fernhollow", "year": 2021, "ids": {"tmdb_id": SHOW},
            "profile_id": "hd",
            "scope": {"selection": {"seasons": [1]}, "future": false},
        });
        h.call("title_create", input).await;
        h.minutes(start, 0..3).await;
        assert_eq!(h.taken(), [S1], "season 1 wanted");
        h
    }
}

/// `title_create` naming `pack`, as an agent asks again.
fn show_again(pack: &str) -> Value {
    json!({
        "kind": "show", "name": "Fernhollow", "year": 2021, "ids": {"tmdb_id": SHOW},
        "release_name": pack,
    })
}

/// `title_create` naming [`LOW`], as an agent asks again.
fn film_again() -> Value {
    json!({
        "kind": "film", "name": "Saltmarsh", "year": 2020, "ids": {"tmdb_id": FILM},
        "release_name": LOW,
    })
}

/// BEHAVIORS.md 4.8: a pick reopens a canceled film's one request, asked again through
/// `title_create` or, though a canceled Want's own search answers `canceled`, `title_set_pick`.
#[tokio::test(start_paused = true)]
async fn a_pick_reopens_a_canceled_film_and_takes_it() {
    for operation in ["title_create", "title_set_pick"] {
        let start = now();
        let (h, title_id) = Harness::canceled_film(start).await;
        h.tracker.find(vec![release(BEST), release(LOW)]);
        if operation == "title_create" {
            let again = h.call(operation, film_again()).await;
            assert_eq!(again["picked"], true, "{operation}: {again:#}");
        } else {
            let picked = json!({ "title_id": title_id, "release_name": LOW });
            let answer = h.call(operation, picked).await;
            assert_eq!(
                answer["not_searched"],
                Value::Null,
                "{operation}: {answer:#}"
            );
        }
        h.run(start + 4 * MINUTE).await;
        assert_eq!(h.taken(), [LOW], "{operation}");
    }
}

/// An agent asks again for a show it has, naming a pack for the season the Want leaves out.
#[tokio::test(start_paused = true)]
async fn title_create_naming_a_season_the_want_leaves_out_takes_that_pack() {
    let start = now();
    let h = Harness::season_1_running(start).await;
    let again = h.call("title_create", show_again(S2)).await;
    assert_eq!(again["picked"], true, "{again:#}");
    h.minutes(start, 3..6).await;
    assert_eq!(h.taken(), [S1, S2]);
}

/// The words "a download is already running" come only when one is.
#[tokio::test(start_paused = true)]
async fn title_create_naming_a_season_a_download_holds_says_it_is_running() {
    let h = Harness::season_1_running(now()).await;
    let error = h
        .try_call("title_create", show_again(S1))
        .await
        .unwrap_err();
    assert_eq!(error.kind, ErrorKind::Conflict, "{error:?}");
    let running = "a download is already running for it";
    assert!(error.message.ends_with(running), "{error:?}");
}

/// Reopened, a canceled film is judged like any other: a name no Tracker lists, while
/// another Release is listed, is refused.
#[tokio::test(start_paused = true)]
async fn title_create_naming_what_no_tracker_lists_for_a_canceled_film_is_refused() {
    let start = now();
    let (h, _) = Harness::canceled_film(start).await;
    h.tracker.find(vec![release(BEST)]);
    let error = h.try_call("title_create", film_again()).await.unwrap_err();
    assert_eq!(error.kind, ErrorKind::NotFound, "{error:?}");
    h.run(start + 4 * MINUTE).await;
    assert!(h.taken().is_empty());
}
