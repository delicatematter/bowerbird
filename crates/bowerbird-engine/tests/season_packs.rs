//! Season packs against single episodes (#325): a full season wins, but never for one
//! missing episode. Each case is a scripted run of Releases through the Feed, and through
//! search where that differs, on a clock the tests move.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

mod common;

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::fake::FakeMetadataSource;
use bowerbird_core::id::{ProfileId, WantId};
use bowerbird_core::plugin::{
    ClientDownloadId, DownloadFile, PartMetadata, ReleaseDates, ShowStatus, TitleMetadata,
};
use bowerbird_core::{
    ExternalIds, Kind, PartNumber, PartState, Release, Scope, Selection, WantDetail, WantState,
};
use bowerbird_engine::{Engine, Plugins};
use bowerbird_rules::Profiles;
use bowerbird_wants::want::{self, NewWant};
use common::World;
use serde_json::{Value, json};

const MINUTE: i64 = 60;

/// One thing that happens, in order.
#[derive(Debug, Clone, Copy)]
enum Step {
    /// The Release shows up in the Feed; a Download it starts finishes and is placed.
    Feed(&'static str),
    /// Several show up in one poll of the Feed; Downloads finish.
    FeedTogether(&'static [&'static str]),
    /// It shows up in the Feed; a Download it starts is left running.
    FeedRunning(&'static str),
    /// Every running Download finishes and is placed.
    Finish,
    /// `want_search` finds these; Downloads finish.
    Search(&'static [&'static str]),
    /// A new Engine over the same store.
    Restart,
    /// The source stops listing this episode; the show is refreshed.
    Unlist(u32),
}

use Step::{Feed, FeedRunning, FeedTogether, Finish, Restart, Search, Unlist};

/// A season of Severance wanted with future episodes, under a Profile of 1080p web, then
/// 720p web. Release names leave out `Severance.` and `.WEB-DL-X`: `S10E01.1080p`.
#[derive(Default)]
struct Script {
    /// Episodes in season 10.
    episodes: u32,
    /// Episodes not aired yet.
    unaired: &'static [u32],
    /// Episodes the source lists with no air date.
    undated: &'static [u32],
    /// The source says the show ended.
    ended: bool,
    /// Only these episodes are wanted; empty wants all.
    wanted: &'static [u32],
    /// Season 0 has one special, outside the Want: specials are not asked for by default.
    special: bool,
    /// Episodes in the Library before the script, placed from 1080p singles.
    held: &'static [u32],
    steps: &'static [Step],
    /// What is downloaded, in order.
    taken: &'static [&'static str],
    /// The Profile's `choose_after`; empty is `0s`.
    choose_after: &'static str,
    /// The Scope takes no episode announced later, so the Want is done once all are held.
    closed: bool,
}

/// The example of #325: five episodes; 1, 2, 4, 3, the full season, then 5.
const OPERATORS_EXAMPLE: &[Step] = &[
    Feed("S10E01.1080p"),
    Feed("S10E02.1080p"),
    Feed("S10E04.1080p"),
    Feed("S10E03.1080p"),
    Feed("S10.1080p"),
    Feed("S10E05.1080p"),
];

const SINGLES: &[&str] = &[
    "S10E01.1080p",
    "S10E02.1080p",
    "S10E04.1080p",
    "S10E03.1080p",
    "S10E05.1080p",
];

#[tokio::test]
async fn five_singles_beat_the_pack() {
    let library = Script {
        episodes: 5,
        steps: OPERATORS_EXAMPLE,
        taken: SINGLES,
        ..Script::default()
    }
    .run()
    .await;
    assert_eq!(library.available, 5, "five files, one per episode");
    assert_eq!(library.state, Some(WantState::MayReturn), "everything held");
}

#[tokio::test]
async fn a_pack_first_takes_the_season_and_no_single_after() {
    Script {
        episodes: 5,
        steps: &[Feed("S10.1080p"), Feed("S10E01.1080p"), Feed("S10E03.720p")],
        taken: &["S10.1080p"],
        ..Script::default()
    }
    .run()
    .await;
}

#[tokio::test]
async fn a_pack_with_two_missing_fills_them_and_keeps_the_rest() {
    let library = Script {
        episodes: 5,
        held: &[1, 2, 3],
        steps: &[Feed("S10.1080p"), Feed("S10E05.1080p")],
        taken: &["S10.1080p"],
        ..Script::default()
    }
    .run()
    .await;
    assert_eq!(library.available, 5, "three kept, two from the pack");
}

#[tokio::test]
async fn a_search_for_two_missing_takes_the_pack() {
    let library = Script {
        episodes: 5,
        held: &[1, 2, 3],
        steps: &[Search(&["S10.1080p"])],
        taken: &["S10.1080p"],
        ..Script::default()
    }
    .run()
    .await;
    assert_eq!(library.available, 5, "one Job searched the season for both");
}

#[tokio::test]
async fn a_pack_with_nothing_missing_is_not_taken_at_the_same_level() {
    Script {
        episodes: 3,
        held: &[1, 2, 3],
        steps: &[Feed("S10.1080p")],
        ..Script::default()
    }
    .run()
    .await;
}

#[tokio::test]
async fn three_of_five_missing_take_the_pack() {
    Script {
        episodes: 5,
        steps: &[
            Feed("S10E01.1080p"),
            Feed("S10E02.1080p"),
            Feed("S10.1080p"),
            Feed("S10E05.1080p"),
        ],
        taken: &["S10E01.1080p", "S10E02.1080p", "S10.1080p"],
        ..Script::default()
    }
    .run()
    .await;
}

#[tokio::test]
async fn episodes_out_of_order_and_repeated_are_taken_once() {
    Script {
        episodes: 3,
        steps: &[
            Feed("S10E03.1080p"),
            Feed("S10E01.1080p"),
            Feed("S10E03.1080p.PROPER"),
            Feed("S10E01.1080p"),
            Feed("S10E02.1080p"),
            Feed("S10.1080p"),
        ],
        taken: &["S10E03.1080p", "S10E01.1080p", "S10E02.1080p"],
        ..Script::default()
    }
    .run()
    .await;
}

#[tokio::test]
async fn of_two_packs_the_better_level_wins() {
    // In one poll: ranked together.
    Script {
        episodes: 3,
        steps: &[FeedTogether(&["S10.720p", "S10.1080p"])],
        taken: &["S10.1080p"],
        ..Script::default()
    }
    .run()
    .await;
    // One after the other: the second is not better than the first's files.
    Script {
        episodes: 3,
        steps: &[Feed("S10.1080p"), Feed("S10.720p")],
        taken: &["S10.1080p"],
        ..Script::default()
    }
    .run()
    .await;
    // 720p is the lower Level, so the 1080p pack upgrades all three.
    Script {
        episodes: 3,
        steps: &[Feed("S10.720p"), Feed("S10.1080p")],
        taken: &["S10.720p", "S10.1080p"],
        ..Script::default()
    }
    .run()
    .await;
}

/// The pack is taken first. Once it is placed, the singles its Job kept are judged against
/// its files, and each upgrades its episode a Level (#1469). The singles' Jobs start in no
/// fixed order.
#[tokio::test]
async fn a_pack_of_a_lower_level_beats_singles_of_a_higher() {
    const RELEASES: &[&str] = &["S10E01.1080p", "S10.720p", "S10E02.1080p", "S10E03.1080p"];
    // Through search: the whole season is one Job, which asks for the season.
    for steps in [&[FeedTogether(RELEASES)], &[Search(RELEASES)]] {
        let mut run = Script {
            episodes: 3,
            steps,
            ..Script::default()
        }
        .start()
        .await;
        run.play().await;
        let taken = run.taken();
        assert_eq!(
            taken.first().map(String::as_str),
            Some("S10.720p"),
            "{steps:?}"
        );
        let singles: BTreeSet<&str> = taken[1..].iter().map(String::as_str).collect();
        let want = BTreeSet::from(["S10E01.1080p", "S10E02.1080p", "S10E03.1080p"]);
        assert_eq!((taken.len(), singles), (4, want), "{steps:?}");
    }
}

#[tokio::test]
async fn a_pack_for_a_season_still_airing_is_not_taken() {
    Script {
        episodes: 5,
        unaired: &[5],
        steps: &[
            Feed("S10E01.1080p"),
            Feed("S10.1080p"),
            Feed("S10E02.1080p"),
        ],
        taken: &["S10E01.1080p", "S10E02.1080p"],
        ..Script::default()
    }
    .run()
    .await;
}

/// An ended show whose source lists one episode with no air date: only the pack is on
/// offer. The episode that never aired keeps no request open (1.6), and must not stop the
/// pack filling the four that did.
#[tokio::test]
async fn an_undated_episode_of_an_ended_show_does_not_block_the_pack() {
    let mut run = Script {
        episodes: 5,
        undated: &[5],
        ended: true,
        steps: &[Search(&["S10.1080p"])],
        ..Script::default()
    }
    .start()
    .await;
    run.play().await;
    if run.taken() != ["S10.1080p"] {
        panic!("{:?}: {}", run.taken(), run.missed().await);
    }
    assert_eq!(run.library().await.available, 4);
}

/// The same episode with no air date while the show still runs may yet air: the pack is
/// not taken (10.1).
#[tokio::test]
async fn an_undated_episode_of_a_running_show_blocks_the_pack() {
    let mut run = Script {
        episodes: 5,
        undated: &[5],
        steps: &[Search(&["S10.1080p"])],
        ..Script::default()
    }
    .start()
    .await;
    run.play().await;
    assert_eq!(run.taken(), Vec::<String>::new());
    let missed = run.missed().await;
    assert!(missed.contains("1 for other episodes"), "{missed}");
}

/// 6.10: an episode with no air date before one that aired has aired too. It is searched,
/// and does not block the pack.
#[tokio::test]
async fn an_undated_episode_before_an_aired_one_is_out_and_the_pack_is_taken() {
    let mut run = Script {
        episodes: 5,
        undated: &[3],
        steps: &[Search(&["S10.1080p"])],
        ..Script::default()
    }
    .start()
    .await;
    run.play().await;
    if run.taken() != ["S10.1080p"] {
        panic!("{:?}: {}", run.taken(), run.missed().await);
    }
    assert_eq!(run.library().await.available, 5);
}

/// An episode the source no longer lists keeps no request open (1.6): the pack fills the
/// four still listed and leaves it alone.
#[tokio::test]
async fn a_pack_leaves_an_episode_the_source_dropped_alone() {
    let library = Script {
        episodes: 5,
        steps: &[Unlist(5), Search(&["S10.1080p"])],
        taken: &["S10.1080p"],
        ..Script::default()
    }
    .run()
    .await;
    assert_eq!(library.available, 4);
}

/// 4.4: a pack that holds an episode left out of the Want is passed over, though nothing
/// else is on offer; singles of the wanted episodes are taken instead.
#[tokio::test]
async fn a_pack_holding_an_episode_left_out_is_never_taken() {
    let mut run = Script {
        episodes: 4,
        wanted: &[1, 2, 3],
        steps: &[Search(&["S10.1080p"])],
        ..Script::default()
    }
    .start()
    .await;
    run.play().await;
    assert_eq!(run.taken(), Vec::<String>::new());
    let missed = run.missed().await;
    assert!(missed.contains("1 for other episodes"), "{missed}");
    let mut run = Script {
        episodes: 4,
        wanted: &[1, 2, 3],
        steps: &[Search(&[
            "S10.1080p",
            "S10E01.720p",
            "S10E02.720p",
            "S10E03.720p",
        ])],
        ..Script::default()
    }
    .start()
    .await;
    run.play().await;
    let mut taken = run.taken();
    taken.sort();
    assert_eq!(taken, ["S10E01.720p", "S10E02.720p", "S10E03.720p"]);
    assert_eq!(run.library().await.available, 3);
}

#[tokio::test]
async fn a_file_of_two_episodes_is_taken_for_the_two_missing() {
    Script {
        episodes: 5,
        held: &[1, 2, 3],
        steps: &[Feed("S10E04E05.1080p"), Feed("S10.1080p")],
        taken: &["S10E04E05.1080p"],
        ..Script::default()
    }
    .run()
    .await;
}

#[tokio::test]
async fn a_pack_of_the_season_and_its_specials_holds_a_skipped_special() {
    Script {
        episodes: 3,
        special: true,
        steps: &[Feed("S00-S10.1080p"), Feed("S10.1080p")],
        taken: &["S10.1080p"],
        ..Script::default()
    }
    .run()
    .await;
}

#[tokio::test]
async fn a_restart_in_the_middle_changes_nothing() {
    Script {
        episodes: 5,
        steps: &[
            Feed("S10E01.1080p"),
            Feed("S10E02.1080p"),
            Feed("S10E04.1080p"),
            Restart,
            Feed("S10E03.1080p"),
            Feed("S10.1080p"),
            Restart,
            Feed("S10E05.1080p"),
        ],
        taken: SINGLES,
        ..Script::default()
    }
    .run()
    .await;
}

#[tokio::test]
async fn a_pack_while_a_single_downloads_leaves_it_and_fills_the_rest() {
    let library = Script {
        episodes: 5,
        held: &[1, 2],
        steps: &[FeedRunning("S10E03.1080p"), Feed("S10.1080p"), Finish],
        taken: &["S10E03.1080p", "S10.1080p"],
        ..Script::default()
    }
    .run()
    .await;
    assert_eq!(
        library.available, 5,
        "S10E03 from its single, S10E04-05 from the pack"
    );
    // One missing besides the one on its way: the pack waits.
    Script {
        episodes: 4,
        held: &[1, 2],
        steps: &[FeedRunning("S10E03.1080p"), Feed("S10.1080p"), Finish],
        taken: &["S10E03.1080p"],
        ..Script::default()
    }
    .run()
    .await;
}

/// Search, where the Feed's pick differs: an episode the backlog search looks for alone, whose only
/// Release is the pack, says why, and a person can take the pack by name.
#[tokio::test]
async fn the_only_release_a_full_season_is_said_and_a_pick_takes_it() {
    let mut run = Script {
        episodes: 5,
        held: &[1, 2, 3, 4],
        steps: &[Feed("S10.1080p"), Search(&["S10E01.1080p", "S10.1080p"])],
        ..Script::default()
    }
    .start()
    .await;
    run.play().await;
    let missed = run.missed().await;
    assert!(
        missed.starts_with("Only season packs, 1 episode missing"),
        "{missed}"
    );

    let jobs = run
        .call(
            "want_search",
            json!({"want_id": run.want_id, "release_name": name("S10.1080p")}),
        )
        .await;
    assert_eq!(jobs["jobs"].as_array().unwrap().len(), 1, "{jobs:#}");
    run.tick().await;
    run.finish().await;
    assert_eq!(run.taken(), ["S10.1080p"]);
    let library = run.library().await;
    assert_eq!(library.state, Some(WantState::MayReturn));
    assert_eq!(library.available, 5, "four kept, the fifth from the pack");
}

/// Every episode held at 720p; a search by hand for better starts one Job for the season
/// (#1645), which finds the 1080p pack that betters all three. It is downloaded once and
/// replaces each episode's file.
#[tokio::test]
async fn a_search_for_better_takes_the_pack_once() {
    let mut run = Script {
        episodes: 3,
        steps: &[
            Feed("S10E01.720p"),
            Feed("S10E02.720p"),
            Feed("S10E03.720p"),
        ],
        ..Script::default()
    }
    .start()
    .await;
    run.play().await;
    run.indexer.find(vec![release("S10.1080p")]);
    let asked = run
        .call("want_search", json!({"want_id": run.want_id}))
        .await;
    assert_eq!(
        asked["jobs"].as_array().unwrap().len(),
        1,
        "one for the season"
    );
    let searches = run.indexer.searches();
    for minute in 1..=30 {
        run.engine.tick_at(run.now + minute * MINUTE).await.unwrap();
    }
    run.finish().await;
    assert_eq!(
        run.searching().await,
        0,
        "no Job left searching after 30 minutes"
    );
    assert_eq!(run.indexer.searches() - searches, 1, "one search");
    assert_eq!(
        run.taken(),
        ["S10E01.720p", "S10E02.720p", "S10E03.720p", "S10.1080p"]
    );
    let live = run.live().await;
    assert_eq!(live.len(), 3, "{live:#?}");
    assert!(live.iter().all(|f| f.contains("1080p")), "{live:#?}");
}

const HELD_720P: &[Step] = &[
    Feed("S10E01.720p"),
    Feed("S10E02.720p"),
    Feed("S10E03.720p"),
];

/// The same through a Profile change: one Job for the season takes the pack.
#[tokio::test]
async fn a_profile_change_takes_the_better_pack_once() {
    let mut run = Script {
        episodes: 3,
        held: &[1, 2, 3],
        ..Script::default()
    }
    .start()
    .await;
    run.indexer.find(vec![release("S10.2160p")]);
    let set = json!({"want_id": run.want_id, "profile_id": "uhd"});
    let changed = run.call("want_set", set).await;
    assert_eq!(changed["jobs"].as_array().unwrap().len(), 1, "{changed:#}");
    run.half_an_hour().await;
    run.took_once(&[], "S10.2160p", 3).await;
}

/// The same through asking again for a done Want with a wider Scope, which reopens it.
#[tokio::test]
async fn a_done_want_asked_again_takes_the_better_pack_once() {
    let mut run = Script {
        episodes: 3,
        steps: HELD_720P,
        closed: true,
        ..Script::default()
    }
    .start()
    .await;
    run.play().await;
    assert_eq!(run.library().await.state, Some(WantState::Available));
    run.indexer.find(vec![release("S10.1080p")]);
    let again = json!({"kind": "show", "name": "Severance", "year": 2022,
                       "scope": {"selection": "all", "future": true}});
    let asked = run.call("want_add", again).await;
    assert!(
        asked["change"].as_str().unwrap().contains("searching"),
        "{asked:#}"
    );
    run.half_an_hour().await;
    run.took_once(
        &["S10E01.720p", "S10E02.720p", "S10E03.720p"],
        "S10.1080p",
        3,
    )
    .await;
}

/// A restart between the ask and the first tick changes nothing.
#[tokio::test]
async fn a_restart_after_asking_takes_the_pack_once() {
    let mut run = Script {
        episodes: 3,
        steps: HELD_720P,
        ..Script::default()
    }
    .start()
    .await;
    run.play().await;
    run.indexer.find(vec![release("S10.1080p")]);
    run.call("want_search", json!({"want_id": run.want_id}))
        .await;
    run.engine = run.restarted();
    run.half_an_hour().await;
    run.took_once(
        &["S10E01.720p", "S10E02.720p", "S10E03.720p"],
        "S10.1080p",
        3,
    )
    .await;
}

/// Two episodes held at 720p and two missing: a season Job for the missing beside one for
/// the held. The pack fills the two and betters the two.
#[tokio::test]
async fn a_season_job_beside_upgrades_takes_the_pack_once() {
    let mut run = Script {
        episodes: 4,
        steps: &[Feed("S10E01.720p"), Feed("S10E02.720p")],
        ..Script::default()
    }
    .start()
    .await;
    run.play().await;
    run.indexer.find(vec![release("S10.1080p")]);
    let asked = run
        .call("want_search", json!({"want_id": run.want_id}))
        .await;
    assert_eq!(asked["jobs"].as_array().unwrap().len(), 2, "{asked:#}");
    run.half_an_hour().await;
    run.took_once(&["S10E01.720p", "S10E02.720p"], "S10.1080p", 4)
        .await;
}

/// A streaming season drops at once: two singles in one poll, then the pack and the other
/// singles in the next, all within the hour the Profile collects for. The full season wins,
/// and it is downloaded once.
#[tokio::test]
async fn a_season_dropped_at_once_takes_the_pack_once() {
    let mut run = Script {
        episodes: 5,
        choose_after: "1h",
        ..Script::default()
    }
    .start()
    .await;
    run.feed(&["S10E01.1080p", "S10E02.1080p"]).await;
    run.feed(&["S10.1080p", "S10E03.1080p", "S10E04.1080p", "S10E05.1080p"])
        .await;
    for _ in 0..8 {
        run.now += 16 * MINUTE;
        run.engine.follow(run.now).await;
        run.engine.tick_at(run.now).await.unwrap();
        run.engine.tick_at(run.now).await.unwrap();
    }
    run.finish().await;
    let mut taken = run.taken();
    taken.dedup();
    assert_eq!(taken, ["S10.1080p"], "{:?}", run.taken());
    assert_eq!(run.library().await.available, 5);
}

/// The same with each Release in a poll of its own, and across a restart while the Jobs
/// collect.
#[tokio::test]
async fn a_season_arriving_one_by_one_takes_the_pack_once() {
    for restart in [false, true] {
        let mut run = Script {
            episodes: 3,
            choose_after: "1h",
            ..Script::default()
        }
        .start()
        .await;
        run.feed(&["S10E01.1080p"]).await;
        run.feed(&["S10E02.1080p"]).await;
        if restart {
            run.engine = run.restarted();
        }
        run.feed(&["S10.1080p"]).await;
        run.feed(&["S10E03.1080p"]).await;
        for _ in 0..4 {
            run.now += 16 * MINUTE;
            run.engine.follow(run.now).await;
            run.engine.tick_at(run.now).await.unwrap();
        }
        run.took_once(&[], "S10.1080p", 3).await;
    }
}

/// #1669: a 720p episode, a 1080p episode, then a 720p pack, each from a Feed while the
/// Jobs collect. The first Job chooses the pack and takes episode 2 from the Job still
/// waiting on the 1080p single. Once the pack is placed, that single betters episode 2.
#[tokio::test]
async fn a_pack_taking_an_episode_keeps_the_feeds_release_for_it() {
    let mut run = Script {
        episodes: 3,
        choose_after: "1h",
        ..Script::default()
    }
    .start()
    .await;
    run.feed(&["S10E01.720p"]).await;
    run.feed(&["S10E02.1080p"]).await;
    run.feed(&["S10.720p"]).await;
    for _ in 0..4 {
        run.now += 16 * MINUTE;
        run.engine.follow(run.now).await;
        run.engine.tick_at(run.now).await.unwrap();
    }
    run.finish().await;
    run.half_an_hour().await;
    run.finish().await;
    assert_eq!(run.taken(), ["S10.720p", "S10E02.1080p"]);
    let mut live = run.live().await;
    live.sort();
    assert_eq!(live.len(), 3, "{live:#?}");
    assert!(live[1].contains("S10E02 [WEBDL-1080p]"), "{live:#?}");
}

/// #1724: as above, but the Feed brings 21 packs, so the Job that chooses one already keeps
/// a full list of alternatives when it takes episode 2. The waiting Job's 1080p single still
/// betters episode 2 once a pack is placed.
#[tokio::test]
async fn a_pack_with_full_alternatives_keeps_the_feeds_release_it_takes() {
    let mut run = Script {
        episodes: 3,
        choose_after: "1h",
        ..Script::default()
    }
    .start()
    .await;
    run.feed(&["S10E01.720p"]).await;
    run.feed(&["S10E02.1080p"]).await;
    let packs: Vec<String> = (0..21).map(|n| format!("S10.720p.P{n:02}")).collect();
    run.feed(&packs.iter().map(String::as_str).collect::<Vec<_>>())
        .await;
    for _ in 0..4 {
        run.now += 16 * MINUTE;
        run.engine.follow(run.now).await;
        run.engine.tick_at(run.now).await.unwrap();
    }
    run.finish().await;
    run.half_an_hour().await;
    run.finish().await;
    let taken = run.taken();
    assert_eq!(taken.len(), 2, "{taken:?}");
    assert!(taken[0].starts_with("S10.720p"), "{taken:?}");
    assert_eq!(taken[1], "S10E02.1080p");
    let mut live = run.live().await;
    live.sort();
    assert_eq!(live.len(), 3, "{live:#?}");
    assert!(live[1].contains("S10E02 [WEBDL-1080p]"), "{live:#?}");
}

fn name(short: &str) -> String {
    format!("Severance.{short}.WEB-DL-X")
}

fn release(short: &str) -> Release {
    Release {
        bytes: None,
        ..common::release_from("tracker", &name(short))
    }
}

struct Run {
    world: World,
    indexer: Arc<FakeFeed>,
    engine: Engine,
    metadata: TitleMetadata,
    want_id: WantId,
    now: i64,
    /// Downloads finished so far, `fake-1` first.
    finished: usize,
    /// Downloads before the script: the held episodes.
    before: usize,
    steps: Vec<Step>,
    choose_after: &'static str,
}

impl std::ops::Deref for Run {
    type Target = World;

    fn deref(&self) -> &World {
        &self.world
    }
}

/// What the Library holds once a script ends: its available Parts, kept ones included.
struct Placed {
    available: usize,
    /// The Want's; `None` once it is gone.
    state: Option<WantState>,
}

impl Script {
    async fn run(self) -> Placed {
        let expected = self.taken;
        let mut run = self.start().await;
        run.play().await;
        assert_eq!(run.taken(), expected, "{:?}", run.steps);
        run.library().await
    }

    async fn start(self) -> Run {
        let air = |number: u32| ReleaseDates {
            air: (!self.undated.contains(&number)).then(|| {
                if self.unaired.contains(&number) {
                    "2099-01-01".into()
                } else {
                    format!("2026-01-{number:02}")
                }
            }),
            ..ReleaseDates::default()
        };
        let mut parts: Vec<PartMetadata> = (1..=self.episodes)
            .map(|number| PartMetadata {
                absolute: None,
                running_minutes: None,
                season: Some(10),
                number: Some(number),
                name: None,
                release_dates: air(number),
                tvdb_id: None,
            })
            .collect();
        if self.special {
            parts.insert(
                0,
                PartMetadata {
                    absolute: None,
                    running_minutes: None,
                    season: Some(0),
                    number: Some(1),
                    name: None,
                    release_dates: air(1),
                    tvdb_id: None,
                },
            );
        }
        let metadata = TitleMetadata {
            kind: Kind::Show,
            status: self.ended.then_some(ShowStatus::Ended),
            name: "Severance".into(),
            year: Some(2022),
            ids: ExternalIds {
                tmdb_id: Some(95_396),
                ..ExternalIds::default()
            },
            parts,
            poster: None,
            aliases: Vec::new(),
            original_name: None,
            overview: None,
            facts: Default::default(),
            orders: Vec::new(),
        };
        let world = World::with_media_paths(|dir| vec![("shows", dir.join("shows"))]);
        let indexer = FakeFeed::new(true);
        let engine = engine(&world, &indexer, &metadata, self.choose_after);
        let input = NewWant {
            kind: Kind::Show,
            name: "Severance".into(),
            year: Some(2022),
            ids: ExternalIds::default(),
            scope: Scope {
                selection: if self.wanted.is_empty() {
                    Selection::default()
                } else {
                    Selection::Chosen {
                        seasons: BTreeSet::new(),
                        parts: (self.wanted.iter())
                            .map(|&number| PartNumber { season: 10, number })
                            .collect(),
                        seasonless: false,
                    }
                },
                future: !self.closed,
                ..Scope::default()
            },
            profile_id: ProfileId::new("hd"),
        };
        let added_bus = world.bus.clone();
        let want = (world.store)
            .call(move |c| want::add(c, &added_bus, input, "local"))
            .await
            .unwrap();
        let mut run = Run {
            world,
            indexer,
            engine,
            metadata,
            want_id: want.id,
            now: bowerbird_core::date::now_seconds(),
            finished: 0,
            before: 0,
            steps: self.steps.to_vec(),
            choose_after: self.choose_after,
        };
        // Matched, and searched once as a new Want: nothing is out yet.
        run.engine.pace_at(run.now).await;
        run.tick().await;
        for &number in self.held {
            run.feed(&[&format!("S10E{number:02}.1080p.HELD")]).await;
            run.finish().await;
        }
        run.before = run.client.added().len();
        run
    }
}

/// Chosen at once unless `choose_after` says otherwise, so each tick here is one decision.
fn engine(
    world: &World,
    indexer: &Arc<FakeFeed>,
    metadata: &TitleMetadata,
    choose_after: &str,
) -> Engine {
    let plugins = Plugins {
        metadata_source: Arc::new(FakeMetadataSource {
            titles: vec![metadata.clone()],
        }),
        indexers: common::indexers(vec![("tracker", indexer.clone())]),
        profiles: profiles(choose_after),
        ..world.plugins()
    };
    world.engine(world.settings(), plugins)
}

fn profiles(choose_after: &str) -> Profiles {
    let choose_after = if choose_after.is_empty() {
        "0s"
    } else {
        choose_after
    };
    common::profiles(json!({
        "hd": {
            "levels": [{ "resolution": "1080p" }, { "resolution": "720p" }],
            "choose_after": choose_after,
        },
        "uhd": {
            "levels": [{ "resolution": "2160p" }, { "resolution": "1080p" }],
            "choose_after": choose_after,
        },
    }))
}

impl Run {
    fn restarted(&self) -> Engine {
        engine(
            &self.world,
            &self.indexer,
            &self.metadata,
            self.choose_after,
        )
    }

    async fn play(&mut self) {
        for step in self.steps.clone() {
            match step {
                Feed(short) => {
                    self.feed(&[short]).await;
                    self.finish().await;
                }
                FeedTogether(shorts) => {
                    self.feed(shorts).await;
                    self.finish().await;
                }
                FeedRunning(short) => self.feed(&[short]).await,
                Finish => self.finish().await,
                Search(shorts) => {
                    self.indexer
                        .find(shorts.iter().map(|short| release(short)).collect());
                    let want_id = self.want_id.clone();
                    self.engine.search(want_id).await.unwrap();
                    self.tick().await;
                    self.finish().await;
                }
                Restart => self.engine = self.restarted(),
                Unlist(number) => {
                    (self.metadata.parts).retain(|part| part.number != Some(number));
                    self.engine = self.restarted();
                    (self.engine)
                        .refresh_titles_since(bowerbird_core::date::now_seconds(), false)
                        .await
                        .unwrap();
                    self.engine.pace_at(self.now).await;
                    self.tick().await;
                }
            }
        }
    }

    /// Publishes the Releases, then polls once a Feed interval later.
    async fn feed(&mut self, shorts: &[&str]) {
        self.indexer
            .publish(shorts.iter().map(|short| release(short)));
        self.now += 16 * MINUTE;
        self.engine.follow(self.now).await;
        self.tick().await;
    }

    async fn tick(&self) {
        for _ in 0..3 {
            self.engine.tick().await.unwrap();
        }
    }

    /// Every Download added since the last finish completes, a file per episode it names.
    async fn finish(&mut self) {
        let added = self.client.added();
        for (index, release) in added.iter().enumerate().skip(self.finished) {
            let files = episode_files(&release.name, self.metadata.parts.len())
                .into_iter()
                .map(|file| DownloadFile {
                    path: PathBuf::from(format!("/downloads/{}/{file}", release.name)),
                    bytes: 1000,
                })
                .collect();
            let id = ClientDownloadId::new(format!("fake-{}", index + 1));
            self.client.complete(&id, files);
        }
        self.finished = added.len();
        self.tick().await;
    }

    /// The short names of every Download since the script started.
    fn taken(&self) -> Vec<String> {
        self.client.added()[self.before..]
            .iter()
            .map(|release| short(&release.name))
            .collect()
    }

    async fn call(&self, operation: &str, input: Value) -> Value {
        let registry = self
            .world
            .registry_with(&profiles(self.choose_after), &self.engine);
        let context = bowerbird_core::CallContext {
            caller: bowerbird_core::Caller::User(bowerbird_core::id::UserId::generate()),
        };
        registry.call(context, operation, input).await.unwrap()
    }

    /// The Want's first `missed`, in the words of its `choose` step.
    async fn missed(&self) -> String {
        let id = self.want_id.clone();
        let want = self
            .store
            .call(move |c| {
                let mut wants = [WantDetail::from(want::get(c, &id)?)];
                want::with_missed(c, &mut wants)?;
                let [want] = wants;
                Ok(want)
            })
            .await
            .unwrap();
        let missed = want.missed.first().unwrap();
        let job = self.call("job_get", json!({"job_id": missed.job_id})).await;
        let steps = job["steps"].as_array().unwrap();
        let choose = steps.iter().rfind(|step| step["step"] == "choose").unwrap();
        choose["reason"].as_str().unwrap().to_owned()
    }

    /// A tick a minute for half an hour, then every Download finishes.
    async fn half_an_hour(&mut self) {
        for minute in 1..=30 {
            self.engine
                .tick_at(self.now + minute * MINUTE)
                .await
                .unwrap();
        }
        self.finish().await;
    }

    /// No Job is left choosing, `pack` was downloaded once after `before`, and each of the
    /// `files` live files has its resolution.
    async fn took_once(&mut self, before: &[&str], pack: &str, files: usize) {
        self.finish().await;
        assert_eq!(self.searching().await, 0, "a Job is left choosing");
        let mut taken = before.to_vec();
        taken.push(pack);
        assert_eq!(self.taken(), taken, "downloaded");
        let live = self.live().await;
        assert_eq!(live.len(), files, "{live:#?}");
        let resolution = pack.split('.').nth(1).unwrap();
        assert!(live.iter().all(|f| f.contains(resolution)), "{live:#?}");
    }

    /// Running Jobs at Search or Decide.
    async fn searching(&self) -> i64 {
        self.store
            .call(|c| {
                Ok(c.query_row(
                    "SELECT count(*) FROM job WHERE json_extract(body, '$.state') = 'running'
                     AND json_extract(body, '$.stage') IN ('search', 'decide')",
                    [],
                    |r| r.get(0),
                )?)
            })
            .await
            .unwrap()
    }

    async fn library(&self) -> Placed {
        let id = self.want_id.clone();
        let (state, available) = self
            .store
            .call(move |c| {
                let state = match want::get(c, &id) {
                    Ok(want) => Some(want.state),
                    Err(bowerbird_store::StoreError::NotFound(_)) => None,
                    Err(error) => return Err(error),
                };
                let available: i64 = c.query_row(
                    "SELECT count(*) FROM part WHERE json_extract(body, '$.state') = ?1",
                    [PartState::Available.as_str()],
                    |r| r.get(0),
                )?;
                Ok((state, available))
            })
            .await
            .unwrap();
        let available = usize::try_from(available).unwrap();
        Placed { available, state }
    }
}

/// `S10E01.1080p` from `Severance.S10E01.1080p.WEB-DL-X`.
fn short(name: &str) -> String {
    name.trim_start_matches("Severance.")
        .trim_end_matches(".WEB-DL-X")
        .to_owned()
}

/// The videos a Release brings: one per episode it names, every episode for a pack.
fn episode_files(name: &str, episodes: usize) -> Vec<String> {
    let short = short(name);
    let code = short.split('.').next().unwrap_or_default();
    let quality = short.trim_start_matches(code).trim_start_matches('.');
    let numbers: Vec<u32> = code
        .split('E')
        .skip(1)
        .filter_map(|n| n.parse().ok())
        .collect();
    if numbers.is_empty() {
        let count = u32::try_from(episodes).unwrap();
        return (1..=count)
            .map(|n| format!("Severance.S10E{n:02}.{quality}.WEB-DL-X.mkv"))
            .collect();
    }
    vec![format!("Severance.{code}.{quality}.WEB-DL-X.mkv")]
}
