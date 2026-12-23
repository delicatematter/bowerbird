//! BEHAVIORS.md 3.35 (#2763): a season numbered by year is named `S1933` by its Releases,
//! never `S1933E23`, so it is asked for as a season only. The one missing episode of
//! an ordinary season is asked for alone (3.4).
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

use crate::common;

use bowerbird_core::fake::FakeFeed;
use common::{Rig, World, hd, now, unsized_release};

const HOUR: i64 = 3600;

/// The first search, and none after it for more than a day.
#[tokio::test(start_paused = true)]
async fn a_year_season_is_asked_as_the_season_only_and_an_ordinary_ones_single_episode_alone_too() {
    let pack = "Paper.Parade.S1933.1080p.WEB-DL-GRP";
    let season = |season| (Some(season), None);
    for (case, missing, found, asked) in [
        (
            "one episode of 1933",
            &[(1933, 22)][..],
            &[][..],
            vec![season(1933)],
        ),
        (
            "three episodes of 1933",
            &[(1933, 21), (1933, 22), (1933, 23)],
            &[],
            vec![season(1933)],
        ),
        (
            "three episodes of season 12",
            &[(12, 1), (12, 2), (12, 3)],
            &[],
            vec![season(12)],
        ),
        (
            // The episode finds nothing, so its season is asked too.
            "one episode of season 12",
            &[(12, 1)],
            &[],
            vec![(Some(12), Some(1)), season(12)],
        ),
        (
            "1933 with its pack out",
            &[(1933, 21), (1933, 22), (1933, 23)],
            &[pack],
            vec![season(1933)],
        ),
    ] {
        let world = World::with_media_paths(|dir| vec![("shows", dir.join("shows"))]);
        let tracker = FakeFeed::finding(found.iter().map(|name| unsized_release(name)).collect());
        let rig = Rig::with(world, hd(), |plugins| {
            plugins.indexers = common::indexers(vec![("tracker", tracker.clone())]);
        });
        rig.matched_show("Paper Parade", 1931, "hd", missing, Some(7))
            .await;
        let start = now();
        for at in (0..27 * HOUR).step_by(15 * 60) {
            rig.pace(start + at).await;
        }
        let queries: Vec<_> = (tracker.queries().into_iter())
            .map(|query| (query.season, query.number))
            .collect();
        assert_eq!(queries, asked, "{case}");
        assert_eq!(rig.taken(), found, "{case}");
    }
}
