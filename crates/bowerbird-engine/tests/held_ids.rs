//! A refresh that learns an id another Title holds (#1429), or an adopted Title's match that
//! names another Title (#1539): the scan's Title from a folder id and the Want's Title from
//! TMDB are one show, and only one of them may keep the id.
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
use bowerbird_wants::want::{self, Commit, NewWant};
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

const THEIRS: &str = "films/Tin Orchard (2024) [tvdbid-99]/Season 01/Tin Orchard - S01E02.mkv";
const OURS: &str = "films/Tin Orchard (2024)/Season 01/Tin Orchard - S01E02.mkv";

/// Both Titles hold a file for S01E02: the scan's and the Want's.
async fn both_hold_s01e02(world: &World) -> (Engine, TitleId, TitleId) {
    video(world, THEIRS);
    video(world, OURS);
    let (engine, wanted) = scan_want_refresh(world).await;
    let (scanned, _) = holding(world, THEIRS.trim_start_matches("films/")).await;
    (engine, wanted, scanned.id)
}

/// Refreshes the Title from the source, as a `title_refresh` does.
async fn refresh_again(world: &World, wanted: &TitleId) {
    let bus = world.bus.clone();
    let wanted = wanted.clone();
    world
        .store
        .call(move |c| {
            let today = bowerbird_core::date::today();
            want::refresh_title(c, &bus, &wanted, &show(true), &today)
        })
        .await
        .unwrap();
}

/// How many `not_merged` Warnings were ever raised.
async fn not_merged_raised(world: &World) -> i64 {
    world
        .store
        .call(|c| {
            Ok(c.query_row(
                "SELECT count(*) FROM event WHERE name = 'warning_raised'
                 AND json_extract(payload, '$.warning.kind') = 'not_merged'",
                [],
                |row| row.get(0),
            )?)
        })
        .await
        .unwrap()
}

/// Both Titles hold a file for S01E02, and one Part takes one file: the scan's Title keeps
/// the id, and each keeps its file. The Want's Title gets one Warning naming both (#1580).
#[tokio::test(start_paused = true)]
async fn a_refresh_leaves_the_id_off_when_both_hold_the_same_episode() {
    let world = World::new();

    let (_engine, wanted, scanned) = both_hold_s01e02(&world).await;

    assert_ne!(scanned, wanted, "two Titles");
    assert_eq!(holders(&world).await, std::slice::from_ref(&scanned));
    let (title, state) = holding(&world, OURS.trim_start_matches("films/")).await;
    assert_eq!(
        (title.id, title.ids.tvdb_id, state),
        (wanted.clone(), None, PartState::Available)
    );
    let open = world.open_warnings(WarningKind::NotMerged).await;
    assert_eq!(open.len(), 1);
    let named: Vec<&TitleId> = open[0].titles.iter().map(|title| &title.id).collect();
    assert_eq!(
        (open[0].title.as_ref().map(|title| &title.id), named),
        (Some(&wanted), vec![&scanned])
    );
    assert_eq!(open[0].reason.as_deref(), Some("both hold or fetch S01E02"));
}

/// The next refresh learns the id again and finds the two still apart: no second Warning.
#[tokio::test(start_paused = true)]
async fn a_later_refresh_raises_no_second_not_merged() {
    let world = World::new();
    let (_engine, wanted, _) = both_hold_s01e02(&world).await;

    refresh_again(&world, &wanted).await;
    refresh_again(&world, &wanted).await;

    assert_eq!(not_merged_raised(&world).await, 1);
    assert_eq!(world.open_warnings(WarningKind::NotMerged).await.len(), 1);
}

/// The scan's Title is refreshed first and learns the TMDB id the Want's Title holds: kept
/// apart, it gets a `not_merged`. That Warning does not keep it apart when the Want's Title
/// is refreshed next: the two merge and the Warning closes.
#[tokio::test(start_paused = true)]
async fn not_merged_does_not_stop_the_merge_that_closes_it() {
    let world = World::new();
    video(&world, THEIRS);
    let plugins = Plugins {
        metadata_source: Arc::new(Source(show(true))),
        download_client: Arc::new(|| None),
        ..world.plugins()
    };
    let engine = world.engine(world.settings(), plugins);
    engine.scan_library().await.unwrap().unwrap();
    let wanted = wanted(&world).await;
    let (scanned, _) = holding(&world, THEIRS.trim_start_matches("films/")).await;

    refresh_again(&world, &scanned.id).await;
    let open = world.open_warnings(WarningKind::NotMerged).await;
    assert_eq!(open.len(), 1);
    assert_eq!(
        open[0].reason.as_deref(),
        Some("Tin Orchard (2024) has a Profile")
    );

    refresh_again(&world, &wanted).await;
    assert_eq!(holders(&world).await, std::slice::from_ref(&wanted));
    assert!(world.open_warnings(WarningKind::NotMerged).await.is_empty());
}

/// Removing the Title that holds the id settles it: the Warning closes, and a later refresh
/// raises none, though the removed Title keeps the id.
#[tokio::test(start_paused = true)]
async fn removing_the_holder_closes_not_merged() {
    let world = World::new();
    let (engine, wanted, scanned) = both_hold_s01e02(&world).await;

    engine
        .remove_title(scanned.clone(), Commit::Apply, "local".into(), None)
        .await
        .unwrap();
    assert!(world.open_warnings(WarningKind::NotMerged).await.is_empty());

    refresh_again(&world, &wanted).await;
    assert_eq!(not_merged_raised(&world).await, 1);
    assert!(world.open_warnings(WarningKind::NotMerged).await.is_empty());
    assert_eq!(holders(&world).await, [scanned]);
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

/// The scan adopts the folder and the Want's Title is matched with no TVDB id. Then the scan's
/// Title is matched, and the source never gives the TVDB id (#1539): its match names the
/// Want's Title by TMDB id. `chosen` runs on the scan's Title and the Want's before the match.
async fn scan_want_match_adopted(
    world: &World,
    chosen: impl FnOnce(&rusqlite::Connection, &TitleId, &TitleId) + Send + 'static,
) -> (TitleId, TitleId) {
    let plugins = Plugins {
        metadata_source: Arc::new(Source(show(false))),
        download_client: Arc::new(|| None),
        ..world.plugins()
    };
    let engine = world.engine(world.settings(), plugins);
    engine.scan_library().await.unwrap().unwrap();
    let wanted = wanted(world).await;
    let [scanned]: [TitleId; 1] = holders(world).await.try_into().unwrap();
    let ids = (scanned.clone(), wanted.clone());
    world
        .store
        .call(move |c| {
            chosen(c, &ids.0, &ids.1);
            Ok(())
        })
        .await
        .unwrap();
    engine.match_adopted_at(now()).await.unwrap();
    (scanned, wanted)
}

/// Every Title, by id.
async fn titles(world: &World) -> Vec<TitleId> {
    world
        .store
        .call(|c| {
            let mut statement = c.prepare("SELECT id FROM title ORDER BY id")?;
            let rows = statement.query_map([], |row| row.get(0))?;
            Ok(rows.collect::<Result<Vec<TitleId>, _>>()?)
        })
        .await
        .unwrap()
}

/// The scan's Title joins the Want's: its file feeds the Want, and its TVDB id comes along.
#[tokio::test(start_paused = true)]
async fn an_adopted_title_whose_match_names_a_held_one_joins_it() {
    let world = World::new();
    let file = format!("{FOLDER}/Season 01/Tin Orchard - S01E02.mkv");
    video(&world, &file);

    let (_, wanted) = scan_want_match_adopted(&world, |_, _, _| {}).await;

    assert_eq!(titles(&world).await, std::slice::from_ref(&wanted));
    let (title, state) = holding(&world, file.trim_start_matches("films/")).await;
    assert_eq!(
        (title.id, title.ids.tvdb_id, state),
        (wanted, Some(TVDB), PartState::Available)
    );
    assert!(world.path(&file).exists(), "the file stays where it is");
}

/// A removed Want's Title keeps the scan's apart: joining would hide its files too.
#[tokio::test(start_paused = true)]
async fn an_adopted_title_stays_apart_from_a_removed_one() {
    let world = World::new();
    let file = format!("{FOLDER}/Season 01/Tin Orchard - S01E02.mkv");
    video(&world, &file);

    let (scanned, _) = scan_want_match_adopted(&world, |c, _, wanted| {
        want::remove_title(c, wanted, "local").unwrap();
    })
    .await;

    assert_eq!(titles(&world).await.len(), 2);
    let (title, _) = holding(&world, file.trim_start_matches("films/")).await;
    assert_eq!((&title.id, title.ids.tmdb_id), (&scanned, None));
}

/// Both Titles hold a file for S01E02: they stay two, and the scan's stays unmatched.
#[tokio::test(start_paused = true)]
async fn an_adopted_title_stays_apart_when_both_hold_the_same_episode() {
    let world = World::new();
    let theirs = format!("{FOLDER}/Season 01/Tin Orchard - S01E02.mkv");
    let ours = "films/Tin Orchard (2024)/Season 01/Tin Orchard - S01E02.mkv";
    video(&world, &theirs);
    video(&world, ours);

    let (scanned, wanted) = scan_want_match_adopted(&world, |_, _, _| {}).await;

    let (title, _) = holding(&world, theirs.trim_start_matches("films/")).await;
    assert_eq!((&title.id, title.ids.tmdb_id), (&scanned, None));
    let (title, state) = holding(&world, ours.trim_start_matches("films/")).await;
    assert_eq!((title.id, state), (wanted, PartState::Available));
}

/// A person's choice on the scan's Title keeps it apart, though no episode meets.
#[tokio::test(start_paused = true)]
async fn an_adopted_title_a_person_chose_for_stays_apart() {
    let world = World::new();
    let file = format!("{FOLDER}/Season 01/Tin Orchard - S01E02.mkv");
    video(&world, &file);

    let (scanned, wanted) = scan_want_match_adopted(&world, |c, id, _| {
        let change = want::TitleChange {
            profile_id: None,
            never_upgrade: Some(true),
        };
        want::set_title_in(c, id, &change).unwrap();
    })
    .await;

    assert_eq!(titles(&world).await, {
        let mut both = vec![scanned.clone(), wanted];
        both.sort();
        both
    });
    let (title, _) = holding(&world, file.trim_start_matches("films/")).await;
    assert_eq!((&title.id, title.ids.tmdb_id), (&scanned, None));
}
