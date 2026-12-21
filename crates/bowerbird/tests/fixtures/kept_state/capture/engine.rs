//! `bowerbird-engine` at 4ae39ba5, a child of `job.rs`: the Want matched, two Jobs with their
//! Parts, a step of every `StepDetail`, a Refusal, collected Releases, a placing file and a
//! seen Release, then one of each Event kind the operations in `capture.sh` do not log.

use std::collections::HashMap;
use std::path::PathBuf;

use bowerbird_core::id::{
    ConfigItemId, IndexerId, JobId, MediaFileId, PartId, ProfileId, TitleId, WantId,
};
use bowerbird_core::plugin::{
    ClientDownloadId, Decision, DestinationPath, PartMetadata, ReleaseDates, TitleMetadata, Verdict,
};
use bowerbird_core::{
    Access, BestMissed, DownloadLink, ErrorKind, Event, EventBus, ExternalIds, InfoHash, Kind,
    MissCause, Missed, PartState, Quality, RefusalCause, Release, Resolution, RuledOut, Source,
    WarningAnswer,
};
use bowerbird_core::DecidedBy;
use bowerbird_rules::RuleDecision;
use bowerbird_core::store::{Store, StoreError, event_log};
use bowerbird_wants::{want, warning};
use rusqlite::Connection;

use super::{
    Collect, CollectMode, Collected, JobRecord, JobState, NewStepResult, Ranking, Stage,
    StepDetail, StepOutcome, collect, hold, record_step, write,
};
use crate::placing;
use crate::refusal::{self, NewRefusal};

const AT: &str = "2026-12-13T05:00:00Z";
const NOW: i64 = 1_797_138_000;
const HASH: &str = "0123456789abcdef0123456789abcdef01234567";

fn indexer() -> IndexerId {
    IndexerId::new("example")
}

/// With `every`, each optional field set.
fn release(name: &str, every: bool) -> Release {
    let indexer = indexer();
    Release {
        id: bowerbird_core::id::ReleaseId::of(&indexer, name),
        indexer_id: indexer,
        name: name.into(),
        link: if every {
            DownloadLink::marked(
                "http://127.0.0.1:9/download/1?key=not-a-key",
                &Access::default().with("key", "not-a-key"),
            )
        } else {
            DownloadLink::marked(&format!("magnet:?xt=urn:btih:{HASH}"), &Access::default())
        },
        bytes: every.then_some(8_000_000_000),
        seeders: every.then_some(40),
        peers: every.then_some(3),
        published_at: every.then(|| AT.into()),
        ids: if every {
            ExternalIds {
                tmdb_id: Some(900_001),
                imdb_id: Some("tt9000001".into()),
                tvdb_id: None,
            }
        } else {
            ExternalIds::default()
        },
        info_url: every.then(|| "http://127.0.0.1:9/torrents/1".into()),
        info_hash: every.then(|| HASH.parse::<InfoHash>().unwrap()),
    }
}

fn quality(every: bool) -> Quality {
    Quality {
        source: every.then_some(Source::WebDl),
        resolution: every.then_some(Resolution::P1080),
        size: every.then_some(4_000_000_000),
        ..Quality::default()
    }
}

fn one<T: rusqlite::types::FromSql>(connection: &Connection, sql: &str) -> T {
    connection.query_row(sql, [], |row| row.get(0)).unwrap()
}

fn title_named(connection: &Connection, name: &str) -> TitleId {
    let id: String = one(
        connection,
        &format!("SELECT id FROM title WHERE json_extract(body, '$.name') = '{name}'"),
    );
    id.parse().unwrap()
}

fn capture(connection: &mut Connection) -> Result<(), StoreError> {
    let bus = EventBus::default();
    let salt_want: WantId = one::<String>(connection, "SELECT id FROM want")
        .parse()
        .unwrap();
    want::match_title(
        connection,
        &bus,
        &salt_want,
        &TitleMetadata {
            kind: Kind::Film,
            name: "Salt Meridian".into(),
            year: Some(2021),
            ids: ExternalIds {
                tmdb_id: Some(900_001),
                imdb_id: Some("tt9000001".into()),
                tvdb_id: None,
            },
            parts: vec![PartMetadata {
                season: None,
                number: None,
                name: None,
                release_dates: ReleaseDates {
                    cinema: Some("2021-10-01".into()),
                    digital: Some("2021-12-01".into()),
                    physical: None,
                    air: None,
                },
                running_minutes: Some(120),
                absolute: None,
            }],
            poster: None,
            aliases: Vec::new(),
            original_name: None,
            overview: None,
            status: None,
            facts: Default::default(),
            language_names: Vec::new(),
        },
        "2026-12-13",
        &want::adopts_nothing(),
        None,
    )?;
    let salt = title_named(connection, "Salt Meridian");
    let salt_part = want::parts(connection, &salt)?.remove(0);
    let harbour = title_named(connection, "Glass Harbour");
    let harbour_parts = want::parts(connection, &harbour)?;
    let replaced: MediaFileId = one::<String>(
        connection,
        &format!(
            "SELECT id FROM media_file WHERE part_id = '{}'",
            harbour_parts[0].id
        ),
    )
    .parse()
    .unwrap();

    let full = JobId::generate();
    let bare = JobId::generate();
    write(
        connection,
        &JobRecord {
            id: full.clone(),
            title_id: salt.clone(),
            want_id: Some(salt_want.clone()),
            stage: Stage::Fetch,
            state: JobState::Running,
            release: Some(release("Salt.Meridian.2021.1080p.WEB-DL-GRP", true)),
            offered: vec![release("Salt.Meridian.2021.720p.WEB-DL-GRP", false)],
            take: Some("Salt.Meridian.2021.1080p.WEB-DL-GRP".into()),
            client_download_id: Some(ClientDownloadId::new(HASH)),
            seeding_since: Some(AT.into()),
            searches: 2,
            started_at: AT.into(),
            updated_at: AT.into(),
            choose_at: Some(AT.into()),
            replaced: vec![replaced],
        },
    )?;
    write(
        connection,
        &JobRecord {
            id: bare.clone(),
            title_id: harbour.clone(),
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
            replaced: Vec::new(),
        },
    )?;
    hold(connection, &full, &salt_part.id)?;
    for part in &harbour_parts {
        hold(connection, &bare, &part.id)?;
    }
    steps(connection, &full, &bare, &salt_part.id)?;
    refusal::record(
        connection,
        &full,
        &NewRefusal {
            parts: vec![salt_part.id.clone()],
            release_id: release("Salt.Meridian.2021.2160p-GRP", true).id,
            release_name: "Salt.Meridian.2021.2160p-GRP".into(),
            client_download_id: Some(ClientDownloadId::new(HASH)),
            reason: "the download stalled".into(),
        },
    )?;
    collect(
        connection,
        &full,
        std::slice::from_ref(&salt_part.id),
        &Collect {
            choose_at: NOW + 3_600,
            releases: vec![
                Collected {
                    release: release("Salt.Meridian.2021.1080p.BluRay-GRP", true),
                    published_at: NOW,
                    level: 0,
                    on_target: true,
                    distance: Some(1_000_000),
                    bytes_per_hour: Some(4_000_000_000),
                    quality: quality(true),
                },
                Collected {
                    release: release("Salt.Meridian.2021.720p.HDTV-GRP", false),
                    published_at: NOW,
                    level: 1,
                    on_target: false,
                    distance: None,
                    bytes_per_hour: None,
                    quality: quality(false),
                },
            ],
            mode: CollectMode::Add,
            ranking: Ranking {
                kind: Kind::Film,
                priorities: HashMap::new(),
            },
        },
    )?;
    placing::record(
        connection,
        &full,
        &DestinationPath::new(
            "/tmp/bowerbird-kept-state/library/movies/Salt Meridian (2021)/Salt.Meridian.2021.1080p.WEB-DL-GRP.mkv",
        )
        .placing_path(&full)
        .unwrap(),
    )?;
    crate::feed::see(
        connection,
        &[release("Salt.Meridian.2021.1080p.WEB-DL-GRP", true).id],
        NOW,
        0,
    )?;
    events(connection, &full, &salt_want, &salt, &harbour)
}

fn steps(
    connection: &Connection,
    full: &JobId,
    bare: &JobId,
    part: &PartId,
) -> Result<(), StoreError> {
    let details = [
        StepDetail::Searched {
            indexer_ids: vec![indexer()],
            releases: 3,
            feed: false,
        },
        StepDetail::Judged {
            indexer_id: indexer(),
            level: Some(1),
            level_name: Some("level 1, 1080p".into()),
            on_target: true,
            per_hour: Some("2.0 GB/h".into()),
            running_assumed: true,
            parts: 1,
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
        StepDetail::Chosen {
            found: 3,
            distinct: 2,
            acceptable: 1,
            level: 1,
            level_name: "level 1, 1080p".into(),
            levels: 2,
            on_target: true,
            largest: false,
            decided_by: DecidedBy::Level,
        },
        StepDetail::Collecting {
            choose_at: AT.into(),
            releases: 2,
            best: "Salt.Meridian.2021.1080p.BluRay-GRP".into(),
            level_name: "level 1, 1080p".into(),
        },
        StepDetail::Missed {
            missed: Missed {
                job_id: full.clone(),
                part_ids: vec![part.clone()],
                profile_id: ProfileId::new("1080p"),
                releases: 3,
                asked: 1,
                causes: vec![MissCause {
                    ruled_out: RuledOut::Rules,
                    rule: Some("not_refused".into()),
                    releases: 1,
                }],
                best: Some(BestMissed {
                    release_name: "Salt.Meridian.2021.480p-GRP".into(),
                    quality: quality(true),
                    ruled_out: RuledOut::NoLevel,
                    rule: Some("level".into()),
                    reason: "meets no Level".into(),
                    lacked: Some("1080p".into()),
                }),
                unsearched: vec![IndexerId::new("one")],
            },
        },
        StepDetail::NeedsHelp {
            release_names: vec!["Salt.Meridian.2021.2160p-GRP".into()],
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
                reason: "made up".into(),
                error_kind: Some(ErrorKind::Unavailable),
                release_name: Some("Salt.Meridian.2021.1080p.WEB-DL-GRP".into()),
                detail: Some(Box::new(detail)),
            },
        )?;
    }
    record_step(
        connection,
        bare,
        &NewStepResult::new(Stage::Search, "indexer example", StepOutcome::Ok, "0 found"),
    )
}

/// One of each Event kind nothing above or in `capture.sh` logs, from the Titles as stored.
fn events(
    connection: &Connection,
    job: &JobId,
    want_id: &WantId,
    salt: &TitleId,
    harbour: &TitleId,
) -> Result<(), StoreError> {
    let title = want::title(connection, salt)?;
    let shows = want::title(connection, harbour)?;
    let part = want::parts(connection, salt)?.remove(0);
    let episodes = want::parts(connection, harbour)?;
    let wanted = want::get(connection, want_id)?;
    let release = release("Salt.Meridian.2021.1080p.WEB-DL-GRP", true);
    let open = warning::list(connection)?;
    let warning = open.first().cloned().expect("capture.sh leaves a Warning");
    let by: String = one(connection, "SELECT id FROM user WHERE email = 'kept-state@example.com'");
    let events = [
        Event::WantRescoped {
            by: by.clone(),
            want: wanted.clone(),
            unskipped: Vec::new(),
            skipped: vec![bowerbird_core::PartChange {
                part: part.clone(),
                to: PartState::Skipped,
            }],
        },
        Event::WantFulfilled {
            want: wanted.clone(),
            parts: vec![part.clone()],
        },
        Event::WarningAnswered {
            by: by.clone(),
            warning: warning.clone(),
            answer: WarningAnswer::Keep,
        },
        Event::WarningClosed {
            warning: warning.clone(),
        },
        Event::ReleaseChosen {
            job_id: job.clone(),
            title: title.clone(),
            want_id: Some(want_id.clone()),
            parts: vec![part.clone()],
            release_id: release.id.clone(),
            release_name: release.name.clone(),
        },
        Event::ReleaseGrabbed {
            job_id: job.clone(),
            title: title.clone(),
            want_id: Some(want_id.clone()),
            parts: vec![part.clone()],
            release_id: release.id.clone(),
            release_name: release.name.clone(),
            client_download_id: ClientDownloadId::new(HASH),
        },
        Event::ReleasePlaced {
            job_id: job.clone(),
            title: title.clone(),
            want_id: Some(want_id.clone()),
            parts: vec![part.clone()],
            release_id: release.id.clone(),
            release_name: release.name.clone(),
            files: vec![PathBuf::from(
                "/tmp/bowerbird-kept-state/library/movies/Salt Meridian (2021)/Salt.Meridian.2021.1080p.WEB-DL-GRP.mkv",
            )],
        },
        Event::ReleaseRefused {
            job_id: job.clone(),
            title: shows.clone(),
            want_id: None,
            parts: episodes.clone(),
            release_id: release.id.clone(),
            release_name: "Glass.Harbour.S01.1080p.WEB-DL-GRP".into(),
            reason: "the download stalled".into(),
            cause: RefusalCause::Stalled,
        },
        Event::PartNeedsHelp {
            job_id: job.clone(),
            title: title.clone(),
            want_id: Some(want_id.clone()),
            part: part.clone(),
            reason: "3 Releases in a row stalled".into(),
            release_names: vec!["Salt.Meridian.2021.2160p-GRP".into()],
        },
        Event::RefusalCleared {
            by: by.clone(),
            title: title.clone(),
            part: part.clone(),
            cleared: 1,
        },
        Event::PartAvailable {
            title: title.clone(),
            part: part.clone(),
        },
        Event::FeedGap {
            indexer_id: indexer(),
            since: Some(AT.into()),
            pages: 5,
        },
        Event::SignInHoldCleared {
            by: by.clone(),
            indexer_id: indexer(),
        },
        Event::SinkFailing {
            kind: "jellyfin_sink".into(),
            id: ConfigItemId::try_new("home").unwrap(),
            reason: "connection refused".into(),
        },
        Event::HistoryPruned { events: 3, jobs: 1 },
        Event::ImportFinished {
            by,
            films: 1,
            shows: 1,
            titles_added: 2,
            wants_added: 1,
            titles_set: 1,
            files_adopted: 2,
            files_outside: 0,
            tags_added: 1,
        },
    ];
    for event in &events {
        event_log::append(connection, event)?;
    }
    Ok(())
}

#[tokio::test]
#[ignore = "capture only: capture.sh"]
async fn capture_kept_state() {
    let path = PathBuf::from(std::env::var("KEPT_STATE_DB").unwrap());
    Store::open(path, AREAS)
        .unwrap()
        .call(capture)
        .await
        .unwrap();
}

include!("kept_state_areas.rs");
