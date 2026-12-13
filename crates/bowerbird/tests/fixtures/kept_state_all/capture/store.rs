//! `bowerbird-store` at bfe6efea: Titles, Parts, Wants, Warnings and one Event of every kind.
//! Copied to `src/capture_kept_state_all.rs` by `capture.sh`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::str::FromStr;

use bowerbird_core::id::{
    ConfigItemId, IndexerId, JobId, PartId, ProfileId, ReleaseId, RootId, ScheduleId,
    ScheduleRunId,
};
use bowerbird_core::plugin::{
    ClientDownloadId, DownloadFigures, DownloadProgress, DownloadState, MetadataSourceName,
    ReleaseDates, ShowType,
};
use bowerbird_core::schedule::{ScheduleName, TimeUnit, When};
use bowerbird_core::{
    ConfigAction, ConfigChange, Event, EventBus, ExternalIds, Kind, Part, PartChange,
    PartNumber, PartState, RefusalCause, Selection, Tag, TagOrigin, WarningAnswer, WarningKind,
};
use rusqlite::Connection;

use crate::want::{self, PartRecord, TitleRecord, WantRecord};
use crate::warning::{self, NewWarning, Subject};
use crate::{Store, StoreError, Tables, event_log};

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

pub(crate) const AT: &str = "2026-12-13T05:00:00Z";

fn id<T: FromStr>(prefix: &str, n: u32) -> T
where
    T::Err: std::fmt::Debug,
{
    format!("{prefix}_KeptStateAll{n:05}").parse().unwrap()
}

fn tag(raw: &str) -> Tag {
    Tag::new(raw).unwrap()
}

fn all_dates() -> ReleaseDates {
    ReleaseDates {
        cinema: Some("2020-01-10".into()),
        digital: Some("2020-03-10".into()),
        physical: Some("2020-04-10".into()),
        air: Some("2020-01-03".into()),
    }
}

fn progress(part_ids: Vec<PartId>, every: bool) -> DownloadProgress {
    DownloadProgress {
        client_download_id: ClientDownloadId::new("0123456789abcdef0123456789abcdef01234567"),
        part_ids,
        state: if every {
            DownloadState::Downloading
        } else {
            DownloadState::Queued
        },
        progress: if every { 0.5 } else { 0.0 },
        message: every.then(|| "stalled at 50%".into()),
        figures: DownloadFigures {
            bytes: every.then_some(2_000_000_000),
            bytes_done: every.then_some(1_000_000_000),
            bytes_per_second: every.then_some(5_000_000),
            seconds_left: every.then_some(200),
            ..DownloadFigures::default()
        },
        reported_at: AT.into(),
    }
}

fn titles(connection: &Connection) -> Result<(), StoreError> {
    // 1: a film with every optional field.
    want::write_title(
        connection,
        &TitleRecord {
            id: id("title", 1),
            kind: Kind::Film,
            name: "Kept Film Full".into(),
            year: Some(2020),
            ids: ExternalIds {
                tmdb_id: Some(900_001),
                imdb_id: Some("tt9000001".into()),
                tvdb_id: Some(800_001),
            },
            poster: Some("https://image.example.org/poster/kept-film.jpg".into()),
            aliases: vec!["Kept Film Alias".into()],
            show_type: None,
            profile_id: Some(ProfileId::new("hd")),
            never_upgrade: false,
            picked_root_id: Some(RootId::new("movies")),
            follow: false,
            removed_at: None,
            needs_pick: false,
            metadata_at: Some(AT.into()),
            tags: BTreeMap::from([
                (tag("film"), TagOrigin::Classifier),
                (tag("kept"), TagOrigin::Added),
                (tag("2020s"), TagOrigin::Removed),
            ]),
        },
    )?;
    // 2: a followed show with every optional field, waiting for a pick.
    want::write_title(
        connection,
        &TitleRecord {
            id: id("title", 2),
            kind: Kind::Show,
            name: "Kept Show".into(),
            year: Some(2021),
            ids: ExternalIds {
                tmdb_id: Some(900_002),
                imdb_id: Some("tt9000002".into()),
                tvdb_id: Some(800_002),
            },
            poster: Some("https://image.example.org/poster/kept-show.jpg".into()),
            aliases: vec!["Kept Show Alias".into()],
            show_type: Some(ShowType::Miniseries),
            profile_id: Some(ProfileId::new("4k")),
            never_upgrade: false,
            picked_root_id: Some(RootId::new("series")),
            follow: true,
            removed_at: None,
            needs_pick: true,
            metadata_at: Some(AT.into()),
            tags: BTreeMap::from([(tag("show"), TagOrigin::Classifier)]),
        },
    )?;
    // 3: a film a scan adopted: every optional field absent.
    want::write_title(
        connection,
        &TitleRecord {
            id: id("title", 3),
            kind: Kind::Film,
            name: "Kept Film Bare".into(),
            year: None,
            ids: ExternalIds::default(),
            poster: None,
            aliases: Vec::new(),
            show_type: None,
            profile_id: None,
            never_upgrade: false,
            picked_root_id: None,
            follow: false,
            removed_at: None,
            needs_pick: false,
            metadata_at: None,
            tags: BTreeMap::new(),
        },
    )?;
    // 5: an adopted film several Titles fit, unmatched: its match attempt is listed.
    want::write_title(
        connection,
        &TitleRecord {
            id: id("title", 5),
            kind: Kind::Film,
            name: "Kept Film Adopted".into(),
            year: Some(2019),
            ids: ExternalIds::default(),
            poster: None,
            aliases: Vec::new(),
            show_type: None,
            profile_id: None,
            never_upgrade: false,
            picked_root_id: None,
            follow: false,
            removed_at: None,
            needs_pick: true,
            metadata_at: None,
            tags: BTreeMap::new(),
        },
    )?;
    // 4: a removed show set never to upgrade.
    want::write_title(
        connection,
        &TitleRecord {
            id: id("title", 4),
            kind: Kind::Anime,
            name: "Kept Show Removed".into(),
            year: Some(1999),
            ids: ExternalIds {
                tmdb_id: None,
                imdb_id: None,
                tvdb_id: Some(800_004),
            },
            poster: None,
            aliases: Vec::new(),
            show_type: Some(ShowType::Scripted),
            profile_id: None,
            never_upgrade: true,
            picked_root_id: None,
            follow: false,
            removed_at: Some(AT.into()),
            needs_pick: false,
            metadata_at: Some(AT.into()),
            tags: BTreeMap::new(),
        },
    )
}

fn parts(connection: &Connection) -> Result<(), StoreError> {
    let full = |n, title, state, season: Option<u32>, number: Option<u32>| PartRecord {
        part: Part {
            id: id("part", n),
            title_id: id("title", title),
            state,
            season,
            number,
            name: season.map(|_| "Kept Episode".into()),
            release_dates: all_dates(),
            absolute: season.map(|_| 1),
        },
        searched_at: Some(AT.into()),
        running_minutes: Some(120),
        download: Some(progress(vec![id("part", n)], true)),
        unlisted_kept: true,
    };
    let bare = |n, title, state, season: Option<u32>, number: Option<u32>| PartRecord {
        part: Part {
            id: id("part", n),
            title_id: id("title", title),
            state,
            season,
            number,
            name: None,
            release_dates: ReleaseDates::default(),
            absolute: None,
        },
        searched_at: None,
        running_minutes: None,
        download: None,
        unlisted_kept: false,
    };
    want::write_part(connection, &full(1, 1, PartState::Available, None, None))?;
    want::write_part(
        connection,
        &full(2, 2, PartState::Downloading, Some(1), Some(1)),
    )?;
    let mut queued = bare(3, 2, PartState::Downloading, Some(1), Some(2));
    queued.download = Some(progress(vec![id("part", 3)], false));
    want::write_part(connection, &queued)?;
    want::write_part(connection, &bare(4, 3, PartState::Missing, None, None))?;
    want::write_part(connection, &bare(5, 4, PartState::Skipped, Some(0), Some(1)))?;
    want::write_part(connection, &bare(6, 2, PartState::NeedsHelp, Some(2), Some(1)))?;
    want::write_part(
        connection,
        &bare(7, 2, PartState::Unreleased, Some(2), Some(2)),
    )?;
    want::write_part(connection, &bare(8, 2, PartState::Searching, Some(3), None))?;
    want::write_part(connection, &bare(9, 4, PartState::Processing, None, Some(5)))?;
    want::write_part(connection, &bare(10, 5, PartState::Available, None, None))
}

fn wants(connection: &Connection) -> Result<(), StoreError> {
    want::write_want(
        connection,
        &WantRecord {
            id: id("want", 1),
            title_id: id("title", 2),
            selection: Selection::Chosen {
                seasons: BTreeSet::from([1]),
                parts: BTreeSet::from([PartNumber {
                    season: 2,
                    number: 1,
                }]),
            },
            specials: true,
            matched_at: Some(AT.into()),
            kept_at: Some(AT.into()),
            added_at: AT.into(),
        },
    )?;
    want::write_want(
        connection,
        &WantRecord {
            id: id("want", 2),
            title_id: id("title", 3),
            selection: Selection::All,
            specials: false,
            matched_at: None,
            kept_at: None,
            added_at: AT.into(),
        },
    )
}

fn warnings(connection: &mut Connection, bus: &EventBus) -> Result<(), StoreError> {
    let raised = warning::raise(
        connection,
        &NewWarning {
            kind: WarningKind::StillWanted,
            subject: Subject::Title(id("title", 2)),
            want_id: Some(id("want", 1)),
            part_ids: vec![id("part", 2), id("part", 3)],
            paths: vec!["Kept Show/Season 01/Kept.Show.S01E01.mkv".into()],
            reason: Some("nothing found in 30 days".into()),
            message: "Kept Show is still wanted".into(),
        },
    )?;
    let Event::WarningRaised { warning: dismissed } = raised.event else {
        unreachable!()
    };
    warning::dismiss(connection, bus, &dismissed.id, "kept-state@example.com")?;
    let others = [
        (WarningKind::FileGone, Subject::Title(id("title", 1)), None),
        (
            WarningKind::ScanRefused,
            Subject::Root(RootId::new("movies")),
            Some("the Root is empty"),
        ),
        (
            WarningKind::MetadataUnavailable,
            Subject::MetadataSource(MetadataSourceName::Tmdb),
            None,
        ),
        (
            WarningKind::IndexerFailing,
            Subject::Indexer(IndexerId::new("kept-indexer")),
            Some("the site answered 503"),
        ),
    ];
    for (kind, subject, reason) in others {
        warning::raise(
            connection,
            &NewWarning {
                kind,
                subject,
                want_id: None,
                part_ids: Vec::new(),
                paths: Vec::new(),
                reason: reason.map(Into::into),
                message: format!("{kind}"),
            },
        )?;
    }
    Ok(())
}

/// One of every kind `Event` has at bfe6efea, with optional fields present and absent.
fn events(connection: &Connection) -> Result<(), StoreError> {
    let by = "kept-state@example.com".to_owned();
    let show = want::title(connection, &id("title", 2))?;
    let film = want::title(connection, &id("title", 1))?;
    let wanted = want::get(connection, &id("want", 1))?;
    let bare_want = want::get(connection, &id("want", 2))?;
    let part = want::part(connection, &id("part", 2))?;
    let other = want::part(connection, &id("part", 3))?;
    let warned = warning::list(connection)?;
    let warning = warned[0].clone();
    let job_id: JobId = id("job", 1);
    let release_id = ReleaseId::of(&IndexerId::new("kept-indexer"), "Kept.Show.S01.1080p-GRP");
    let release_name = "Kept.Show.S01.1080p-GRP".to_owned();
    let all = [
        Event::WantAdded {
            want: wanted.clone(),
        },
        Event::WantMatched {
            want: bare_want.clone(),
        },
        Event::WantRescoped {
            want: wanted.clone(),
            unskipped: vec![PartChange {
                part: part.clone(),
                to: PartState::Missing,
            }],
            skipped: Vec::new(),
        },
        Event::WantChanged {
            want: wanted.clone(),
            change: "profile hd → 4k".into(),
        },
        Event::WantFulfilled {
            want: wanted.clone(),
            parts: vec![part.clone(), other.clone()],
        },
        Event::WantCancelled { want: bare_want },
        Event::TitleChanged {
            title: film.clone(),
        },
        Event::TagAdded {
            by: by.clone(),
            title: film.clone(),
            tag: tag("kept"),
        },
        Event::TagRemoved {
            by: by.clone(),
            title: film.clone(),
            tag: tag("2020s"),
        },
        Event::TitleRemoved {
            title: film.clone(),
            files_deleted: true,
            files: vec![PathBuf::from(
                "/tmp/bowerbird-kept-state/library/movies/Kept Film Full (2020)/Kept.Film.Full.2020.mkv",
            )],
            kept: vec!["Kept.Film.Full.2020.nfo: not ours".into()],
        },
        Event::WarningRaised {
            warning: warning.clone(),
        },
        Event::WarningAnswered {
            warning: warning.clone(),
            answer: WarningAnswer::Keep,
        },
        Event::WarningClosed {
            warning: warning.clone(),
        },
        Event::WarningDismissed {
            by: by.clone(),
            warning,
        },
        Event::ConfigApplied {
            by: by.clone(),
            changes: vec![
                ConfigChange {
                    kind: "indexer".into(),
                    id: ConfigItemId::try_new("kept-indexer").unwrap(),
                    action: ConfigAction::Update,
                    item: Some(serde_json::json!({"script": "kept", "feed": false})),
                },
                ConfigChange {
                    kind: "profile".into(),
                    id: ConfigItemId::try_new("old").unwrap(),
                    action: ConfigAction::Delete,
                    item: None,
                },
            ],
        },
        Event::SettingsSaved {
            by: by.clone(),
            keys: vec!["downloads.give_up_after_minutes".into()],
        },
        Event::ReleaseChosen {
            job_id: job_id.clone(),
            title: show.clone(),
            want_id: Some(id("want", 1)),
            parts: vec![part.clone()],
            release_id: release_id.clone(),
            release_name: release_name.clone(),
        },
        Event::ReleaseGrabbed {
            job_id: job_id.clone(),
            title: show.clone(),
            want_id: None,
            parts: vec![part.clone()],
            release_id: release_id.clone(),
            release_name: release_name.clone(),
            client_download_id: ClientDownloadId::new("0123456789abcdef0123456789abcdef01234567"),
        },
        Event::ReleasePlaced {
            job_id: job_id.clone(),
            title: show.clone(),
            want_id: Some(id("want", 1)),
            parts: vec![part.clone()],
            release_id: release_id.clone(),
            release_name: release_name.clone(),
            files: vec![PathBuf::from(
                "/tmp/bowerbird-kept-state/library/series/Kept Show/Season 01/Kept.Show.S01E01.mkv",
            )],
        },
        Event::ReleaseRefused {
            job_id: job_id.clone(),
            title: show.clone(),
            want_id: None,
            parts: vec![part.clone()],
            release_id,
            release_name: release_name.clone(),
            reason: "the download stalled".into(),
            cause: RefusalCause::Stalled,
        },
        Event::PartNeedsHelp {
            job_id,
            title: show.clone(),
            want_id: Some(id("want", 1)),
            part: part.clone(),
            reason: "3 Releases refused in a row".into(),
            release_names: vec![release_name],
        },
        Event::RefusalCleared {
            by: by.clone(),
            title: show.clone(),
            part: part.clone(),
            cleared: 3,
        },
        Event::PartAvailable {
            title: show.clone(),
            part,
        },
        Event::LibraryScanned {
            root_id: RootId::new("movies"),
            titles: 1,
            adopted: 2,
            known: 3,
            unmatched: 4,
            gone: 5,
            profiled: 6,
        },
        Event::LibraryAdopted {
            by: by.clone(),
            root_id: RootId::new("movies"),
            path: "Kept Film Bare/Kept.Film.Bare.mkv".into(),
            title: film,
        },
        Event::LibraryIgnored {
            by: by.clone(),
            root_id: RootId::new("movies"),
            path: "extras".into(),
        },
        Event::FeedGap {
            indexer_id: IndexerId::new("kept-indexer"),
            since: Some(AT.into()),
            pages: 3,
        },
        Event::FeedGap {
            indexer_id: IndexerId::new("kept-indexer"),
            since: None,
            pages: 1,
        },
        Event::SinkFailing {
            kind: "webhook_sink".into(),
            id: ConfigItemId::try_new("kept-sink").unwrap(),
            reason: "connection refused".into(),
        },
        Event::HistoryPruned { events: 1, jobs: 2 },
        Event::ScheduleRan {
            schedule_id: id::<ScheduleId>("schedule", 1),
            schedule: ScheduleName::LibraryScan,
            run_id: id::<ScheduleRunId>("schedule_run", 1),
            by: Some(by.clone()),
            started_at: AT.into(),
            failed: false,
            outcome: "1 Root scanned".into(),
        },
        Event::ScheduleRan {
            schedule_id: id::<ScheduleId>("schedule", 2),
            schedule: ScheduleName::FeedPoll,
            run_id: id::<ScheduleRunId>("schedule_run", 2),
            by: None,
            started_at: AT.into(),
            failed: true,
            outcome: "no Indexer answered".into(),
        },
        Event::ScheduleChanged {
            schedule_id: id::<ScheduleId>("schedule", 1),
            schedule: ScheduleName::LibraryScan,
            by: by.clone(),
            on: true,
            when: When::new(7, TimeUnit::Hours),
            next_run_at: Some(AT.into()),
        },
        Event::ScheduleChanged {
            schedule_id: id::<ScheduleId>("schedule", 2),
            schedule: ScheduleName::FeedPoll,
            by: by.clone(),
            on: false,
            when: When::new(15, TimeUnit::Minutes),
            next_run_at: None,
        },
        Event::OnboardingSkipped { by: by.clone() },
        Event::ImportFinished {
            by,
            films: 1,
            shows: 2,
            titles_added: 3,
            wants_added: 4,
            titles_set: 5,
            files_adopted: 6,
            files_outside: 7,
            tags_added: 8,
        },
    ];
    for event in &all {
        event_log::append(connection, event)?;
    }
    Ok(())
}

#[tokio::test]
#[ignore = "capture only: capture.sh"]
async fn capture_kept_state_all() {
    let path = PathBuf::from(std::env::var("KEPT_STATE_ALL").unwrap());
    Store::new(path, AREAS)
        .call(|connection| {
            titles(connection)?;
            parts(connection)?;
            wants(connection)?;
            warnings(connection, &EventBus::default())?;
            events(connection)
        })
        .await
        .unwrap();
}
