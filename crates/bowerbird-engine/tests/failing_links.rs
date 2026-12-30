//! BEHAVIORS.md 5.2: a Release whose link fails is refused on its Tracker alone, never while
//! the Tracker itself fails, and until that Tracker hands over a link.
#![allow(clippy::unwrap_used, reason = "tests")]

use std::sync::Arc;
use std::time::Duration;

use bowerbird_core::fake::{FakeFeed, torrent_of};
use bowerbird_core::id::TitleId;
use bowerbird_core::plugin::FailingCause;
use bowerbird_core::{ErrorKind, OperationError, PartState, Release};
use serde_json::json;

use crate::common::{self, Rig, World, levels, now, release_from};

const MINUTE: i64 = 60;
const HOUR: i64 = 3_600;
const BEST: &str = "Quiet.Harbor.2021.2160p.BluRay.x265-A";
const NEXT: &str = "Quiet.Harbor.2021.1080p.BluRay.x264-B";
const OTHER: &str = "Glass.Orchard.2019.1080p.WEB-DL.x265-A";

/// A missing film searched for on the Trackers `a` and `b`.
struct Links {
    rig: Rig,
    a: Arc<FakeFeed>,
    b: Arc<FakeFeed>,
    film: TitleId,
    start: i64,
}

impl Links {
    async fn new(on_a: &[&str], on_b: &[&str]) -> Self {
        let listing = |tracker: &str, names: &[&str]| {
            FakeFeed::finding(
                names
                    .iter()
                    .map(|name| release_from(tracker, name))
                    .collect(),
            )
        };
        let (a, b) = (listing("a", on_a), listing("b", on_b));
        let profile = json!({ "p": levels(&["2160p", "1080p"]) });
        let rig = Rig::with(World::new(), profile, |plugins| {
            plugins.indexers = common::indexers(vec![("a", a.clone()), ("b", b.clone())]);
        });
        let missing = PartState::Missing;
        let (want, _) = rig
            .matched_film("Quiet Harbor", 2021, "p", missing, None)
            .await;
        let links = Self {
            rig,
            a,
            b,
            film: want.title.id,
            start: now(),
        };
        links.search().await;
        links
    }

    async fn search(&self) {
        let searched = self.rig.engine.search_title(self.film.clone()).await;
        searched.unwrap();
    }

    fn link_fails(&self, error: Option<OperationError>) {
        *self.a.link_error.lock().unwrap() = error;
    }

    /// The worker's rounds `seconds` after the start.
    async fn at(&self, seconds: i64) {
        for _ in 0..3 {
            self.rig.pace(self.start + seconds).await;
        }
    }

    fn asked_of_a(&self) -> usize {
        self.a.fetched.lock().unwrap().len()
    }

    /// The Release names the film's Refused list holds.
    async fn refused(&self) -> Vec<String> {
        let input = json!({ "title_id": self.film });
        let listed = self.rig.call("title_list_refusals", input).await;
        (listed["refusals"].as_array().unwrap().iter())
            .map(|refusal| refusal["release_name"].as_str().unwrap().to_owned())
            .collect()
    }

    /// Another film is sent from `a`, whose links work again.
    async fn a_hands_over_a_link(&self, name: &str, year: u16, release: &str, seconds: i64) {
        self.link_fails(None);
        self.a.find(vec![release_from("a", release)]);
        let missing = PartState::Missing;
        let (want, _) = (self.rig)
            .matched_film(name, year, "p", missing, None)
            .await;
        self.rig.engine.search_title(want.title.id).await.unwrap();
        self.at(seconds).await;
        assert!(self.rig.taken().contains(&release.to_owned()), "{release}");
        self.a.find(vec![release_from("a", BEST)]);
    }
}

fn silent() -> OperationError {
    OperationError::new(ErrorKind::Unavailable, "no answer")
}

fn gone() -> OperationError {
    OperationError::new(
        ErrorKind::InvalidInput,
        "the tracker refused the link: HTTP 404",
    )
}

#[tokio::test]
async fn a_link_that_keeps_failing_refuses_its_release_at_the_fifth_try() {
    let links = Links::new(&[BEST], &[NEXT]).await;
    links.link_fails(Some(silent()));
    for (minutes, tries) in [
        (0, 1),
        (9, 1),
        (10, 2),
        (29, 2),
        (30, 3),
        (69, 3),
        (70, 4),
        (149, 4),
    ] {
        links.at(minutes * MINUTE).await;
        assert_eq!(links.asked_of_a(), tries, "{minutes} minutes in");
        assert_eq!(links.rig.taken(), [""; 0], "{minutes} minutes in");
    }
    links.at(150 * MINUTE).await;
    assert_eq!(links.asked_of_a(), 5);
    assert_eq!(links.rig.taken(), [NEXT]);
    assert_eq!(links.refused().await, [BEST]);
}

#[tokio::test]
async fn a_link_tried_while_its_tracker_fails_refuses_nothing() {
    let mut paused = silent();
    paused.retry_after = Some(Duration::from_secs(600));
    let out_of_step = silent().indexer_failing(FailingCause::Changed);
    for (case, link, down) in [
        ("the Tracker does not answer", silent(), true),
        ("it asked for a pause", paused, false),
        ("its Adapter does not understand it", out_of_step, false),
    ] {
        let links = Links::new(&[BEST], &[NEXT]).await;
        links.link_fails(Some(link));
        links.at(0).await;
        *links.a.down.lock().unwrap() = down;
        for hour in 1..72 {
            links.rig.engine.follow(links.start + hour * HOUR).await;
            links.at(hour * HOUR).await;
        }
        assert_eq!(links.rig.taken(), [""; 0], "{case}");
        assert_eq!(links.refused().await, [""; 0], "{case}");

        links.link_fails(None);
        *links.a.down.lock().unwrap() = false;
        links.rig.engine.follow(links.start + 73 * HOUR).await;
        links.at(73 * HOUR).await;
        assert_eq!(links.rig.taken(), [BEST], "{case}: back");
    }
}

/// `a` lists the name with more seeders, so it is chosen first.
#[tokio::test]
async fn a_failed_link_refuses_the_name_on_its_tracker_alone() {
    let listed = torrent_of("listed.mkv", b"listed");
    let hashes = bowerbird_core::TorrentHashes::of(&listed.0).unwrap();
    for wrong_file in [false, true] {
        let links = Links::new(&[], &[BEST]).await;
        links.a.find(vec![Release {
            seeders: Some(5_000),
            info_hash: wrong_file.then(|| hashes.best().clone()),
            ..release_from("a", BEST)
        }]);
        if wrong_file {
            let other = torrent_of("other.mkv", b"other");
            let mut torrents = links.a.torrents.lock().unwrap();
            torrents.insert(BEST.to_owned(), other);
        } else {
            links.link_fails(Some(gone()));
        }
        links.at(0).await;
        assert_eq!(links.asked_of_a(), 1, "wrong file: {wrong_file}");
        assert_eq!(links.b.fetched.lock().unwrap().len(), 1);
        assert_eq!(links.rig.taken(), [BEST], "wrong file: {wrong_file}");
        assert_eq!(links.refused().await, [BEST], "wrong file: {wrong_file}");
    }
}

#[tokio::test]
async fn a_failed_link_is_tried_once_more_after_its_tracker_hands_over_another() {
    let links = Links::new(&[BEST], &[]).await;
    links.link_fails(Some(gone()));
    links.at(0).await;
    links.search().await;
    links.at(MINUTE).await;
    assert_eq!(links.asked_of_a(), 1, "refused");
    assert_eq!(links.refused().await, [BEST]);

    let again = links.a_hands_over_a_link("Glass Orchard", 2019, OTHER, 2 * MINUTE);
    again.await;
    assert_eq!(links.refused().await, [""; 0]);
    links.link_fails(Some(gone()));
    links.search().await;
    links.at(3 * MINUTE).await;
    assert_eq!(links.asked_of_a(), 3, "asked once more");
    assert_eq!(links.refused().await, [BEST]);

    let third = "Paper.Lantern.2018.1080p.WEB-DL.x265-A";
    let again = links.a_hands_over_a_link("Paper Lantern", 2018, third, 4 * MINUTE);
    again.await;
    links.search().await;
    links.at(5 * MINUTE).await;
    assert_eq!(links.refused().await, [BEST], "stays refused");
    assert_eq!(links.rig.taken(), [OTHER, third]);

    let input = json!({ "title_id": links.film });
    let forgotten = links.rig.call("title_clear_refusals", input).await;
    assert_eq!(forgotten["cleared"], 1);
    links.at(6 * MINUTE).await;
    assert_eq!(links.rig.taken(), [OTHER, third, BEST]);
}

/// Text of a Tracker reaches an agent with nothing hidden in it.
#[tokio::test]
async fn an_agent_reads_no_hidden_text_of_a_tracker() {
    let hidden: String = ('a'..='z')
        .filter_map(|c| char::from_u32(0xe0000 + u32::from(c)))
        .collect();
    let links = Links::new(&[BEST], &[]).await;
    let failure = OperationError::new(ErrorKind::InvalidInput, format!("Sorry{hidden}"));
    links.link_fails(Some(failure));
    links.at(0).await;
    let film = json!({ "title_id": links.film });
    for operation in ["title_list_releases", "title_list_refusals", "title_read"] {
        let registry = links.rig.registry();
        let answer = registry
            .call(common::agent(), operation, film.clone())
            .await;
        let answer = answer.unwrap().to_string();
        assert!(answer.contains("Sorry"), "{operation}: {answer}");
        assert!(!answer.contains(&hidden), "{operation}");
    }
}
