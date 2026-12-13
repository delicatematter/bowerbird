//! `bowerbird-engine` at bfe6efea, in `job.rs`: two Jobs with their Parts, steps (one of
//! every `StepDetail`), Refusals and collected Releases; two Feeds, a seen Release and a
//! placing file.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use bowerbird_core::id::{IndexerId, JobId, PartId, ProfileId, ReleaseId};
use bowerbird_core::plugin::{ClientDownloadId, Decision, DropReason, FailingCause, Verdict};
use bowerbird_core::{
    Access, BestMissed, DownloadLink, ErrorKind, ExternalIds, InfoHash, MissCause, Missed, Quality, Release, Resolution,
    RuledOut, Source,
};
use bowerbird_rules::{DecidedBy, RuleDecision};
use bowerbird_store::{Store, StoreError, Tables};
use rusqlite::Connection;

use super::{
    Collect, CollectMode, Collected, JobRecord, JobState, NewStepResult, Stage, StepDetail,
    StepOutcome, collect, hold, record_step, write,
};
use crate::feed::{self, Cursor, FeedRow};
use crate::placing;
use crate::refusal::{self, NewRefusal};

macro_rules! area {
    ($area:literal) => {
        Tables {
            area: $area,
            sql: include_str!(concat!("../../bowerbird-", $area, "/tables.sql")),
        }
    };
}

const AREAS: &[Tables] = &[
    area!("events"),
    area!("auth"),
    area!("engine"),
    area!("library"),
    area!("schedules"),
    area!("onboarding"),
    area!("indexers"),
];

const AT: &str = "2026-12-13T05:00:00Z";
const NOW: i64 = 1_797_138_000;
const HASH: &str = "0123456789abcdef0123456789abcdef01234567";

fn id<T: std::str::FromStr>(prefix: &str, n: u32) -> T
where
    T::Err: std::fmt::Debug,
{
    format!("{prefix}_KeptStateAll{n:05}").parse().unwrap()
}

fn release(name: &str, every: bool) -> Release {
    let indexer = IndexerId::new("kept-indexer");
    Release {
        id: ReleaseId::of(&indexer, name),
        indexer_id: indexer,
        name: name.into(),
        link: if every {
            DownloadLink::marked(
                "https://tracker.example.org/download/1?key=kept-test-key-0001",
                &Access::default().with("api_key", "kept-test-key-0001"),
            )
        } else {
            DownloadLink::marked(
                "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567",
                &Access::default(),
            )
        },
        bytes: every.then_some(8_000_000_000),
        seeders: every.then_some(40),
        peers: every.then_some(3),
        published_at: every.then(|| AT.into()),
        categories: if every { vec![5040, 5045] } else { Vec::new() },
        ids: if every {
            ExternalIds {
                tmdb_id: Some(900_002),
                imdb_id: Some("tt9000002".into()),
                tvdb_id: Some(800_002),
            }
        } else {
            ExternalIds::default()
        },
        info_url: every.then(|| "https://tracker.example.org/torrents/1".into()),
        info_hash: every.then(|| HASH.parse::<InfoHash>().unwrap()),
    }
}

fn quality(every: bool) -> Quality {
    Quality {
        source: every.then_some(Source::WebDl),
        resolution: every.then_some(Resolution::P1080),
        modifier: None,
        codec: None,
        hdr: None,
        audio: None,
        size: every.then_some(4_000_000_000),
    }
}

fn jobs(connection: &Connection) -> Result<(), StoreError> {
    let full: JobId = id("job", 1);
    let bare: JobId = id("job", 2);
    write(
        connection,
        &JobRecord {
            id: full.clone(),
            title_id: id("title", 2),
            want_id: Some(id("want", 1)),
            stage: Stage::Fetch,
            state: JobState::Running,
            release: Some(release("Kept.Show.S01.1080p.WEB-DL-GRP", true)),
            offered: vec![release("Kept.Show.S01.720p.WEB-DL-GRP", false)],
            take: Some("Kept.Show.S01.1080p.WEB-DL-GRP".into()),
            client_download_id: Some(ClientDownloadId::new(HASH)),
            seeding_since: Some(AT.into()),
            searches: 2,
            started_at: AT.into(),
            updated_at: AT.into(),
            choose_at: Some(AT.into()),
        },
    )?;
    write(
        connection,
        &JobRecord {
            id: bare.clone(),
            title_id: id("title", 3),
            want_id: None,
            stage: Stage::Search,
            state: JobState::Failed,
            release: None,
            offered: Vec::new(),
            take: None,
            client_download_id: None,
            seeding_since: None,
            searches: 1,
            started_at: AT.into(),
            updated_at: AT.into(),
            choose_at: None,
        },
    )?;
    hold(connection, &full, &id("part", 2))?;
    hold(connection, &full, &id("part", 3))?;
    hold(connection, &bare, &id("part", 4))?;
    steps(connection, &full, &bare)?;
    refusal::record(
        connection,
        &full,
        &NewRefusal {
            parts: vec![id("part", 2)],
            release_id: release("Kept.Show.S01.2160p-GRP", true).id,
            release_name: "Kept.Show.S01.2160p-GRP".into(),
            client_download_id: Some(ClientDownloadId::new(HASH)),
            reason: "the download stalled".into(),
        },
    )?;
    refusal::record(
        connection,
        &bare,
        &NewRefusal {
            parts: vec![id("part", 4)],
            release_id: release("Kept.Film.Bare.2020.1080p-GRP", false).id,
            release_name: "Kept.Film.Bare.2020.1080p-GRP".into(),
            client_download_id: None,
            reason: "the client would not add it".into(),
        },
    )?;
    collect(
        connection,
        &full,
        &[id("part", 2), id("part", 3)],
        &Collect {
            choose_at: NOW + 3_600,
            releases: vec![
                Collected {
                    release: release("Kept.Show.S01.1080p.BluRay-GRP", true),
                    published_at: NOW,
                    level: 0,
                    on_target: true,
                    distance: Some(1_000_000),
                    bytes_per_hour: Some(4_000_000_000),
                    quality: quality(true),
                },
                Collected {
                    release: release("Kept.Show.S01.720p.HDTV-GRP", false),
                    published_at: NOW,
                    level: 1,
                    on_target: false,
                    distance: None,
                    bytes_per_hour: None,
                    quality: quality(false),
                },
            ],
            mode: CollectMode::Add,
        },
    )?;
    placing::record(
        connection,
        &full,
        Path::new("/tmp/bowerbird-kept-state/library/series/Kept Show/.bowerbird-placing-x.mkv"),
    )
}

fn steps(connection: &Connection, full: &JobId, bare: &JobId) -> Result<(), StoreError> {
    let indexer = IndexerId::new("kept-indexer");
    let details = [
        StepDetail::Searched {
            indexer_ids: vec![indexer.clone()],
            releases: 3,
            feed: false,
        },
        StepDetail::Judged {
            indexer_id: indexer.clone(),
            level: Some(1),
            level_name: Some("level 1, 1080p".into()),
            on_target: true,
            per_hour: Some("2.0 GB/h".into()),
            running_assumed: true,
            parts: 2,
            revision: 2,
            seeders: Some(40),
            size: Some(4_000_000_000),
            ruled_out: Some(RuledOut::Rules),
            rules: vec![RuleDecision {
                rule: "not_refused".into(),
                decision: Decision {
                    verdict: Verdict::Reject,
                    reason: "refused before".into(),
                },
            }],
        },
        StepDetail::Judged {
            indexer_id: indexer.clone(),
            level: None,
            level_name: None,
            on_target: false,
            per_hour: None,
            running_assumed: false,
            parts: 1,
            revision: 1,
            seeders: None,
            size: None,
            ruled_out: None,
            rules: Vec::new(),
        },
        StepDetail::Chosen {
            found: 3,
            distinct: 2,
            acceptable: 1,
            level: 1,
            level_name: "level 1, 1080p".into(),
            levels: 2,
            on_target: true,
            largest: true,
            decided_by: DecidedBy::Level,
        },
        StepDetail::Collecting {
            choose_at: AT.into(),
            releases: 2,
            best: "Kept.Show.S01.1080p.BluRay-GRP".into(),
            level_name: "level 1, 1080p".into(),
        },
        StepDetail::Missed {
            missed: Missed {
                job_id: full.clone(),
                part_ids: vec![id::<PartId>("part", 2)],
                profile_id: ProfileId::new("hd"),
                releases: 3,
                asked: 1,
                causes: vec![
                    MissCause {
                        ruled_out: RuledOut::NoLevel,
                        rule: None,
                        releases: 2,
                    },
                    MissCause {
                        ruled_out: RuledOut::Rules,
                        rule: Some("not_refused".into()),
                        releases: 1,
                    },
                ],
                best: Some(BestMissed {
                    release_name: "Kept.Show.S01.480p-GRP".into(),
                    quality: quality(true),
                    ruled_out: RuledOut::NoLevel,
                    rule: Some("level".into()),
                    reason: "meets no Level".into(),
                    lacked: Some("1080p".into()),
                }),
                unsearched: vec![IndexerId::new("kept-feed")],
            },
        },
        StepDetail::Missed {
            missed: Missed {
                job_id: bare.clone(),
                part_ids: Vec::new(),
                profile_id: ProfileId::new("hd"),
                releases: 0,
                asked: 0,
                causes: Vec::new(),
                best: Some(BestMissed {
                    release_name: "Kept.Film.Bare-GRP".into(),
                    quality: quality(false),
                    ruled_out: RuledOut::Parts,
                    rule: None,
                    reason: "holds no wanted Part".into(),
                    lacked: None,
                }),
                unsearched: Vec::new(),
            },
        },
        StepDetail::NeedsHelp {
            release_names: vec!["Kept.Show.S01.2160p-GRP".into()],
        },
    ];
    for detail in details {
        record_step(
            connection,
            full,
            &NewStepResult {
                stage: Stage::Decide,
                step: "rule chain".into(),
                outcome: StepOutcome::Accepted,
                reason: "kept".into(),
                error_kind: Some(ErrorKind::Unavailable),
                release_name: Some("Kept.Show.S01.1080p.WEB-DL-GRP".into()),
                detail: Some(Box::new(detail)),
            },
        )?;
    }
    record_step(
        connection,
        bare,
        &NewStepResult::new(Stage::Search, "indexer kept-indexer", StepOutcome::Ok, "0 found"),
    )
}

fn feeds(connection: &Connection) -> Result<(), StoreError> {
    let full = IndexerId::new("kept-indexer");
    let release = release("Kept.Show.S01.1080p.WEB-DL-GRP", true);
    feed::put(
        connection,
        &full,
        &FeedRow {
            cursor: Some(Cursor {
                release_id: release.id.clone(),
                published_at: Some(AT.into()),
            }),
            polled_at: Some(NOW),
            error: Some("page 2 timed out".into()),
            succeeded_at: Some(NOW - 900),
            seen: 50,
            matched: 2,
            dropped: BTreeMap::from([(DropReason::NoPublishedAt, 1)]),
            gap_opened_at: Some(NOW - 1_800),
        },
    )?;
    feed::failed(
        connection,
        &full,
        FailingCause::LinkRefused,
        "the site turned down the key",
        NOW,
    )?;
    let bare = IndexerId::new("kept-feed");
    feed::put(
        connection,
        &bare,
        &FeedRow {
            cursor: Some(Cursor {
                release_id: release.id.clone(),
                published_at: None,
            }),
            ..FeedRow::default()
        },
    )?;
    feed::put(connection, &IndexerId::new("kept-empty"), &FeedRow::default())?;
    feed::see(connection, &[release.id], NOW, 0)
}

#[tokio::test]
#[ignore = "capture only: capture.sh"]
async fn capture_kept_state_all() {
    let path = PathBuf::from(std::env::var("KEPT_STATE_ALL").unwrap());
    Store::new(path, AREAS)
        .call(|connection| {
            jobs(connection)?;
            feeds(connection)
        })
        .await
        .unwrap();
}
