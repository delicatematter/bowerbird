//! A refresh that learns an id another Title holds (#1429): the scan's Title from a folder id
//! and the Want's Title from TMDB are one show, and only one of them may keep the id.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]
#![allow(
    clippy::disallowed_methods,
    reason = "the test lays out its own Library"
)]

mod common;

use std::sync::Arc;

use bowerbird_core::id::{ProfileId, TitleId};
use bowerbird_core::plugin::{
    MetadataSource, PartMetadata, ReleaseDates, ShowStatus, TitleMetadata, TitleQuery,
};
use bowerbird_core::{ExternalIds, Kind, OperationError, PartState, Scope, Title, WarningKind};
use bowerbird_engine::{Engine, Plugins};
use bowerbird_wants::want::{self, NewWant};
use common::{World, now};
use futures::FutureExt as _;
use futures::future::{self, BoxFuture};

const TMDB: u64 = 900_301;
const TVDB: u64 = 99;
const FOLDER: &str = "films/Tin Orchard (2024) [tvdbid-99]";

/// Looks the show up with its TVDB id, which the first match did not have.
struct Source(TitleMetadata);

impl MetadataSource for Source {
    fn search<'a>(
        &'a self,
        _query: &'a TitleQuery,
    ) -> BoxFuture<'a, Result<Vec<TitleMetadata>, OperationError>> {
        future::ready(Ok(Vec::new())).boxed()
    }

    fn lookup<'a>(
        &'a self,
        _kind: Kind,
        _ids: &'a ExternalIds,
    ) -> BoxFuture<'a, Result<TitleMetadata, OperationError>> {
        future::ready(Ok(self.0.clone())).boxed()
    }

    fn requests_sent(&self) -> u64 {
        0
    }
}

/// The show with episodes S01E01 to S01E03, by TMDB id, and by TVDB id when `tvdb`.
fn show(tvdb: bool) -> TitleMetadata {
    TitleMetadata {
        kind: Kind::Show,
        status: Some(ShowStatus::Continuing),
        name: "Tin Orchard".into(),
        year: Some(2024),
        ids: ExternalIds {
            tmdb_id: Some(TMDB),
            tvdb_id: tvdb.then_some(TVDB),
            ..ExternalIds::default()
        },
        parts: (1..=3)
            .map(|number| PartMetadata {
                season: Some(1),
                number: Some(number),
                release_dates: ReleaseDates {
                    air: Some(format!("2024-01-0{number}")),
                    ..ReleaseDates::default()
                },
                ..PartMetadata::default()
            })
            .collect(),
        poster: None,
        aliases: Vec::new(),
        original_name: None,
        overview: None,
        facts: Default::default(),
    }
}

/// Writes a video at `path` under the temp folder.
fn video(world: &World, path: &str) {
    let path = world.path(path);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, b"video").unwrap();
}

/// A Want for every episode of the show, matched from TMDB with no TVDB id.
async fn wanted(world: &World) -> TitleId {
    let bus = world.bus.clone();
    world
        .store
        .call(move |c| {
            let metadata = show(false);
            let new = NewWant {
                kind: Kind::Show,
                name: metadata.name.clone(),
                year: metadata.year,
                ids: metadata.ids.clone(),
                scope: Scope::default(),
                profile_id: ProfileId::new("any"),
            };
            let want = want::add(c, &bus, new, "local")?;
            let today = bowerbird_core::date::today();
            let matched = want::match_title(
                c,
                &bus,
                &want.id,
                &metadata,
                None,
                &today,
                &want::adopts_nothing(),
                None,
            )?;
            Ok(matched.title.id)
        })
        .await
        .unwrap()
}

/// Every Title holding the TVDB id.
async fn holders(world: &World) -> Vec<TitleId> {
    world
        .store
        .call(|c| {
            let mut statement =
                c.prepare("SELECT id FROM title WHERE json_extract(body, '$.ids.tvdb_id') = ?1")?;
            let rows = statement.query_map([TVDB as i64], |row| row.get(0))?;
            Ok(rows.collect::<Result<Vec<TitleId>, _>>()?)
        })
        .await
        .unwrap()
}

/// The Title holding the live file at `path` under the Media path, and the file's Part state.
async fn holding(world: &World, path: &str) -> (Title, PartState) {
    let path = path.to_owned();
    world
        .store
        .call(move |c| {
            let part_id: bowerbird_core::id::PartId = c.query_row(
                "SELECT part_id FROM media_file WHERE path = ?1
                 AND json_extract(body, '$.replaced_by') IS NULL",
                [&path],
                |row| row.get(0),
            )?;
            let part = want::part(c, &part_id)?;
            Ok((want::title(c, &part.title_id)?, part.state))
        })
        .await
        .unwrap()
}

/// The scan adopts the folder, then the Want's Title is matched and the engine refreshes it.
async fn scan_want_refresh(world: &World) -> (Engine, TitleId) {
    let plugins = Plugins {
        metadata_source: Arc::new(Source(show(true))),
        download_client: Arc::new(|| None),
        ..world.plugins()
    };
    let engine = world.engine(world.settings(), plugins);
    engine.scan_library().await.unwrap().unwrap();
    let wanted = wanted(world).await;
    assert_eq!(holders(world).await.len(), 1, "only the scan's Title");
    let at = now();
    engine.refresh_shows_since(at).await.unwrap();
    engine.pace_at(at).await;
    (engine, wanted)
}

/// The issue's four steps: the refreshed Title takes the scan's in, with its file, and the
/// Want no longer looks for an episode on disk.
#[tokio::test(start_paused = true)]
async fn a_refresh_merges_the_title_that_holds_the_id() {
    let world = World::new();
    let file = format!("{FOLDER}/Season 01/Tin Orchard - S01E02.mkv");
    video(&world, &file);

    let (_engine, wanted) = scan_want_refresh(&world).await;

    assert_eq!(holders(&world).await, std::slice::from_ref(&wanted));
    let relative = file.trim_start_matches("films/");
    let (title, state) = holding(&world, relative).await;
    assert_eq!(
        (title.id, state),
        (wanted, PartState::Available),
        "the file is the Want's S01E02"
    );
    assert!(world.path(&file).exists(), "the file stays where it is");
}

/// Both Titles hold a file for S01E02, and one Part takes one file: the scan's Title keeps
/// the id, and each keeps its file.
#[tokio::test(start_paused = true)]
async fn a_refresh_leaves_the_id_off_when_both_hold_the_same_episode() {
    let world = World::new();
    let theirs = format!("{FOLDER}/Season 01/Tin Orchard - S01E02.mkv");
    let ours = "films/Tin Orchard (2024)/Season 01/Tin Orchard - S01E02.mkv";
    video(&world, &theirs);
    video(&world, ours);

    let (_engine, wanted) = scan_want_refresh(&world).await;

    let (scanned, _) = holding(&world, theirs.trim_start_matches("films/")).await;
    assert_ne!(scanned.id, wanted, "two Titles");
    assert_eq!(holders(&world).await, [scanned.id]);
    let (title, state) = holding(&world, ours.trim_start_matches("films/")).await;
    assert_eq!(
        (title.id, title.ids.tvdb_id, state),
        (wanted, None, PartState::Available)
    );
}

/// An episode the source does not list moves with its Part, and a Warning names it.
#[tokio::test(start_paused = true)]
async fn an_episode_only_the_merged_title_has_moves_with_its_part() {
    let world = World::new();
    let file = format!("{FOLDER}/Season 02/Tin Orchard - S02E01.mkv");
    video(&world, &file);

    let (_engine, wanted) = scan_want_refresh(&world).await;

    assert_eq!(holders(&world).await, std::slice::from_ref(&wanted));
    let (title, state) = holding(&world, file.trim_start_matches("films/")).await;
    assert_eq!((title.id, state), (wanted, PartState::Available));
    let unlisted = world.open_warnings(WarningKind::PartsUnlisted).await;
    assert_eq!(unlisted.len(), 1);
    assert!(
        unlisted[0].message.contains("S02E01"),
        "{}",
        unlisted[0].message
    );
}
