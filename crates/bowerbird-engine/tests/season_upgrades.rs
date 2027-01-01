//! Ten episodes of one season. A search you ask for (`title_search`) or a new Profile asks for
//! the season once, and what it leaves waits for a Feed (BEHAVIORS.md 3.4).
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

const HOUR: i64 = 60 * 60;
const EPISODES: u32 = 10;
const FULL: &str = "Quiet.Harbor.S01.2160p.WEB-DL-X";
/// All but the last two episodes.
const MOST: &str = "Quiet.Harbor.S01E01-08.2160p.WEB-DL-X";

/// The season and episode of a search.
type Asked = (Option<u32>, Option<u32>);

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

    /// [`Harness::new`], the episodes missing, as an Import found them: none is due.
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
                    let quality = r#"{"source":"web_dl","resolution":"1080p","modifier":null,"three_d":false,"interlaced":false}"#;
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

    /// `(season, number)` of each search, in order.
    fn asked(&self) -> Vec<Asked> {
        let asked = self.tracker.asked().into_iter();
        asked.map(|query| (query.season, query.number)).collect()
    }

    /// The worker for `hours`, from `start`.
    async fn search_for(&self, start: i64, hours: i64) {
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
    h.search_for(start, 6).await;
    assert_eq!(h.asked(), [], "not asked for");

    h.call("title_search", json!({ "title_id": h.title_id }))
        .await;
    h.search_for(start + 6 * HOUR, 6).await;
    assert_eq!(h.asked(), [(Some(1), None)]);
    assert_eq!(h.taken(), [FULL]);
    let mut all = h.parts.clone();
    all.sort();
    assert_eq!(h.held_by(FULL).await, all);
}

/// Episodes the season's pack leaves, missing ones asked for or held ones under a new Profile,
/// are not searched one by one: they wait for a Feed (one search a season).
#[tokio::test(start_paused = true)]
async fn episodes_a_season_search_leaves_wait_for_a_feed() {
    for held in [false, true] {
        let h = if held {
            let h = Harness::new(MOST, "hd").await;
            let input = json!({ "title_id": h.title_id, "profile_id": "uhd" });
            h.call("title_set_profile", input).await;
            h
        } else {
            let h = Harness::missing(MOST).await;
            h.call("title_search", json!({ "title_id": h.title_id }))
                .await;
            h
        };
        h.search_for(now(), 48).await;
        assert_eq!(h.asked(), [(Some(1), None)], "held: {held}");
        assert_eq!(h.taken(), [MOST], "held: {held}");
        assert_eq!(h.held_by(MOST).await.len(), 8, "held: {held}");
    }
}
