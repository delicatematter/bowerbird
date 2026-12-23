//! Ten episodes of one season. Held and wanting better, a search you ask for (`want_search`) or a
//! new Profile asks for the season once (#1645). Missing, the backlog search does too, then asks
//! alone, at its own pace, for each episode that season search left (BEHAVIORS.md 3.4). A restart
//! repeats none of these searches (#1784).
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

use crate::common;

use std::ops::Deref;
use std::sync::Arc;

use bowerbird_core::PartState;
use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::{PartId, TitleId};
use bowerbird_wants::want;
use common::{Answering, Rig, World, levels, now, unsized_release};
use futures::FutureExt as _;
use serde_json::json;

const MINUTE: i64 = 60;
const HOUR: i64 = 60 * MINUTE;
const EPISODES: u32 = 10;
const FULL: &str = "Quiet.Harbor.S01.2160p.WEB-DL-X";
/// All but the last two episodes.
const MOST: &str = "Quiet.Harbor.S01E01-08.2160p.WEB-DL-X";

/// The season and episode of a search.
type Asked = (Option<u32>, Option<u32>);

/// The season, then the two [`MOST`] left, each alone: the season just asked is not asked again
/// (#2787).
const ASKED: [Asked; 3] = [(Some(1), None), (Some(1), Some(9)), (Some(1), Some(10))];

struct Harness {
    rig: Rig,
    tracker: Arc<Answering>,
    title_id: TitleId,
    parts: Vec<PartId>,
}

impl Deref for Harness {
    type Target = Rig;

    fn deref(&self) -> &Rig {
        &self.rig
    }
}

impl Harness {
    /// Season 1 of a show, its ten episodes held at 1080p under `profile`: `uhd` wants 2160p,
    /// `hd` nothing better than 1080p. The Tracker, its Feed empty, finds
    /// `pack` by a season search and nothing by an episode's, as a site that lists a season pack
    /// under the season alone.
    async fn new(pack: &str, profile: &str) -> Self {
        Self::of(pack, profile, true).await
    }

    /// [`Harness::new`], the episodes missing, as an Import found them: due a day later.
    async fn missing(pack: &str) -> Self {
        Self::of(pack, "uhd", false).await
    }

    async fn of(pack: &str, profile: &str, held: bool) -> Self {
        let pack = unsized_release(pack);
        let tracker = Answering::over(FakeFeed::new(true), move |query| {
            let found = query.number.is_none().then(|| pack.clone());
            futures::future::ready(Ok(found.into_iter().collect())).boxed()
        });
        let world = World::with_media_paths(|dir| vec![("shows", dir.join("shows"))]);
        let profiles = json!({ "uhd": levels(&["2160p", "1080p"]), "hd": levels(&["1080p"]) });
        let rig = Rig::with(world, profiles, |plugins| {
            plugins.indexers = common::indexers(vec![("tracker", tracker.clone())]);
        });
        let episodes: Vec<(u32, u32)> = (1..=EPISODES).map(|number| (1, number)).collect();
        let shown = rig
            .matched_show("Quiet Harbor", 2024, profile, &episodes, Some(60))
            .await;
        let title_id = shown.title.id;
        let id = title_id.clone();
        let parts = rig
            .store
            .call(move |c| {
                let parts = want::parts(c, &id)?;
                if !held {
                    want::found_missing(c, parts.iter().map(|part| &part.id))?;
                }
                for part in parts.iter().filter(|_| held) {
                    want::set_part_state(c, &part.id, PartState::Available)?;
                    let number = part.number.unwrap();
                    let path = format!("Quiet Harbor (2024)/Season 01/S01E{number:02}.mkv");
                    let quality = r#"{"source":"web_dl","resolution":"1080p","modifier":null}"#;
                    common::hold(c, &part.id, "shows", &path, 1000, quality)?;
                }
                Ok(parts.into_iter().map(|part| part.id).collect())
            })
            .await
            .unwrap();
        Self {
            rig,
            tracker,
            title_id,
            parts,
        }
    }

    /// The app stops and starts again on the same folder: a new store and Engine. The
    /// Tracker is outside the app and keeps what it was asked.
    fn restart(&mut self) {
        self.rig.world.store = bowerbird_wants::testing::store(self.rig.dir.path());
        self.rig.restart();
    }

    /// `(season, number)` of each search, in order.
    fn asked(&self) -> Vec<Asked> {
        let asked = self.tracker.asked().into_iter();
        asked.map(|query| (query.season, query.number)).collect()
    }

    /// How many calls the Tracker has had after each five minutes of `minutes`, from `start`.
    async fn calls(&self, start: i64, minutes: std::ops::Range<i64>) -> Vec<usize> {
        let mut calls = Vec::new();
        for minute in minutes.step_by(5) {
            self.pace(start + minute * MINUTE).await;
            calls.push(self.asked().len());
        }
        calls
    }

    /// The backlog search at its own spacing for `hours`, from `start`.
    async fn backlog_search(&self, start: i64, hours: i64) {
        for at in (0..hours * HOUR).step_by(15 * 60) {
            self.pace(start + at).await;
        }
    }

    /// The Parts the Job that took `release` holds.
    async fn held_by(&self, release: &str) -> Vec<PartId> {
        let release = release.to_owned();
        let mut held: Vec<PartId> = self
            .store
            .call(move |c| {
                let mut statement = c.prepare(
                    "SELECT job_part.part_id FROM job_part JOIN job ON job.id = job_part.job_id
                     WHERE json_extract(job.body, '$.release.name') = ?1",
                )?;
                let rows = statement.query_map([release], |r| r.get::<_, PartId>(0))?;
                Ok(rows.collect::<Result<Vec<_>, _>>()?)
            })
            .await
            .unwrap();
        held.sort();
        held
    }
}

/// No timer searches them; a search a person asks for is one season search and one pick for all
/// ten.
#[tokio::test(start_paused = true)]
async fn ten_held_episodes_wanting_better_are_one_season_search_once_asked_for() {
    let h = Harness::new(FULL, "uhd").await;
    let start = now();
    h.backlog_search(start, 6).await;
    assert_eq!(h.asked(), [], "not asked for");

    h.call("want_search", json!({ "title_id": h.title_id }))
        .await;
    h.backlog_search(start + 6 * HOUR, 6).await;
    assert_eq!(h.asked(), [(Some(1), None)]);
    assert_eq!(h.taken(), [FULL]);
    let mut all = h.parts.clone();
    all.sort();
    assert_eq!(h.held_by(FULL).await, all);
}

/// Missing episodes the season's pack leaves are searched alone. Held ones, searched for under a
/// new Profile, wait for a Feed.
#[tokio::test(start_paused = true)]
async fn missing_episodes_a_season_search_leaves_are_then_searched_alone_and_held_ones_are_not() {
    for (held, asked) in [(false, &ASKED[..]), (true, &ASKED[..1])] {
        let h = if held {
            let h = Harness::new(MOST, "hd").await;
            let input = json!({ "title_id": h.title_id, "profile_id": "uhd" });
            h.call("title_set", input).await;
            h
        } else {
            Harness::missing(MOST).await
        };
        h.backlog_search(now() + 25 * HOUR, 6).await;
        assert_eq!(h.asked(), asked, "held: {held}");
        assert_eq!(h.taken(), [MOST], "held: {held}");
        assert_eq!(h.held_by(MOST).await.len(), 8, "held: {held}");
    }
}

/// #3115: while the backlog search hurries after a gap in a Feed, a search every two
/// minutes, the ten episodes a season search left are still asked one per usual spacing.
/// The season holds only a 720p pack, which fits no Level.
#[tokio::test(start_paused = true)]
async fn while_hurrying_after_a_gap_the_episodes_a_season_left_keep_the_usual_pace() {
    let h = Harness::missing("Quiet.Harbor.S01.720p.WEB-DL-X").await;
    let start = now() + 25 * HOUR;
    h.engine.follow(start).await;
    let opened = bowerbird_core::date::timestamp(start);
    (h.store)
        .call(move |c| {
            c.execute(
                "UPDATE feed SET body = json_set(body, '$.row.gap_opened_at', ?1)",
                [&opened],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    let mut asked_at = Vec::new();
    for minute in 0..160 {
        let before = h.asked().len();
        h.pace(start + minute * MINUTE).await;
        if h.asked().len() > before {
            asked_at.push(minute);
        }
    }
    let alone = (1..=EPISODES).map(|number| (Some(1), Some(number)));
    let asked: Vec<_> = std::iter::once((Some(1), None)).chain(alone).collect();
    assert_eq!(h.asked(), asked, "the season, then each episode alone");
    let usual: Vec<i64> = (0..=10).map(|n| n * 15).collect();
    assert_eq!(asked_at, usual, "the usual 15 minutes apart, not 2");
}

/// Restarted ten minutes in, between the season search and the first episode it left, the
/// backlog search asks the Tracker what it asks with no restart, at the same times (#1784).
#[tokio::test(start_paused = true)]
async fn a_restart_repeats_no_backlog_search() {
    let start = now() + 25 * HOUR;
    let kept = Harness::missing(MOST).await;
    let unbroken = kept.calls(start, 0..6 * 60).await;
    let mut h = Harness::missing(MOST).await;
    let mut calls = h.calls(start, 0..10).await;
    h.restart();
    calls.extend(h.calls(start, 10..6 * 60).await);
    assert_eq!(calls, unbroken);
    assert_eq!(h.asked(), ASKED, "the season once, then the two it left");
}
