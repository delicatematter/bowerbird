//! Season packs against single episodes: a full season wins, but never for one
//! missing episode. Each case is a scripted run of Releases through the Feed, and through
//! search where that differs, on a clock the tests move.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

use crate::common;

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::fake::FakeMetadataSource;
use bowerbird_core::id::{ProfileId, TitleId, WantId};
use bowerbird_core::plugin::{
    ClientDownloadId, DownloadFile, PartMetadata, ReleaseDates, ShowStatus, TitleMetadata,
};
use bowerbird_core::{
    ExternalIds, Kind, PartState, Release, Scope, Selection, Span, WantDetail, WantState,
};
use bowerbird_engine::{Engine, Plugins};
use bowerbird_profiles::Profiles;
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
    /// `title_search` finds these; Downloads finish.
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
    /// Named in a failure.
    case: &'static str,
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
    /// How many episodes are held in the end; 0 checks nothing.
    available: usize,
    /// Its Want's first miss says this.
    missed: &'static str,
    /// Hours of `scoring.wait_for_better`.
    wait_for_better: u32,
    /// The Scope takes no episode announced later, so the Want is done once all are held.
    closed: bool,
}

const SINGLES: &[&str] = &[
    "S10E01.1080p",
    "S10E02.1080p",
    "S10E04.1080p",
    "S10E03.1080p",
    "S10E05.1080p",
];

/// A full season is taken when it fills two episodes or betters what is held, and an
/// episode's file is taken once.
#[tokio::test]
async fn a_pack_is_taken_for_two_missing_episodes_and_singles_for_the_rest() {
    let scripts = [
        Script {
            case: "one is missing when the pack appears",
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
            available: 5,
            ..Script::default()
        },
        Script {
            case: "the pack first",
            episodes: 5,
            steps: &[Feed("S10.1080p"), Feed("S10E01.1080p"), Feed("S10E03.720p")],
            taken: &["S10.1080p"],
            available: 5,
            ..Script::default()
        },
        Script {
            case: "two missing, from the feed",
            episodes: 5,
            held: &[1, 2, 3],
            steps: &[Feed("S10.1080p"), Feed("S10E05.1080p")],
            taken: &["S10.1080p"],
            available: 5,
            ..Script::default()
        },
        Script {
            case: "two missing, one search for both",
            episodes: 5,
            held: &[1, 2, 3],
            steps: &[Search(&["S10.1080p"])],
            taken: &["S10.1080p"],
            available: 5,
            ..Script::default()
        },
        Script {
            case: "nothing missing, at the same level",
            episodes: 3,
            held: &[1, 2, 3],
            steps: &[Feed("S10.1080p")],
            ..Script::default()
        },
        Script {
            case: "three of five missing",
            episodes: 5,
            steps: &[
                Feed("S10E01.1080p"),
                Feed("S10E02.1080p"),
                Feed("S10.1080p"),
                Feed("S10E05.1080p"),
            ],
            taken: &["S10E01.1080p", "S10E02.1080p", "S10.1080p"],
            ..Script::default()
        },
        Script {
            case: "out of order and repeated",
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
        },
        Script {
            case: "two packs in one poll",
            episodes: 3,
            steps: &[FeedTogether(&["S10.720p", "S10.1080p"])],
            taken: &["S10.1080p"],
            ..Script::default()
        },
        Script {
            case: "a pack of a lower level second",
            episodes: 3,
            steps: &[Feed("S10.1080p"), Feed("S10.720p")],
            taken: &["S10.1080p"],
            ..Script::default()
        },
        Script {
            case: "a pack of a higher level second",
            episodes: 3,
            steps: &[Feed("S10.720p"), Feed("S10.1080p")],
            taken: &["S10.720p", "S10.1080p"],
            ..Script::default()
        },
        Script {
            case: "a file of the two missing",
            episodes: 5,
            held: &[1, 2, 3],
            steps: &[Feed("S10E04E05.1080p"), Feed("S10.1080p")],
            taken: &["S10E04E05.1080p"],
            ..Script::default()
        },
        Script {
            case: "a single on its way, two more missing",
            episodes: 5,
            held: &[1, 2],
            steps: &[FeedRunning("S10E03.1080p"), Feed("S10.1080p"), Finish],
            taken: &["S10E03.1080p", "S10.1080p"],
            available: 5,
            ..Script::default()
        },
        Script {
            case: "a single on its way, one more missing",
            episodes: 4,
            held: &[1, 2],
            steps: &[FeedRunning("S10E03.1080p"), Feed("S10.1080p"), Finish],
            taken: &["S10E03.1080p"],
            ..Script::default()
        },
    ];
    for script in scripts {
        script.run().await;
    }
}

/// A pack is passed over while an episode it holds has not aired or was left out (4.4,
/// 10.1). One that will never air, or that the source dropped, does not block it (1.6).
#[tokio::test]
async fn a_pack_waits_for_every_episode_to_be_out_and_is_never_taken_over_one_left_out() {
    let scripts = [
        Script {
            case: "one still to air",
            episodes: 5,
            unaired: &[5],
            steps: &[
                Feed("S10E01.1080p"),
                Feed("S10.1080p"),
                Feed("S10E02.1080p"),
            ],
            taken: &["S10E01.1080p", "S10E02.1080p"],
            ..Script::default()
        },
        Script {
            case: "the last undated, the show ended",
            episodes: 5,
            undated: &[5],
            ended: true,
            steps: &[Search(&["S10.1080p"])],
            taken: &["S10.1080p"],
            available: 4,
            ..Script::default()
        },
        Script {
            case: "the last undated, the show running",
            episodes: 5,
            undated: &[5],
            steps: &[Search(&["S10.1080p"])],
            missed: "1 for other episodes",
            ..Script::default()
        },
        // 6.10: one before an episode that aired has aired too.
        Script {
            case: "one undated before an aired one",
            episodes: 5,
            undated: &[3],
            steps: &[Search(&["S10.1080p"])],
            taken: &["S10.1080p"],
            available: 5,
            ..Script::default()
        },
        Script {
            case: "one the source dropped",
            episodes: 5,
            steps: &[Unlist(5), Search(&["S10.1080p"])],
            taken: &["S10.1080p"],
            available: 4,
            ..Script::default()
        },
        Script {
            case: "one left out",
            episodes: 4,
            wanted: &[1, 2, 3],
            steps: &[Search(&["S10.1080p"])],
            missed: "1 season pack holds episodes left out",
            ..Script::default()
        },
        Script {
            case: "a special left out, which a pack of both seasons holds",
            episodes: 3,
            special: true,
            steps: &[Feed("S00-S10.1080p"), Feed("S10.1080p")],
            taken: &["S10.1080p"],
            ..Script::default()
        },
    ];
    for script in scripts {
        script.run().await;
    }
}

/// Singles win over a pack of a lower Level whatever the score, and over one holding
/// an episode left out. Their Jobs start in no fixed order.
#[tokio::test]
async fn singles_of_a_higher_level_beat_a_pack_of_a_lower() {
    const HIGHER: &[&str] = &["S10E01.1080p", "S10.720p", "S10E02.1080p", "S10E03.1080p"];
    const LOWER: &[&str] = &["S10.1080p", "S10E01.720p", "S10E02.720p", "S10E03.720p"];
    let scripts = [
        ("1080p", 3, &[][..], &[FeedTogether(HIGHER)][..]),
        // Through search the whole season is one Job, which asks for the season.
        ("1080p", 3, &[], &[Search(HIGHER)]),
        ("720p", 4, &[1, 2, 3], &[Search(LOWER)]),
    ];
    for (resolution, episodes, wanted, steps) in scripts {
        let script = Script {
            episodes,
            wanted,
            steps,
            ..Script::default()
        };
        let mut run = script.start().await;
        run.play().await;
        let taken: BTreeSet<String> = run.taken().into_iter().collect();
        let singles = [1, 2, 3].map(|number| format!("S10E0{number}.{resolution}"));
        assert_eq!(taken, BTreeSet::from(singles), "{steps:?}");
        assert_eq!(run.library().await.available, 3, "{steps:?}");
    }
}

/// Search, where the Feed's pick differs: an episode searched alone, whose only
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
            "title_set_pick",
            json!({"title_id": run.title_id, "release_name": name("S10.1080p")}),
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

/// BEHAVIORS.md 1.24: a season's list names the pack that downloads beside held episodes, and a
/// pick over it replaces it. A lone episode's Download is not the season's.
#[tokio::test]
async fn a_season_pick_replaces_the_pack_that_fills_a_part_of_it() {
    for (held, runs, replaced) in [
        (&[1, 2, 3][..], "S10.1080p", true),
        (&[1, 2, 3, 4], "S10E05.1080p", false),
    ] {
        let mut run = Script {
            episodes: 5,
            held,
            ..Script::default()
        }
        .start()
        .await;
        run.feed(&[runs]).await;
        assert_eq!(run.taken(), [runs]);
        run.indexer.find(vec![release(runs), release("S10.720p")]);
        let input = json!({ "title_id": run.title_id, "season": 10 });
        let listed = run.call("title_list_releases", input).await;
        let running = replaced.then(|| name(runs));
        assert_eq!(listed["running_release"], json!(running), "{listed:#}");
        if replaced {
            let input = json!({ "title_id": run.title_id, "release_name": name("S10.720p") });
            run.call("title_set_pick", input).await;
            run.tick().await;
            assert_eq!(run.taken(), [runs, "S10.720p"]);
            assert_eq!(run.client.removed().len(), 1, "the pack");
        }
    }
}

const HELD_720P: &[Step] = &[
    Feed("S10E01.720p"),
    Feed("S10E02.720p"),
    Feed("S10E03.720p"),
];
const TAKEN_720P: &[&str] = &["S10E01.720p", "S10E02.720p", "S10E03.720p"];

/// Every episode held a Level below the pack: however better is asked for, one Job searches
/// once for the season, and the pack is downloaded once and replaces each file.
#[tokio::test]
async fn a_search_for_better_takes_the_pack_once() {
    for (case, steps, held, before, pack, files) in [
        (
            "a search by hand",
            HELD_720P,
            &[][..],
            TAKEN_720P,
            "S10.1080p",
            3,
        ),
        (
            "a restart before its first tick",
            HELD_720P,
            &[],
            TAKEN_720P,
            "S10.1080p",
            3,
        ),
        (
            "a done want asked again",
            HELD_720P,
            &[],
            TAKEN_720P,
            "S10.1080p",
            3,
        ),
        ("a new profile", &[], &[1, 2, 3], &[], "S10.2160p", 3),
        // Beside the season's Job for the two missing.
        (
            "two missing",
            &HELD_720P[..2],
            &[],
            &TAKEN_720P[..2],
            "S10.1080p",
            4,
        ),
    ] {
        let script = Script {
            episodes: files,
            steps,
            held,
            closed: case == "a done want asked again",
            ..Script::default()
        };
        let mut run = script.start().await;
        run.play().await;
        run.indexer.find(vec![release(pack)]);
        let searches = run.indexer.searches();
        let title = json!({ "title_id": run.title_id });
        match case {
            "a new profile" => {
                let set = json!({ "title_id": run.title_id, "profile_id": "uhd" });
                run.call("title_update", set).await;
            }
            "a done want asked again" => {
                let state = run.library().await.state;
                assert_eq!(state, Some(WantState::Available), "{case}");
                let again = json!({"kind": "show", "name": "Severance", "year": 2022,
                                   "scope": {"selection": "all", "future": true}});
                run.call("title_create", again).await;
            }
            _ => {
                run.call("title_search", title).await;
            }
        }
        let expected = if case == "two missing" { 2 } else { 1 };
        assert_eq!(run.searching().await, expected, "{case}: jobs");
        if case == "a restart before its first tick" {
            run.engine = run.restarted();
        }
        run.half_an_hour().await;
        if expected == 1 {
            assert_eq!(run.indexer.searches() - searches, 1, "{case}: one search");
        }
        run.took_once(case, before, pack, files as usize).await;
    }
}

/// A streaming season drops at once: two singles in one poll, then the pack and the other
/// singles in the next, all within the hour the Profile collects for. The full season wins,
/// and it is downloaded once.
#[tokio::test]
async fn a_season_dropped_at_once_takes_the_pack_once() {
    let mut run = Script {
        episodes: 5,
        wait_for_better: 1,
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
            wait_for_better: 1,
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
        run.took_once(&format!("restart {restart}"), &[], "S10.1080p", 3)
            .await;
    }
}

/// A better season pack arrives while 720p singles download, of every episode or of two of four.
/// Some are placed before it is sent, and the rest before it is done. Every episode ends with the
/// pack's file, the pack is downloaded once, and no single leaves the client before the pack is
/// in it.
#[tokio::test]
async fn a_better_pack_replaces_the_singles_still_downloading_and_those_placed() {
    const SINGLES: [&str; 4] = ["S10E01.720p", "S10E02.720p", "S10E03.720p", "S10E04.720p"];
    for (running, done) in [
        (4, 0),
        (4, 1),
        (4, 2),
        (4, 3),
        (4, 4),
        (2, 0),
        (2, 1),
        (2, 2),
    ] {
        for restart in [false, true] {
            let case = format!("{running} singles, {done} placed first, restart {restart}");
            let singles = &SINGLES[..running];
            let script = Script {
                episodes: 4,
                ..Script::default()
            };
            let mut run = script.start().await;
            for single in singles {
                run.feed(&[single]).await;
            }
            run.feed(&["S10.1080p"]).await;
            if restart {
                run.engine = run.restarted();
            }
            run.finish_first(done).await;
            let sent = run.taken().iter().any(|taken| taken == "S10.1080p");
            assert!(
                sent || run.client.removed().is_empty(),
                "{case}: removed early"
            );
            run.finish_first(running - done).await;
            run.half_an_hour().await;
            run.took_once(&case, singles, "S10.1080p", 4).await;
        }
    }
}

/// A better pack comes while the singles of two of four episodes download. Their Jobs judge it
/// apart while the Job of the other two chooses it. A single stays in the client until its own Job
/// has the pack, which is taken for it there with no second download.
#[tokio::test]
async fn a_single_leaves_the_client_only_once_its_job_has_the_pack() {
    let script = Script {
        episodes: 4,
        ..Script::default()
    };
    let mut run = script.start().await;
    let singles = ["S10E01.720p", "S10E02.720p"];
    for single in singles {
        run.feed(&[single]).await;
    }
    run.indexer.publish([release("S10.1080p")]);
    run.now += 16 * MINUTE;
    run.engine.follow(run.now).await;
    for _ in 0..30 {
        run.engine.round_at(run.now).await.unwrap();
        let removed = run.client.removed();
        let watched = run.watched().await;
        assert!(
            watched.iter().all(|id| !removed.contains(id)),
            "{watched:?} of {removed:?}"
        );
    }
    let pack = ClientDownloadId::new("fake-3");
    let watched = run.watched().await;
    assert_eq!(
        watched,
        [pack.clone(), pack.clone(), pack],
        "all have the pack"
    );
    run.took_once("judged apart", &singles, "S10.1080p", 4)
        .await;
}

/// A 720p episode, a 1080p episode, then a 720p pack, each from a Feed while the
/// Jobs collect. The first Job chooses the pack and takes episode 2 from the Job still
/// waiting on the 1080p single. Once the pack is placed, that single betters episode 2, even
/// when 21 packs filled the first Job's alternatives.
#[tokio::test]
async fn a_pack_taking_an_episode_keeps_the_feeds_release_for_it() {
    for packs in [1, 21] {
        let script = Script {
            episodes: 3,
            wait_for_better: 1,
            ..Script::default()
        };
        let mut run = script.start().await;
        run.feed(&["S10E01.720p"]).await;
        run.feed(&["S10E02.1080p"]).await;
        let offered: Vec<String> = (0..packs).map(|n| format!("S10.720p.P{n:02}")).collect();
        run.feed(&offered.iter().map(String::as_str).collect::<Vec<_>>())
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
        assert_eq!(taken.len(), 2, "{packs} packs: {taken:?}");
        assert!(taken[0].starts_with("S10.720p"), "{packs} packs: {taken:?}");
        assert_eq!(taken[1], "S10E02.1080p", "{packs} packs");
        let mut live = run.live().await;
        live.sort();
        assert_eq!(live.len(), 3, "{live:#?}");
        assert!(live[1].contains("S10E02 [WEBDL-1080p]"), "{live:#?}");
    }
}

fn name(short: &str) -> String {
    format!("Severance.{short}.WEB-DL-X")
}

fn release(short: &str) -> Release {
    common::unsized_release(&name(short))
}

struct Run {
    world: World,
    indexer: Arc<FakeFeed>,
    engine: Engine,
    metadata: TitleMetadata,
    want_id: WantId,
    title_id: TitleId,
    now: i64,
    /// Downloads finished so far, `fake-1` first.
    finished: usize,
    /// Downloads before the script: the held episodes.
    before: usize,
    steps: Vec<Step>,
    wait_for_better: u32,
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
    async fn run(self) {
        let (case, taken) = (self.case, self.taken);
        let (available, missed) = (self.available, self.missed);
        let mut run = self.start().await;
        run.play().await;
        assert_eq!(run.taken(), taken, "{case}");
        if available > 0 {
            assert_eq!(run.library().await.available, available, "{case}");
        }
        if !missed.is_empty() {
            let said = run.missed().await;
            assert!(said.contains(missed), "{case}: {said}");
        }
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
            status: self.ended.then_some(ShowStatus::Ended),
            ids: ExternalIds {
                tmdb_id: Some(95_396),
                ..ExternalIds::default()
            },
            parts,
            ..TitleMetadata::new(Kind::Show, "Severance", Some(2022))
        };
        let world = World::with_media_paths(|dir| vec![("shows", dir.join("shows"))]);
        let indexer = FakeFeed::new(true);
        let engine = engine(&world, &indexer, &metadata, self.wait_for_better);
        let input = NewWant {
            kind: Kind::Show,
            name: "Severance".into(),
            year: Some(2022),
            ids: ExternalIds::default(),
            scope: Scope {
                selection: if self.wanted.is_empty() {
                    Selection::default()
                } else {
                    Scope::seasons([10].into(), false).selection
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
        if !self.wanted.is_empty() {
            let kept: Vec<_> = self.wanted.iter().map(|&number| (10, number)).collect();
            world.match_keeping(&want.id, metadata.clone(), &kept).await;
        }
        let mut run = Run {
            world,
            indexer,
            engine,
            metadata,
            want_id: want.id,
            title_id: want.title.id,
            now: bowerbird_core::date::now_seconds(),
            finished: 0,
            before: 0,
            steps: self.steps.to_vec(),
            wait_for_better: self.wait_for_better,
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

/// Chosen at once unless `wait_for_better` says otherwise, so each tick here is one decision.
fn engine(
    world: &World,
    indexer: &Arc<FakeFeed>,
    metadata: &TitleMetadata,
    wait_for_better: u32,
) -> Engine {
    let plugins = Plugins {
        metadata_source: Arc::new(FakeMetadataSource {
            titles: vec![metadata.clone()],
        }),
        indexers: common::indexers(vec![("tracker", indexer.clone())]),
        profiles: profiles(),
        ..world.plugins()
    };
    let library = world.library_config.clone();
    world.engine_waiting(
        Span::hours(wait_for_better),
        world.mode,
        world.settings(),
        plugins,
        library,
    )
}

fn profiles() -> Profiles {
    common::profiles(json!({
        "hd": common::levels(&["1080p", "720p"]),
        "uhd": common::levels(&["2160p", "1080p"]),
    }))
}

impl Run {
    fn restarted(&self) -> Engine {
        engine(
            &self.world,
            &self.indexer,
            &self.metadata,
            self.wait_for_better,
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
                        .refresh_titles_since(bowerbird_core::date::now_seconds())
                        .await
                        .unwrap();
                    self.engine.work_background_at(self.now).await.unwrap();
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
        common::tick(&self.engine).await;
    }

    /// Every Download added since the last finish completes, a file per episode it names.
    async fn finish(&mut self) {
        self.finish_first(usize::MAX).await;
    }

    /// The same for the first `count` of them.
    async fn finish_first(&mut self, count: usize) {
        let added = self.client.added();
        let until = added.len().min(self.finished.saturating_add(count));
        for (index, release) in added.iter().enumerate().take(until).skip(self.finished) {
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
        self.finished = until;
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
        let registry = self.world.registry_with(&profiles(), &self.engine);
        common::call(&registry, operation, input).await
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
    async fn took_once(&mut self, case: &str, before: &[&str], pack: &str, files: usize) {
        self.finish().await;
        assert_eq!(self.searching().await, 0, "{case}: a job is left choosing");
        let mut taken = before.to_vec();
        taken.push(pack);
        assert_eq!(self.taken(), taken, "{case}: downloaded");
        let live = self.live().await;
        assert_eq!(live.len(), files, "{case}: {live:#?}");
        let resolution = pack.split('.').nth(1).unwrap();
        assert!(
            live.iter().all(|f| f.contains(resolution)),
            "{case}: {live:#?}"
        );
    }

    /// The Downloads that running Jobs wait for.
    async fn watched(&self) -> Vec<ClientDownloadId> {
        self.store
            .call(|c| {
                let mut ids = c.prepare(
                    "SELECT json_extract(body, '$.client_download_id') FROM job
                     WHERE json_extract(body, '$.state') = 'running'",
                )?;
                let ids = ids.query_map([], |row| row.get::<_, Option<String>>(0))?;
                let ids = ids.collect::<Result<Vec<_>, _>>()?;
                Ok(ids
                    .into_iter()
                    .flatten()
                    .map(ClientDownloadId::new)
                    .collect())
            })
            .await
            .unwrap()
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
                    Err(bowerbird_core::store::StoreError::NotFound(_)) => None,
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
