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

use std::collections::BTreeSet;
use std::sync::Arc;

use bowerbird_core::id::{ProfileId, TitleId, UserId};
use bowerbird_core::plugin::{
    MetadataSource, PartMetadata, ReleaseDates, ShowStatus, TitleMetadata, TitleQuery,
};
use bowerbird_core::{
    CallContext, Caller, ExternalIds, KeptApart, Kind, OperationError, PartState, Percent, Scope,
    Selection, Title, WarningKind,
};
use bowerbird_engine::{Engine, Plugins};
use bowerbird_library::LibraryConfig;
use bowerbird_wants::want::{self, Commit, NewWant};
use common::{WEEK, World, now};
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
    listing(3, Some(TMDB), tvdb.then_some(TVDB))
}

/// The show with aired episodes S01E01 to S01E`episodes`, by the ids given.
fn listing(episodes: u32, tmdb: Option<u64>, tvdb: Option<u64>) -> TitleMetadata {
    TitleMetadata {
        status: Some(ShowStatus::Continuing),
        ids: ExternalIds {
            tmdb_id: tmdb,
            tvdb_id: tvdb,
            ..ExternalIds::default()
        },
        parts: (1..=episodes)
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
        ..TitleMetadata::new(Kind::Show, "Tin Orchard", Some(2024))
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
    wanted_in(world, Scope::default()).await
}

/// [`wanted`] under `scope`.
async fn wanted_in(world: &World, scope: Scope) -> TitleId {
    wanted_listing(world, show(false), scope).await
}

/// A Want matched to `metadata` under `scope`.
async fn wanted_listing(world: &World, metadata: TitleMetadata, scope: Scope) -> TitleId {
    let bus = world.bus.clone();
    world
        .store
        .call(move |c| {
            let new = NewWant {
                kind: Kind::Show,
                name: metadata.name.clone(),
                year: metadata.year,
                ids: metadata.ids.clone(),
                scope,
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
                bowerbird_core::date::now_seconds(),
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
    let engine = refreshing(world, show(true));
    engine.scan_library().await.unwrap().unwrap();
    let wanted = wanted(world).await;
    refresh(world, &engine).await;
    (engine, wanted)
}

/// An Engine whose metadata source answers `refreshed`.
fn refreshing(world: &World, refreshed: TitleMetadata) -> Engine {
    let plugins = Plugins {
        metadata_source: Arc::new(Source(refreshed)),
        download_client: Arc::new(|| None),
        ..world.plugins()
    };
    world.engine(world.settings(), plugins)
}

/// The engine refreshes the Want's show a week after its match and learns the TVDB id.
async fn refresh(world: &World, engine: &Engine) {
    assert_eq!(holders(world).await.len(), 1, "only the scan's Title");
    let at = now() + WEEK;
    engine.refresh_titles_since(at, false).await.unwrap();
    engine.pace_at(at).await;
}

async fn state_of(world: &World, title: &TitleId, season: u32, number: u32) -> PartState {
    let title = title.clone();
    let parts = world
        .store
        .call(move |c| want::parts(c, &title))
        .await
        .unwrap();
    let part = parts
        .iter()
        .find(|part| (part.season, part.number) == (Some(season), Some(number)));
    part.unwrap_or_else(|| panic!("no S{season:02}E{number:02} in {parts:#?}"))
        .state
}

/// The scan's Title, by its TVDB id.
async fn scanned(world: &World) -> TitleId {
    let held = holders(world).await;
    assert_eq!(held.len(), 1, "{held:#?}");
    held[0].clone()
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

/// "Quiet Harbor" of `year`, its source name carrying the year, its episodes aired then.
fn quiet_harbor(year: u16) -> TitleMetadata {
    let mut metadata = listing(3, Some(TMDB), None);
    metadata.name = format!("Quiet Harbor ({year})");
    metadata.year = Some(year);
    for part in &mut metadata.parts {
        part.release_dates.air =
            (part.release_dates.air.as_ref()).map(|a| a.replace("2024", &year.to_string()));
    }
    metadata
}

/// The source names the show "Quiet Harbor (2018)", as TheTVDB does to tell namesakes apart.
/// A Want for it takes the folder's Title, as it does for a name without its year.
#[tokio::test(start_paused = true)]
async fn a_want_for_a_name_that_carries_its_year_takes_the_folders_title() {
    for source_name in ["Quiet Harbor", "Quiet Harbor (2018)"] {
        let world = World::new();
        let file = "films/Quiet Harbor (2018)/Season 01/Quiet Harbor - S01E02.mkv";
        video(&world, file);
        let mut metadata = quiet_harbor(2018);
        metadata.name = source_name.into();
        let engine = refreshing(&world, metadata.clone());
        engine.scan_library().await.unwrap().unwrap();
        let wanted = wanted_listing(&world, metadata, Scope::default()).await;
        let (title, state) = holding(&world, file.trim_start_matches("films/")).await;
        assert_eq!(
            (title.id, state, titles(&world).await.len()),
            (wanted, PartState::Available, 1),
            "source name {source_name:?}"
        );
    }
}

/// The Want comes first: the scan finds its Title by the name without the year.
#[tokio::test(start_paused = true)]
async fn a_scan_after_a_want_whose_name_carries_its_year_takes_the_wants_title() {
    let world = World::new();
    let file = "films/Quiet Harbor (2018)/Season 01/Quiet Harbor - S01E02.mkv";
    video(&world, file);
    let metadata = quiet_harbor(2018);
    let engine = refreshing(&world, metadata.clone());
    let wanted = wanted_listing(&world, metadata, Scope::default()).await;
    engine.scan_library().await.unwrap().unwrap();
    let (title, state) = holding(&world, file.trim_start_matches("films/")).await;
    assert_eq!(
        (title.id, state, titles(&world).await.len()),
        (wanted, PartState::Available, 1)
    );
}

/// An older namesake's Want does not take the folder of the newer show.
#[tokio::test(start_paused = true)]
async fn a_want_for_an_older_namesake_leaves_the_folders_title() {
    let world = World::new();
    let file = "films/Quiet Harbor (2018)/Season 01/Quiet Harbor - S01E02.mkv";
    video(&world, file);
    let metadata = quiet_harbor(1990);
    let engine = refreshing(&world, metadata.clone());
    engine.scan_library().await.unwrap().unwrap();
    let wanted = wanted_listing(&world, metadata, Scope::default()).await;
    let (title, _) = holding(&world, file.trim_start_matches("films/")).await;
    assert_ne!(title.id, wanted);
    assert_eq!(titles(&world).await.len(), 2);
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

/// #1575: a Want for season 1 takes the joining Title's S02E01 as `skipped`.
#[tokio::test(start_paused = true)]
async fn an_adopted_titles_episode_outside_the_wants_scope_is_skipped() {
    let world = World::new();
    let file = format!("{FOLDER}/Season 02/Tin Orchard - S02E01.mkv");
    video(&world, &file);
    let engine = refreshing(&world, show(false));
    engine.scan_library().await.unwrap().unwrap();
    let season_one = Scope {
        selection: Selection::Chosen {
            seasons: BTreeSet::from([1]),
            parts: BTreeSet::new(),
            seasonless: false,
        },
        future: false,
        specials: false,
    };
    let wanted = wanted_in(&world, season_one).await;

    engine.match_adopted_at(now()).await.unwrap();

    assert_eq!(titles(&world).await, std::slice::from_ref(&wanted));
    let (title, state) = holding(&world, file.trim_start_matches("films/")).await;
    assert_eq!((title.id, state), (wanted, PartState::Skipped));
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
            locked: Some(true),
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

/// Matches the scan's Title to the show by TMDB id, as a background match does.
async fn match_scanned(
    world: &World,
    scanned: &TitleId,
) -> Result<(), bowerbird_core::store::StoreError> {
    let (bus, id) = (world.bus.clone(), scanned.clone());
    world
        .store
        .call(move |c| {
            let today = bowerbird_core::date::today();
            want::match_adopted(c, &bus, &id, &show(false), None, &today, None).map(|_| ())
        })
        .await
}

/// #1614: the refused match leaves one `not_merged` on the scan's Title naming the Want's,
/// however often it is tried.
#[tokio::test(start_paused = true)]
async fn an_adopted_title_kept_apart_gets_one_not_merged() {
    let world = World::new();
    video(&world, THEIRS);
    video(&world, OURS);

    let (scanned, wanted) = scan_want_match_adopted(&world, |_, _, _| {}).await;
    assert!(match_scanned(&world, &scanned).await.is_err());

    assert_eq!(not_merged_raised(&world).await, 1);
    let open = world.open_warnings(WarningKind::NotMerged).await;
    assert_eq!(open.len(), 1);
    let named: Vec<&TitleId> = open[0].titles.iter().map(|title| &title.id).collect();
    assert_eq!(
        (open[0].title.as_ref().map(|title| &title.id), named),
        (Some(&scanned), vec![&wanted])
    );
    assert_eq!(open[0].reason.as_deref(), Some("both hold or fetch S01E02"));
}

/// #3117: a `not_merged` serves its reason as a constant beside the words. A row an older
/// build stored, with only the words, serves `kept_apart`.
///
/// Mutation: `get` leaving out the fallback: the older row serves none.
#[tokio::test(start_paused = true)]
async fn a_not_merged_serves_its_reason_constant_and_an_older_row_kept_apart() {
    let world = World::new();
    video(&world, THEIRS);
    video(&world, OURS);

    let (scanned, _) = scan_want_match_adopted(&world, |_, _, _| {}).await;
    assert!(match_scanned(&world, &scanned).await.is_err());
    let open = world.open_warnings(WarningKind::NotMerged).await;
    assert_eq!(open[0].kept_apart, Some(KeptApart::BothHold));

    (world.store)
        .call(|c| {
            c.execute(
                "UPDATE warning SET body = json_remove(body, '$.kept_apart')",
                [],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    let open = world.open_warnings(WarningKind::NotMerged).await;
    assert_eq!(open[0].kept_apart, Some(KeptApart::KeptApart));
    assert_eq!(open[0].reason.as_deref(), Some("both hold or fetch S01E02"));
}

/// #2221: the refusal names the Title the match already is by name, never by its id.
#[tokio::test(start_paused = true)]
async fn a_refused_match_names_the_title_it_already_is() {
    let world = World::new();
    video(&world, THEIRS);
    video(&world, OURS);

    let (scanned, _) = scan_want_match_adopted(&world, |_, _, _| {}).await;
    let refused = match_scanned(&world, &scanned)
        .await
        .unwrap_err()
        .to_string();
    assert_eq!(
        refused,
        "Tin Orchard (2024) is this show already: both hold or fetch S01E02"
    );
}

/// #1614: once the person's choice is undone, the next match joins the two and closes the
/// Warning.
#[tokio::test(start_paused = true)]
async fn the_join_closes_the_adopted_titles_not_merged() {
    let world = World::new();
    let file = format!("{FOLDER}/Season 01/Tin Orchard - S01E02.mkv");
    video(&world, &file);
    let (scanned, wanted) = scan_want_match_adopted(&world, |c, id, _| {
        let change = want::TitleChange {
            profile_id: None,
            locked: Some(true),
        };
        want::set_title_in(c, id, &change).unwrap();
    })
    .await;
    let open = world.open_warnings(WarningKind::NotMerged).await;
    assert_eq!(open.len(), 1);
    assert_eq!(
        open[0].reason.as_deref(),
        Some("Tin Orchard (2024) is Locked")
    );

    let id = scanned.clone();
    world
        .store
        .call(move |c| {
            let change = want::TitleChange {
                profile_id: None,
                locked: Some(false),
            };
            want::set_title_in(c, &id, &change)
        })
        .await
        .unwrap();
    match_scanned(&world, &scanned).await.unwrap();

    assert_eq!(titles(&world).await, [wanted]);
    assert!(world.open_warnings(WarningKind::NotMerged).await.is_empty());
}

/// #1575: a Want for season 1 takes the scan's S02E01 as `skipped`, so nothing upgrades it,
/// and its file stays.
#[tokio::test(start_paused = true)]
async fn a_moved_episode_outside_the_wants_scope_is_skipped_with_its_file_kept() {
    let world = World::new();
    let file = format!("{FOLDER}/Season 02/Tin Orchard - S02E01.mkv");
    video(&world, &file);
    let engine = refreshing(&world, show(true));
    engine.scan_library().await.unwrap().unwrap();
    let season_one = Scope {
        selection: Selection::Chosen {
            seasons: BTreeSet::from([1]),
            parts: BTreeSet::new(),
            seasonless: false,
        },
        future: false,
        specials: false,
    };
    let wanted = wanted_in(&world, season_one).await;

    refresh(&world, &engine).await;

    assert_eq!(holders(&world).await, std::slice::from_ref(&wanted));
    let (title, state) = holding(&world, file.trim_start_matches("films/")).await;
    assert_eq!((title.id, state), (wanted, PartState::Skipped));
    assert!(world.path(&file).exists(), "the file stays where it is");
}

/// #1575: a moved Part was known before, so a Want for every episode but no later ones
/// takes the scan's S02E01 as `available`.
#[tokio::test(start_paused = true)]
async fn a_moved_episode_counts_as_known_before_the_want() {
    let world = World::new();
    video(
        &world,
        &format!("{FOLDER}/Season 02/Tin Orchard - S02E01.mkv"),
    );
    let engine = refreshing(&world, show(true));
    engine.scan_library().await.unwrap().unwrap();
    let every_episode = Scope {
        selection: Selection::All,
        future: false,
        specials: false,
    };
    let wanted = wanted_in(&world, every_episode).await;

    refresh(&world, &engine).await;

    assert_eq!(state_of(&world, &wanted, 2, 1).await, PartState::Available);
}

/// #1575: the matched scan's Title holds an aired S01E04 with no file, `skipped` since
/// nobody asked for it. A Want that takes later episodes takes it as `missing`. S01E05,
/// which the refresh does not list, stays `skipped`: an unlisted episode is not searched.
#[tokio::test(start_paused = true)]
async fn a_moved_episode_the_want_takes_is_missing_and_an_unlisted_one_stays_skipped() {
    let world = World::new();
    video(
        &world,
        &format!("{FOLDER}/Season 01/Tin Orchard - S01E02.mkv"),
    );
    let engine = refreshing(&world, listing(4, Some(TMDB), Some(TVDB)));
    engine.scan_library().await.unwrap().unwrap();
    let scanned = scanned(&world).await;
    let (bus, id) = (world.bus.clone(), scanned.clone());
    world
        .store
        .call(move |c| {
            let metadata = listing(5, None, Some(TVDB));
            let today = bowerbird_core::date::today();
            want::match_adopted(c, &bus, &id, &metadata, None, &today, None)
        })
        .await
        .unwrap();
    assert_eq!(state_of(&world, &scanned, 1, 4).await, PartState::Skipped);
    let wanted = wanted(&world).await;

    refresh(&world, &engine).await;

    assert_eq!(holders(&world).await, std::slice::from_ref(&wanted));
    assert_eq!(state_of(&world, &wanted, 1, 4).await, PartState::Missing);
    assert_eq!(state_of(&world, &wanted, 1, 5).await, PartState::Skipped);
}

/// #1575: the scan's S01E04 file is gone and a person answered `remove`. A Want for everything
/// leaves it `skipped`: nothing a person let go turns back on.
#[tokio::test(start_paused = true)]
async fn a_moved_episode_whose_file_a_person_let_go_stays_skipped() {
    let mut world = World::new();
    let mut libraries = (*common::library(&[("films", world.path("films"))])).clone();
    for library in libraries.values_mut() {
        library.ask_before_dropping_more_than = Percent::whole(100);
    }
    world.library_config = LibraryConfig::new(tokio::sync::watch::channel(Arc::new(libraries)).1);
    let gone = format!("{FOLDER}/Season 01/Tin Orchard - S01E04.mkv");
    video(
        &world,
        &format!("{FOLDER}/Season 01/Tin Orchard - S01E02.mkv"),
    );
    video(&world, &gone);
    let engine = refreshing(&world, listing(4, Some(TMDB), Some(TVDB)));
    engine.scan_library().await.unwrap().unwrap();
    std::fs::remove_file(world.path(&gone)).unwrap();
    engine.scan_library().await.unwrap().unwrap();
    let warnings = world.open_warnings(WarningKind::FileGone).await;
    assert_eq!(warnings.len(), 1, "{warnings:#?}");
    let registry = world.registry_with(&common::profiles(serde_json::json!({})), &engine);
    let context = CallContext {
        caller: Caller::User(UserId::generate()),
    };
    let input = serde_json::json!({ "warning_id": warnings[0].id, "answer": "remove" });
    let answered = registry
        .call(context, "warning_answer", input)
        .await
        .unwrap();
    assert_eq!(answered["title_removed"], false, "S01E02 keeps it");
    let wanted = wanted(&world).await;

    refresh(&world, &engine).await;

    assert_eq!(holders(&world).await, std::slice::from_ref(&wanted));
    assert_eq!(state_of(&world, &wanted, 1, 4).await, PartState::Skipped);
}

/// #1659: the scan's Title holds S01E02 by air date only; the Want's by number.
#[tokio::test(start_paused = true)]
async fn an_aired_file_for_an_episode_the_held_title_has_keeps_them_apart() {
    let world = World::new();
    video(
        &world,
        &format!("{FOLDER}/Season 01/Tin Orchard - 2024-01-02.mkv"),
    );
    video(&world, OURS);

    let (scanned, wanted) = scan_want_match_adopted(&world, |_, _, _| {}).await;

    assert_eq!(titles(&world).await.len(), 2, "kept apart");
    let open = world.open_warnings(WarningKind::NotMerged).await;
    assert_eq!(open.len(), 1);
    let named: Vec<&TitleId> = open[0].titles.iter().map(|title| &title.id).collect();
    assert_eq!(
        (open[0].title.as_ref().map(|title| &title.id), named),
        (Some(&scanned), vec![&wanted])
    );
    assert_eq!(open[0].reason.as_deref(), Some("both hold or fetch S01E02"));
}

/// #1659: a file named by Absolute number is the same episode too.
#[tokio::test(start_paused = true)]
async fn an_absolute_file_for_an_episode_the_held_title_has_keeps_them_apart() {
    let world = World::new();
    video(
        &world,
        &format!("{FOLDER}/Season 01/[Fansub] Tin Orchard - 02 (1080p).mkv"),
    );
    video(&world, OURS);

    scan_want_match_adopted(&world, |_, _, _| {}).await;

    assert_eq!(titles(&world).await.len(), 2, "kept apart");
    let open = world.open_warnings(WarningKind::NotMerged).await;
    assert_eq!(open.len(), 1);
    assert_eq!(open[0].reason.as_deref(), Some("both hold or fetch S01E02"));
}

/// #1659: the refresh that learns the id finds the same overlap.
#[tokio::test(start_paused = true)]
async fn a_refresh_keeps_an_aired_file_apart_from_the_same_numbered_one() {
    let world = World::new();
    let aired = format!("{FOLDER}/Season 01/Tin Orchard - 2024-01-02.mkv");
    video(&world, &aired);
    video(&world, OURS);

    let (_engine, wanted) = scan_want_refresh(&world).await;

    assert_eq!(titles(&world).await.len(), 2, "kept apart");
    let (title, _) = holding(&world, aired.trim_start_matches("films/")).await;
    assert_ne!(title.id, wanted);
    let open = world.open_warnings(WarningKind::NotMerged).await;
    assert_eq!(open.len(), 1);
    assert_eq!(open[0].reason.as_deref(), Some("both hold or fetch S01E02"));
}

/// #1659: an aired file for an episode the Want's Title has no file for joins it, and lands
/// on that episode's Part, not on a second Part for the same episode.
#[tokio::test(start_paused = true)]
async fn an_aired_file_joins_onto_the_numbered_episode() {
    let world = World::new();
    let aired = format!("{FOLDER}/Season 01/Tin Orchard - 2024-01-02.mkv");
    video(&world, &aired);

    let (_, wanted) = scan_want_match_adopted(&world, |_, _, _| {}).await;

    assert_eq!(titles(&world).await, std::slice::from_ref(&wanted));
    let id = wanted.clone();
    let parts = world
        .store
        .call(move |c| want::parts(c, &id))
        .await
        .unwrap();
    let numbering: Vec<_> = parts.iter().map(|p| (p.season, p.number)).collect();
    assert_eq!(
        numbering,
        [(Some(1), Some(1)), (Some(1), Some(2)), (Some(1), Some(3))]
    );
    assert_eq!(state_of(&world, &wanted, 1, 2).await, PartState::Available);
}

/// #1659: an aired file for an episode only the scan's Title has still moves with its Part.
#[tokio::test(start_paused = true)]
async fn an_aired_file_for_another_episode_still_joins() {
    let world = World::new();
    video(
        &world,
        &format!("{FOLDER}/Season 01/Tin Orchard - 2024-01-03.mkv"),
    );
    video(&world, OURS);

    let (_, wanted) = scan_want_match_adopted(&world, |_, _, _| {}).await;

    assert_eq!(titles(&world).await, std::slice::from_ref(&wanted));
    assert_eq!(state_of(&world, &wanted, 1, 2).await, PartState::Available);
    assert_eq!(state_of(&world, &wanted, 1, 3).await, PartState::Available);
}

/// Tin Orchard's S01E01 to S01E03 and S02E01, by the ids given, and a Scope of season 1.
fn two_seasons(tvdb: Option<u64>) -> (TitleMetadata, Scope) {
    let mut listed = listing(3, Some(TMDB), tvdb);
    let mut s02 = listed.parts[0].clone();
    s02.season = Some(2);
    s02.number = Some(1);
    s02.release_dates.air = Some("2024-02-01".into());
    listed.parts.push(s02);
    let season_one = Scope {
        selection: Selection::Chosen {
            seasons: BTreeSet::from([1]),
            parts: BTreeSet::new(),
            seasonless: false,
        },
        future: false,
        specials: false,
    };
    (listed, season_one)
}

/// #1658: the Want takes season 1 only, and its listing has S02E01, `skipped`. The scan's
/// Title holds S02E01; the join gives the Want's S02E01 a file, and it stays `skipped`.
#[tokio::test(start_paused = true)]
async fn a_joined_file_on_a_part_outside_the_scope_stays_skipped() {
    let world = World::new();
    let file = format!("{FOLDER}/Season 02/Tin Orchard - S02E01.mkv");
    video(&world, &file);
    let (listed, season_one) = two_seasons(None);
    let engine = refreshing(&world, listed.clone());
    engine.scan_library().await.unwrap().unwrap();
    let wanted = wanted_listing(&world, listed, season_one).await;
    assert_eq!(state_of(&world, &wanted, 2, 1).await, PartState::Skipped);

    engine.match_adopted_at(now()).await.unwrap();

    assert_eq!(titles(&world).await, std::slice::from_ref(&wanted));
    let (title, state) = holding(&world, file.trim_start_matches("films/")).await;
    assert_eq!((title.id, state), (wanted, PartState::Skipped));
}

/// #1658: the same through a refresh that brings the scan's TVDB id: the Want's S02E01 gains
/// the scan's file and stays `skipped`, the file kept.
#[tokio::test(start_paused = true)]
async fn a_merged_file_on_a_part_outside_the_scope_stays_skipped() {
    let world = World::new();
    let file = format!("{FOLDER}/Season 02/Tin Orchard - S02E01.mkv");
    video(&world, &file);
    let (listed, season_one) = two_seasons(Some(TVDB));
    let engine = refreshing(&world, listed);
    engine.scan_library().await.unwrap().unwrap();
    let wanted = wanted_listing(&world, two_seasons(None).0, season_one).await;
    assert_eq!(state_of(&world, &wanted, 2, 1).await, PartState::Skipped);

    refresh(&world, &engine).await;

    assert_eq!(holders(&world).await, std::slice::from_ref(&wanted));
    let (title, state) = holding(&world, file.trim_start_matches("films/")).await;
    assert_eq!((title.id, state), (wanted, PartState::Skipped));
    assert!(world.path(&file).exists(), "the file stays where it is");
}

/// The scan's Title holds S01E02 twice: by number and by air date. The Want's holds nothing.
fn s01e02_twice(world: &World) {
    video(world, THEIRS);
    video(
        world,
        &format!("{FOLDER}/Season 01/Tin Orchard - 2024-01-02.mkv"),
    );
}

/// #1708: both of the scan's S01E02 files pair with the Want's one S01E02. Joined, that Part
/// would hold two files: the two stay apart with one Warning.
#[tokio::test(start_paused = true)]
async fn an_episode_held_twice_keeps_the_adopted_title_apart() {
    let world = World::new();
    s01e02_twice(&world);

    let (scanned, wanted) = scan_want_match_adopted(&world, |_, _, _| {}).await;

    assert_eq!(titles(&world).await.len(), 2, "kept apart");
    let open = world.open_warnings(WarningKind::NotMerged).await;
    assert_eq!(open.len(), 1);
    let named: Vec<&TitleId> = open[0].titles.iter().map(|title| &title.id).collect();
    assert_eq!(
        (open[0].title.as_ref().map(|title| &title.id), named),
        (Some(&scanned), vec![&wanted])
    );
    assert_eq!(
        open[0].reason.as_deref(),
        Some("Tin Orchard (2024) holds S01E02 twice")
    );
}

/// #1708: the refresh that learns the id keeps them apart the same way.
#[tokio::test(start_paused = true)]
async fn a_refresh_keeps_a_title_holding_an_episode_twice_apart() {
    let world = World::new();
    s01e02_twice(&world);

    let (_engine, wanted) = scan_want_refresh(&world).await;

    assert_eq!(titles(&world).await.len(), 2, "kept apart");
    let (title, _) = holding(&world, THEIRS.trim_start_matches("films/")).await;
    assert_ne!(title.id, wanted);
    let open = world.open_warnings(WarningKind::NotMerged).await;
    assert_eq!(open.len(), 1);
    assert_eq!(
        open[0].reason.as_deref(),
        Some("Tin Orchard (2024) holds S01E02 twice")
    );
}
