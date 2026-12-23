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

use crate::common;

use std::collections::BTreeSet;
use std::sync::Arc;

use bowerbird_core::id::{ProfileId, TitleId};
use bowerbird_core::plugin::{
    MetadataSource, PartMetadata, ReleaseDates, ShowStatus, TitleMetadata, TitleQuery,
};
use bowerbird_core::{
    ExternalIds, KeptApart, Kind, OperationError, PartState, Percent, Scope, Selection, Title,
    Warning, WarningKind,
};
use bowerbird_library::LibraryConfig;
use bowerbird_wants::want::{self, Commit, NewWant};
use common::{Rig, WEEK, World, now};
use futures::FutureExt as _;
use futures::future::{self, BoxFuture};
use serde_json::json;

const TMDB: u64 = 900_301;
const TVDB: u64 = 99;
/// The scan's S01E02 and the Want's.
const THEIRS: &str = "films/Tin Orchard (2024) [tvdbid-99]/Season 01/Tin Orchard - S01E02.mkv";
const OURS: &str = "films/Tin Orchard (2024)/Season 01/Tin Orchard - S01E02.mkv";
/// The scan's S01E02 by air date, and its S02E01.
const AIRED: &str = "films/Tin Orchard (2024) [tvdbid-99]/Season 01/Tin Orchard - 2024-01-02.mkv";
const S02E01: &str = "films/Tin Orchard (2024) [tvdbid-99]/Season 02/Tin Orchard - S02E01.mkv";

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
    wanted_listing(world, show(false), Scope::default()).await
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

/// The Title holding the live file at `path` under the temp folder, and the file's Part state.
async fn holding(world: &World, path: &str) -> (Title, PartState) {
    let path = path.trim_start_matches("films/").to_owned();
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

/// An Engine over `world` whose metadata source answers `answer`.
fn asking(world: World, answer: TitleMetadata) -> Rig {
    Rig::with(world, json!({}), |plugins| {
        plugins.metadata_source = Arc::new(Source(answer));
        plugins.download_client = Arc::new(|| None);
    })
}

/// The scan adopts the folder, then the Want's Title is matched and the engine refreshes it.
async fn scan_want_refresh(world: World) -> (Rig, TitleId) {
    let rig = asking(world, show(true));
    rig.engine.scan_library().await.unwrap().unwrap();
    let wanted = wanted(&rig).await;
    refresh(&rig).await;
    (rig, wanted)
}

/// The engine refreshes the Want's show a week after its match and learns the TVDB id.
async fn refresh(rig: &Rig) {
    assert_eq!(holders(rig).await.len(), 1, "only the scan's Title");
    let at = now() + WEEK;
    rig.engine.refresh_titles_since(at, false).await.unwrap();
    rig.engine.pace_at(at).await;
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

/// The refreshed Title takes the scan's in with its files, and the Want no longer looks for an
/// episode on disk. An episode the source does not list moves too, and a Warning names it.
#[tokio::test(start_paused = true)]
async fn a_refresh_merges_the_title_that_holds_the_id() {
    let world = World::new();
    video(&world, THEIRS);
    video(&world, S02E01);

    let (rig, wanted) = scan_want_refresh(world).await;

    assert_eq!(holders(&rig).await, std::slice::from_ref(&wanted));
    for file in [THEIRS, S02E01] {
        let (title, state) = holding(&rig, file).await;
        let held = (&title.id, state);
        assert_eq!(held, (&wanted, PartState::Available), "{file}");
        assert!(rig.path(file).exists(), "the file stays: {file}");
    }
    let unlisted = rig.open_warnings(WarningKind::PartsUnlisted).await;
    assert_eq!(unlisted.len(), 1);
    let message = &unlisted[0].message;
    assert!(message.contains("S02E01"), "{message}");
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
    let sql = "SELECT count(*) FROM event WHERE name = 'warning_raised'
               AND json_extract(payload, '$.warning.kind') = 'not_merged'";
    world.count(sql).await
}

/// The Title a Warning is about, and those it names beside it.
fn named(warning: &Warning) -> (Option<&TitleId>, Vec<&TitleId>) {
    let beside = warning.titles.iter().map(|title| &title.id).collect();
    (warning.title.as_ref().map(|title| &title.id), beside)
}

/// Both Titles hold a file for S01E02, and one Part takes one file: the scan's Title keeps
/// the id, and each keeps its file. The Want's Title gets one Warning naming both (#1580),
/// and later refreshes no second. Removing the holder closes it, and a refresh after that
/// raises none, though the removed Title keeps the id.
#[tokio::test(start_paused = true)]
async fn a_refresh_leaves_the_id_off_when_both_hold_an_episode_until_the_holder_is_removed() {
    let world = World::new();
    video(&world, THEIRS);
    video(&world, OURS);
    let (rig, wanted) = scan_want_refresh(world).await;
    let (scanned, _) = holding(&rig, THEIRS).await;
    let open = || rig.open_warnings(WarningKind::NotMerged);

    assert_ne!(scanned.id, wanted, "refreshed: two Titles");
    let holder = std::slice::from_ref(&scanned.id);
    assert_eq!(holders(&rig).await, holder, "refreshed");
    let (title, state) = holding(&rig, OURS).await;
    assert_eq!(
        (&title.id, title.ids.tvdb_id, state),
        (&wanted, None, PartState::Available),
        "refreshed"
    );
    let warned = open().await;
    assert_eq!(warned.len(), 1, "refreshed");
    assert_eq!(named(&warned[0]), (Some(&wanted), vec![&scanned.id]));
    let reason = warned[0].reason.as_deref();
    assert_eq!(reason, Some("both hold or fetch S01E02"), "refreshed");

    refresh_again(&rig, &wanted).await;
    refresh_again(&rig, &wanted).await;
    assert_eq!(not_merged_raised(&rig).await, 1, "refreshed again");
    assert_eq!(open().await.len(), 1, "refreshed again");

    let id = scanned.id.clone();
    let removed = (rig.engine).remove_title(id, Commit::Apply, "local".into(), None);
    removed.await.unwrap();
    assert!(open().await.is_empty(), "the holder removed");
    refresh_again(&rig, &wanted).await;
    assert_eq!(not_merged_raised(&rig).await, 1, "refreshed after that");
    assert!(open().await.is_empty(), "refreshed after that");
    assert_eq!(holders(&rig).await, holder, "refreshed after that");
}

/// The scan's Title is refreshed first and learns the TMDB id the Want's Title holds: kept
/// apart, it gets a `not_merged`. That Warning does not keep it apart when the Want's Title
/// is refreshed next: the two merge and the Warning closes.
#[tokio::test(start_paused = true)]
async fn not_merged_does_not_stop_the_merge_that_closes_it() {
    let world = World::new();
    video(&world, THEIRS);
    let rig = asking(world, show(true));
    rig.engine.scan_library().await.unwrap().unwrap();
    let wanted = wanted(&rig).await;
    let (scanned, _) = holding(&rig, THEIRS).await;

    refresh_again(&rig, &scanned.id).await;
    let open = rig.open_warnings(WarningKind::NotMerged).await;
    assert_eq!(open.len(), 1);
    assert_eq!(
        open[0].reason.as_deref(),
        Some("Tin Orchard (2024) has a Profile")
    );

    refresh_again(&rig, &wanted).await;
    assert_eq!(holders(&rig).await, std::slice::from_ref(&wanted));
    assert!(rig.open_warnings(WarningKind::NotMerged).await.is_empty());
}

/// The scan adopts the folder and the Want's Title is matched with no TVDB id. Then the scan's
/// Title is matched, and the source never gives the TVDB id (#1539): its match names the
/// Want's Title by TMDB id. `chosen` runs on the scan's Title and the Want's before the match.
/// Returns the two in that order.
async fn scan_want_match_adopted(
    world: World,
    chosen: impl FnOnce(&rusqlite::Connection, &TitleId, &TitleId) + Send + 'static,
) -> (Rig, TitleId, TitleId) {
    let rig = asking(world, show(false));
    rig.engine.scan_library().await.unwrap().unwrap();
    let wanted = wanted(&rig).await;
    let [scanned]: [TitleId; 1] = holders(&rig).await.try_into().unwrap();
    let ids = (scanned.clone(), wanted.clone());
    (rig.store)
        .call(move |c| {
            chosen(c, &ids.0, &ids.1);
            Ok(())
        })
        .await
        .unwrap();
    rig.engine.match_adopted_at(now()).await.unwrap();
    (rig, scanned, wanted)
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

/// The folder says "Quiet Harbor (2018)", and the source may name the show so too, as TheTVDB
/// does to tell namesakes apart. The Want and the scan share one Title whichever comes first;
/// an older namesake's Want leaves the folder's alone.
#[tokio::test(start_paused = true)]
async fn a_want_and_a_scan_share_a_title_when_the_name_carries_its_year() {
    let file = "films/Quiet Harbor (2018)/Season 01/Quiet Harbor - S01E02.mkv";
    for (source_name, year, want_first, shared) in [
        ("Quiet Harbor", 2018, false, true),
        ("Quiet Harbor (2018)", 2018, false, true),
        ("Quiet Harbor (2018)", 2018, true, true),
        ("Quiet Harbor (1990)", 1990, false, false),
    ] {
        let case = format!("source name {source_name:?}, want first: {want_first}");
        let world = World::new();
        video(&world, file);
        let mut metadata = quiet_harbor(year);
        metadata.name = source_name.into();
        let rig = asking(world, metadata.clone());
        let mut wanted = None;
        if want_first {
            wanted = Some(wanted_listing(&rig, metadata.clone(), Scope::default()).await);
        }
        rig.engine.scan_library().await.unwrap().unwrap();
        if !want_first {
            wanted = Some(wanted_listing(&rig, metadata, Scope::default()).await);
        }
        let (title, state) = holding(&rig, file).await;
        assert_eq!(Some(title.id) == wanted, shared, "{case}");
        let titles = titles(&rig).await.len();
        assert_eq!(titles, if shared { 1 } else { 2 }, "{case}");
        assert_eq!(state, PartState::Available, "{case}");
    }
}

/// The scan's Title joins the Want's: its file feeds the Want, and its TVDB id comes along. A
/// file named by air date lands on the numbered episode's Part, not on a second one, and joins
/// too when the Want's Title holds another episode (#1659).
#[tokio::test(start_paused = true)]
async fn an_adopted_title_whose_match_names_a_held_one_joins_it() {
    let aired_third = AIRED.replace("01-02", "01-03");
    for (theirs, ours, available) in [
        (THEIRS, None, vec![2]),
        (AIRED, None, vec![2]),
        (&*aired_third, Some(OURS), vec![2, 3]),
    ] {
        let world = World::new();
        for file in [Some(theirs), ours].into_iter().flatten() {
            video(&world, file);
        }

        let (rig, _, wanted) = scan_want_match_adopted(world, |_, _, _| {}).await;

        assert_eq!(
            titles(&rig).await,
            std::slice::from_ref(&wanted),
            "{theirs}"
        );
        let (title, state) = holding(&rig, theirs).await;
        assert_eq!(
            (&title.id, title.ids.tvdb_id, state),
            (&wanted, Some(TVDB), PartState::Available),
            "{theirs}"
        );
        assert!(rig.path(theirs).exists(), "the file stays: {theirs}");
        let id = wanted.clone();
        let parts = rig.store.call(move |c| want::parts(c, &id)).await.unwrap();
        let numbering: Vec<_> = parts.iter().map(|p| (p.season, p.number)).collect();
        let listed = [1, 2, 3].map(|number| (Some(1), Some(number)));
        assert_eq!(numbering, listed, "{theirs}");
        for number in available {
            let state = state_of(&rig, &wanted, 1, number).await;
            assert_eq!(state, PartState::Available, "{theirs}, E{number:02}");
        }
    }
}

/// A Want for season 1 takes the scan's S02E01 as `skipped`, so nothing upgrades it: new to
/// the Want (#1575) or listed there with no file (#1658), joined by a match of the scan's
/// Title or by a refresh that learns its id. A moved Part was known before, so a Want for
/// every episode but no later ones takes it as `available` (#1575).
#[tokio::test]
async fn a_joined_episode_reads_by_the_wants_scope_and_keeps_its_file() {
    let every_episode = Scope {
        selection: Selection::All,
        future: false,
        specials: false,
    };
    for (listed, refreshed, every) in [
        (false, false, false),
        (false, true, false),
        (true, false, false),
        (true, true, false),
        (false, true, true),
    ] {
        let why = format!("listed: {listed}, refreshed: {refreshed}, every: {every}");
        let world = World::new();
        video(&world, S02E01);
        let (two, season_one) = two_seasons(refreshed.then_some(TVDB));
        let (source, wants) = if listed {
            (two, two_seasons(None).0)
        } else {
            (show(refreshed), show(false))
        };
        let (scope, joined) = if every {
            (every_episode.clone(), PartState::Available)
        } else {
            (season_one, PartState::Skipped)
        };
        let rig = asking(world, source);
        rig.engine.scan_library().await.unwrap().unwrap();
        let wanted = wanted_listing(&rig, wants, scope).await;
        if listed {
            let state = state_of(&rig, &wanted, 2, 1).await;
            assert_eq!(state, PartState::Skipped, "before it joins: {why}");
        }

        if refreshed {
            refresh(&rig).await;
            let holder = std::slice::from_ref(&wanted);
            assert_eq!(holders(&rig).await, holder, "{why}");
        } else {
            rig.engine.match_adopted_at(now()).await.unwrap();
            assert_eq!(titles(&rig).await, std::slice::from_ref(&wanted), "{why}");
        }

        let (title, state) = holding(&rig, S02E01).await;
        assert_eq!((title.id, state), (wanted, joined), "{why}");
        assert!(rig.path(S02E01).exists(), "the file stays: {why}");
    }
}

/// A removed Want's Title keeps the scan's apart: joining would hide its files too.
#[tokio::test(start_paused = true)]
async fn an_adopted_title_stays_apart_from_a_removed_one() {
    let world = World::new();
    video(&world, THEIRS);

    let (rig, scanned, _) = scan_want_match_adopted(world, |c, _, wanted| {
        want::remove_title(c, wanted, "local").unwrap();
    })
    .await;

    assert_eq!(titles(&rig).await.len(), 2);
    let (title, _) = holding(&rig, THEIRS).await;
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

/// Both Titles hold a file for S01E02: they stay two, and the scan's stays unmatched under one
/// `not_merged` naming the Want's, however often it is tried (#1614). The refusal names the
/// Title it already is by name, never by its id (#2221). The Warning serves its reason as a
/// constant beside the words; a row an older build stored, with only the words, serves
/// `kept_apart` (#3117).
#[tokio::test(start_paused = true)]
async fn an_adopted_title_stays_apart_when_both_hold_the_same_episode() {
    let world = World::new();
    video(&world, THEIRS);
    video(&world, OURS);

    let (rig, scanned, wanted) = scan_want_match_adopted(world, |_, _, _| {}).await;
    let (title, _) = holding(&rig, THEIRS).await;
    let theirs = (&title.id, title.ids.tmdb_id);
    assert_eq!(theirs, (&scanned, None), "matched");
    let (title, state) = holding(&rig, OURS).await;
    let ours = (&title.id, state);
    assert_eq!(ours, (&wanted, PartState::Available), "matched");

    let refused = match_scanned(&rig, &scanned).await.unwrap_err();
    assert_eq!(
        refused.to_string(),
        "Tin Orchard (2024) is this show already: both hold or fetch S01E02"
    );
    assert_eq!(not_merged_raised(&rig).await, 1, "tried again");
    let open = rig.open_warnings(WarningKind::NotMerged).await;
    assert_eq!(open.len(), 1, "tried again");
    assert_eq!(named(&open[0]), (Some(&scanned), vec![&wanted]));
    let words = Some("both hold or fetch S01E02");
    assert_eq!(open[0].reason.as_deref(), words, "tried again");
    assert_eq!(open[0].kept_apart, Some(KeptApart::BothHold));

    (rig.store)
        .call(|c| {
            let sql = "UPDATE warning SET body = json_remove(body, '$.kept_apart')";
            Ok(c.execute(sql, [])?)
        })
        .await
        .unwrap();
    let open = rig.open_warnings(WarningKind::NotMerged).await;
    assert_eq!(open[0].kept_apart, Some(KeptApart::KeptApart), "older row");
    assert_eq!(open[0].reason.as_deref(), words, "older row");
}

/// A person's choice on the scan's Title keeps it apart, though no episode meets. Once it is
/// undone, the next match joins the two and closes the Warning (#1614).
#[tokio::test(start_paused = true)]
async fn an_adopted_title_a_person_chose_for_stays_apart_until_the_choice_is_undone() {
    let lock = |locked: bool| want::TitleChange {
        profile_id: None,
        locked: Some(locked),
    };
    let world = World::new();
    video(&world, THEIRS);
    let (rig, scanned, wanted) = scan_want_match_adopted(world, move |c, id, _| {
        want::set_title_in(c, id, &lock(true)).unwrap();
    })
    .await;

    let mut both = vec![scanned.clone(), wanted.clone()];
    both.sort();
    assert_eq!(titles(&rig).await, both, "locked");
    let (title, _) = holding(&rig, THEIRS).await;
    assert_eq!((&title.id, title.ids.tmdb_id), (&scanned, None), "locked");
    let open = rig.open_warnings(WarningKind::NotMerged).await;
    assert_eq!(open.len(), 1, "locked");
    let reason = open[0].reason.as_deref();
    assert_eq!(reason, Some("Tin Orchard (2024) is Locked"));

    let id = scanned.clone();
    (rig.store)
        .call(move |c| want::set_title_in(c, &id, &lock(false)))
        .await
        .unwrap();
    match_scanned(&rig, &scanned).await.unwrap();

    assert_eq!(titles(&rig).await, [wanted], "unlocked");
    let open = rig.open_warnings(WarningKind::NotMerged).await;
    assert!(open.is_empty(), "unlocked: {open:#?}");
}

/// #1575: the matched scan's Title holds an aired S01E04 with no file, `skipped` since
/// nobody asked for it. A Want that takes later episodes takes it as `missing`. S01E05,
/// which the refresh does not list, stays `skipped`: an unlisted episode is not searched.
#[tokio::test(start_paused = true)]
async fn a_moved_episode_the_want_takes_is_missing_and_an_unlisted_one_stays_skipped() {
    let world = World::new();
    video(&world, THEIRS);
    let rig = asking(world, listing(4, Some(TMDB), Some(TVDB)));
    rig.engine.scan_library().await.unwrap().unwrap();
    let [scanned]: [TitleId; 1] = holders(&rig).await.try_into().unwrap();
    let (bus, id) = (rig.bus.clone(), scanned.clone());
    (rig.store)
        .call(move |c| {
            let metadata = listing(5, None, Some(TVDB));
            let today = bowerbird_core::date::today();
            want::match_adopted(c, &bus, &id, &metadata, None, &today, None)
        })
        .await
        .unwrap();
    assert_eq!(state_of(&rig, &scanned, 1, 4).await, PartState::Skipped);
    let wanted = wanted(&rig).await;

    refresh(&rig).await;

    assert_eq!(holders(&rig).await, std::slice::from_ref(&wanted));
    assert_eq!(state_of(&rig, &wanted, 1, 4).await, PartState::Missing);
    assert_eq!(state_of(&rig, &wanted, 1, 5).await, PartState::Skipped);
}

/// #1575: the scan's S01E04 file is gone and a person answered `remove`. A Want for everything
/// leaves it `skipped`: nothing a person let go turns back on.
#[tokio::test(start_paused = true)]
async fn a_moved_episode_whose_file_a_person_let_go_stays_skipped() {
    let mut world = World::new();
    let mut libraries = (*common::library(&[("films", world.path("films"))])).clone();
    for library in libraries.values_mut() {
        library.ask_when_missing_more_than = Percent::whole(100);
    }
    world.library_config = LibraryConfig::new(tokio::sync::watch::channel(Arc::new(libraries)).1);
    let gone = THEIRS.replace("S01E02", "S01E04");
    video(&world, THEIRS);
    video(&world, &gone);
    let rig = asking(world, listing(4, Some(TMDB), Some(TVDB)));
    rig.engine.scan_library().await.unwrap().unwrap();
    std::fs::remove_file(rig.path(&gone)).unwrap();
    rig.engine.scan_library().await.unwrap().unwrap();
    let warnings = rig.open_warnings(WarningKind::FileGone).await;
    assert_eq!(warnings.len(), 1, "{warnings:#?}");
    let input = json!({ "warning_id": warnings[0].id, "answer": "remove" });
    let answered = rig.call("warning_answer", input).await;
    assert_eq!(answered["title_removed"], false, "S01E02 keeps it");
    let wanted = wanted(&rig).await;

    refresh(&rig).await;

    assert_eq!(holders(&rig).await, std::slice::from_ref(&wanted));
    assert_eq!(state_of(&rig, &wanted, 1, 4).await, PartState::Skipped);
}

/// The scan's Title holds S01E02 by air date or Absolute number only, the Want's by number
/// (#1659); or both of the scan's S01E02 files pair with the Want's one, which joined would
/// hold two (#1708). A match of the scan's Title and a refresh that learns the id each keep
/// the two apart with one Warning.
#[tokio::test]
async fn an_episode_both_titles_hold_or_one_holds_twice_keeps_them_apart() {
    let absolute = THEIRS.replace("Tin Orchard - S01E02", "[Fansub] Tin Orchard - 02 (1080p)");
    for (scans, wants, reason) in [
        (vec![AIRED], Some(OURS), "both hold or fetch S01E02"),
        (vec![&*absolute], Some(OURS), "both hold or fetch S01E02"),
        (
            vec![THEIRS, AIRED],
            None,
            "Tin Orchard (2024) holds S01E02 twice",
        ),
    ] {
        for refreshed in [false, true] {
            let why = format!("{scans:?}, refreshed: {refreshed}");
            let world = World::new();
            for file in scans.iter().copied().chain(wants) {
                video(&world, file);
            }
            let (rig, wanted) = if refreshed {
                scan_want_refresh(world).await
            } else {
                let (rig, _, wanted) = scan_want_match_adopted(world, |_, _, _| {}).await;
                (rig, wanted)
            };

            assert_eq!(titles(&rig).await.len(), 2, "kept apart: {why}");
            let (scanned, _) = holding(&rig, scans[0]).await;
            assert_ne!(scanned.id, wanted, "{why}");
            let open = rig.open_warnings(WarningKind::NotMerged).await;
            assert_eq!(open.len(), 1, "{why}");
            assert_eq!(open[0].reason.as_deref(), Some(reason), "{why}");
            if !refreshed {
                let expected = (Some(&scanned.id), vec![&wanted]);
                assert_eq!(named(&open[0]), expected, "{why}");
            }
        }
    }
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
            seasonless: false,
        },
        future: false,
        specials: false,
    };
    (listed, season_one)
}
