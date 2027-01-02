//! `title_update`: everything changed on a Title's page goes through one call that searches once,
//! and its plan changes nothing (BEHAVIORS.md 1.40, 1.41).
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]
#![allow(clippy::disallowed_methods, reason = "tests set up their own files")]

use crate::common;

use std::collections::BTreeSet;
use std::ops::Deref;
use std::sync::Arc;

use bowerbird_core::Tag;
use bowerbird_core::fake::{FakeFeed, FakeMetadataSource};
use bowerbird_core::id::{MediaPathId, TitleId};
use bowerbird_core::plugin::{IndexerProtocol, ShowStatus, TitleMetadata};
use bowerbird_core::{ErrorKind, Mode, OperationError, PartState, WarningKind};
use bowerbird_library::LiveLibrary;
use bowerbird_titles::want;
use common::{Rig, World, levels, now};
use serde_json::{Value, json};
use tokio::sync::watch;

const SHOW: u64 = 870_001;
const OTHER: u64 = 870_002;
const ONE: &str = "shows/Marrow (2024)/Season 01/Marrow S01E01.mkv";
const TWO: &str = "shows/Marrow (2024)/Season 01/Marrow S01E02.mkv";
const BOTH: &str = "shows/Marrow (2024)/Season 01/Marrow S01E02-S02E01.mkv";

/// Seasons 1 and 2 are out; season 3 lists one episode out and one not out yet.
fn marrow() -> TitleMetadata {
    common::show(
        "Marrow",
        SHOW,
        ShowStatus::Continuing,
        &[
            (1, 1, "2020-01-01"),
            (1, 2, "2020-01-08"),
            (2, 1, "2021-01-01"),
            (3, 1, "2022-01-01"),
            (3, 2, "2999-01-01"),
        ],
    )
}

pub(crate) struct Page {
    rig: Rig,
    tracker: Arc<FakeFeed>,
    pub(crate) title: TitleId,
}

impl Deref for Page {
    type Target = Rig;

    fn deref(&self) -> &Rig {
        &self.rig
    }
}

impl Page {
    pub(crate) async fn new() -> Self {
        Self::in_mode(Mode::Active).await
    }

    pub(crate) async fn in_mode(mode: Mode) -> Self {
        Self::with(mode, &["tracker"]).await
    }

    /// The whole show wanted, and its seasons 1 and 2 held.
    async fn with(mode: Mode, trackers: &[&str]) -> Self {
        let mut world = World::with_media_paths(|dir| {
            vec![
                ("shows", dir.join("shows")),
                ("archive", dir.join("archive")),
            ]
        });
        world.mode = mode;
        // `archive` takes a show tagged keepsakes, and `shows` the rest.
        let paths = ["archive", "shows"].map(|id| (id, world.path(id)));
        let mut items = (*common::library(&paths)).clone();
        for library in items.values_mut() {
            library.media_paths[0].films = false;
            library.media_paths[0].tags = vec![Tag::new("keepsakes").into_iter().collect()];
            library.media_paths[1].films = true;
            library.media_paths[1].shows = true;
        }
        world.live_library = LiveLibrary::new(watch::channel(Arc::new(items)).1);
        let tracker = FakeFeed::new(false);
        let source = Arc::new(FakeMetadataSource {
            titles: vec![
                marrow(),
                common::show(
                    "Marrow",
                    OTHER,
                    ShowStatus::Ended,
                    &[
                        (1, 1, "1998-01-01"),
                        (2, 1, "1999-01-01"),
                        (4, 1, "2001-01-01"),
                    ],
                ),
            ],
        });
        let profiles = json!({
            "hd": levels(&["1080p"]),
            "any": levels(&["1080p", "720p"]),
            "near": {"levels": [{"resolution": "1080p", "target": "4GB/h"}]},
            "uhd": {"levels": [
                {"resolution": "2160p", "target": "8GB/h"},
                {"resolution": "1080p", "target": "4GB/h"},
            ]},
            "uhd-only": {"levels": [{"resolution": "2160p", "target": "8GB/h"}]},
        });
        let rig = Rig::with(world, profiles, |plugins| {
            plugins.metadata_source = source;
            let trackers = trackers.iter();
            let trackers = trackers.map(|id| (*id, tracker.clone() as Arc<dyn IndexerProtocol>));
            plugins.indexers = common::indexers(trackers.collect());
            plugins.placer = Arc::new(bowerbird_library::placer::FilePlacer);
        });
        let title = rig.wanted_show(&marrow(), "hd").await;
        let page = Self {
            rig,
            tracker,
            title,
        };
        page.hold(1, 1, ONE).await;
        page.hold(1, 2, TWO).await;
        page.hold(2, 1, "shows/Marrow (2024)/Season 02/Marrow S02E01.mkv")
            .await;
        page
    }

    async fn hold(&self, season: u32, number: u32, path: &'static str) {
        let file = self.path(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, [7; 40]).unwrap();
        let title = self.title.clone();
        (self.store)
            .call(move |c| {
                let part = (want::parts(c, &title)?.into_iter())
                    .find(|part| part.season == Some(season) && part.number == Some(number))
                    .unwrap();
                want::set_part_state(c, &part.id, PartState::Available)?;
                let path = path.strip_prefix("shows/").unwrap();
                common::hold(c, &part.id, "shows", path, 40, r#"{"resolution":"1080p","three_d":false,"interlaced":false}"#)?;
                // Cleanup lists by it: from the clock, a second that turns between two files
                // would put season 1 above its show.
                c.execute(
                    "UPDATE media_file SET body = json_set(body, '$.added_at', '2026-12-01T00:00:00Z')
                     WHERE part_id = ?1",
                    [&part.id],
                )?;
                Ok(())
            })
            .await
            .unwrap();
    }

    /// A restart with `cleanup` saved.
    pub(crate) fn restart_with(&mut self, cleanup: bowerbird_engine::CleanupSettings) {
        self.rig.world.cleanup = cleanup;
        self.rig.restart();
    }

    pub(crate) async fn save(&self, mut input: Value) -> Result<Value, OperationError> {
        input["title_id"] = json!(self.title);
        self.try_call("title_update", input).await
    }

    /// `title_read`'s answer.
    pub(crate) async fn got(&self) -> Value {
        let input = json!({"title_id": self.title, "held_or_wanted": true});
        self.call("title_read", input).await
    }

    async fn plan(&self, mut input: Value) -> Value {
        input["plan"] = json!(true);
        self.save(input).await.unwrap()
    }

    /// Everything a save may write, but for the Task clock.
    async fn stored(&self) -> Vec<String> {
        (self.store)
            .call(|c| {
                let mut all = Vec::new();
                for table in [
                    "title",
                    "part",
                    "want",
                    "media_file",
                    "job",
                    "event",
                    "task",
                    "cleanup",
                ] {
                    let mut rows = c.prepare(&format!("SELECT * FROM {table}"))?;
                    let columns = rows.column_count();
                    let read = rows.query_map([], |row| {
                        let values: Result<Vec<_>, _> = (0..columns)
                            .map(|n| row.get::<_, rusqlite::types::Value>(n))
                            .collect();
                        Ok(format!("{table} {values:?}", values = values?))
                    })?;
                    for row in read {
                        all.push(row?);
                    }
                }
                Ok(all)
            })
            .await
            .unwrap()
    }

    async fn scope(&self) -> bowerbird_core::Scope {
        let title = self.title.clone();
        (self.store)
            .call(move |c| Ok(want::of_title(c, &title)?.unwrap().scope))
            .await
            .unwrap()
    }

    /// `(season, wanted, airing)`, by season.
    pub(crate) async fn seasons(&self) -> Vec<(u64, bool, bool)> {
        let got = self
            .call("title_read", json!({"title_id": self.title}))
            .await;
        let mut seasons: Vec<_> = (got["seasons"].as_array().unwrap().iter())
            .map(|season| {
                (
                    season["season"].as_u64().unwrap(),
                    season["wanted"].as_bool().unwrap(),
                    season["airing"].as_bool().unwrap(),
                )
            })
            .collect();
        seasons.sort_unstable();
        seasons
    }
}

/// With no Tracker what was asked for is saved, and the answer says why nothing was searched.
#[tokio::test(start_paused = true)]
async fn a_season_turned_on_with_no_tracker_answers_not_searched() {
    let page = Page::with(Mode::Active, &[]).await;
    page.save(json!({"seasons_unwanted": [3]})).await.unwrap();
    let saved = page.save(json!({"seasons_wanted": [3]})).await.unwrap();
    assert_eq!(saved["not_searched"], "no_tracker", "{saved}");
    assert_eq!(saved["jobs"], json!([]));
    let tagged = page.save(json!({"tags_added": ["favorites"]})).await;
    assert_eq!(tagged.unwrap()["not_searched"], Value::Null, "asks nothing");
}

/// A Tag's length is counted as it is saved.
#[tokio::test(start_paused = true)]
async fn a_tag_over_forty_characters_is_refused() {
    let page = Page::new().await;
    let typed = format!("{} tag!", "x".repeat(36));
    let saved = page.save(json!({"tags_added": [typed]})).await.unwrap();
    assert_eq!(
        saved["change"],
        format!("tag {}-tag added", "x".repeat(36)),
        "{saved}"
    );
    let before = page.stored().await;
    let input = json!({"tags_added": ["a".repeat(41)]});
    let refused = page.save(input).await.unwrap_err();
    assert_eq!(refused.kind, ErrorKind::InvalidInput);
    assert_eq!(refused.message, "a tag holds at most 40 characters");
    assert_eq!(page.stored().await, before);
}

#[tokio::test(start_paused = true)]
async fn a_plan_says_what_a_save_does_and_changes_nothing() {
    let page = Page::new().await;
    page.save(json!({"seasons_unwanted": [1, 3]}))
        .await
        .unwrap();
    let before = page.stored().await;
    let searched = page.tracker.searches();
    let plan = page
        .plan(json!({
            "seasons_wanted": [3], "seasons_unwanted": [2], "seasons_deleted": [1],
            "tags_added": ["favorites"], "media_path_id": "archive",
        }))
        .await;
    assert_eq!(plan["refused"], json!([]), "{plan}");
    assert_eq!(plan["search"], json!({"seasons": [3], "waits": null}));
    assert_eq!(plan["deleted"][0]["season"], 1);
    assert_eq!(plan["deleted"][0]["files"], 2);
    assert_eq!(plan["deleted"][0]["bytes"], 80);
    // Only the file left is moved.
    assert_eq!(plan["move"]["files"], 1);
    assert_eq!(plan["move"]["bytes"], 40);
    assert_eq!(plan["move"]["method"], "rename");
    assert_eq!(plan["applied"], false);
    assert_eq!(page.stored().await, before);
    assert_eq!(page.tracker.searches(), searched, "a plan asks no tracker");
    assert!(page.path(ONE).exists());
}

#[tokio::test(start_paused = true)]
async fn a_save_makes_every_change_and_searches_once() {
    let page = Page::new().await;
    page.save(json!({"seasons_unwanted": [3]})).await.unwrap();
    let saved = page
        .save(json!({
            "seasons_wanted": [3], "tags_added": ["favorites"], "profile_id": "any",
            "locked": true,
        }))
        .await
        .unwrap();
    assert_eq!(saved["applied"], true, "{saved}");
    assert_eq!(saved["jobs"].as_array().unwrap().len(), 1, "{saved}");
    assert_eq!(saved["title"]["profile_id"], "any");
    assert_eq!(saved["title"]["locked"], true);
    assert!(
        saved["change"]
            .as_str()
            .unwrap()
            .contains("tag favorites added")
    );
    assert_eq!(page.jobs_made().await, 1);
    let again = page
        .save(json!({"seasons_wanted": [3], "tags_added": ["favorites"], "profile_id": "any"}))
        .await
        .unwrap();
    assert_eq!(again["change"], Value::Null, "{again}");
    assert_eq!(again["jobs"], json!([]));
}

/// One refused part refuses the whole save, and a refused save writes nothing. Nothing is
/// wanted without a Profile, and a season still wanted is not deleted.
#[tokio::test(start_paused = true)]
async fn a_refused_save_changes_nothing() {
    let page = Page::new().await;
    let before = page.stored().await;
    // Season 1 stays wanted, there is no season 9, and no Media path `attic`.
    let three = json!({
        "tags_added": ["favorites"], "seasons_wanted": [9], "seasons_deleted": [1],
        "media_path_id": "attic",
    });
    let plan = page.plan(three.clone()).await;
    let refused: Vec<&str> = (plan["refused"].as_array().unwrap().iter())
        .map(|refusal| refusal["part"].as_str().unwrap())
        .collect();
    assert_eq!(refused, ["move", "wanted", "delete"], "{plan}");
    assert_eq!(plan["deleted"], json!([]));
    for (input, kind) in [
        (three, ErrorKind::Conflict),
        (json!({"seasons_deleted": [1]}), ErrorKind::Conflict),
    ] {
        let error = page.save(input.clone()).await.unwrap_err();
        assert_eq!(error.kind, kind, "{input}");
        assert_eq!(page.stored().await, before, "{input}");
        assert!(page.path(ONE).exists(), "{input}");
    }
}

#[tokio::test(start_paused = true)]
async fn taking_out_a_season_still_airing_stops_new_episodes_and_a_finished_one_does_not() {
    let page = Page::new().await;
    assert_eq!(
        page.seasons().await,
        [(1, true, false), (2, true, false), (3, true, true)]
    );
    let plan = page.plan(json!({"seasons_unwanted": [1]})).await;
    assert_eq!(plan["new_episodes"], Value::Null);
    page.save(json!({"seasons_unwanted": [1]})).await.unwrap();
    assert!(page.scope().await.future);
    assert!(page.path(ONE).exists(), "its files stay");
    let plan = page.plan(json!({"seasons_unwanted": [3]})).await;
    assert_eq!(plan["new_episodes"], false);
    page.save(json!({"seasons_unwanted": [3]})).await.unwrap();
    assert!(!page.scope().await.future);
    assert_eq!(
        page.seasons().await,
        [(1, false, false), (2, true, false), (3, false, true)]
    );
}

/// New episodes took season 3's third episode in after its season was taken out. A change of
/// another season, or of New episodes, leaves it wanted; one of its own season takes it out.
#[tokio::test(start_paused = true)]
async fn a_season_wanted_in_part_keeps_its_episodes_until_it_is_changed_itself() {
    let page = Page::new().await;
    page.save(json!({"seasons_unwanted": [3]})).await.unwrap();
    page.save(json!({"new_episodes": true})).await.unwrap();
    let mut later = marrow();
    let mut joined = later.parts.last().unwrap().clone();
    joined.number = Some(3);
    later.parts.push(joined);
    let (title, bus) = (page.title.clone(), page.bus.clone());
    let today = bowerbird_core::date::today();
    (page.store)
        .call(move |c| want::refresh_title(c, &bus, &title, &later, &today))
        .await
        .unwrap();
    for (change, whole, wanted) in [
        (json!({}), false, 1),
        (json!({"seasons_unwanted": [1]}), false, 1),
        (json!({"new_episodes": false}), false, 1),
        (json!({"seasons_wanted": [1]}), false, 1),
        (json!({"seasons_wanted": [3]}), true, 3),
        (json!({"seasons_unwanted": [3]}), false, 0),
    ] {
        page.save(change.clone()).await.unwrap();
        let got = page.got().await;
        let season = (got["seasons"].as_array().unwrap().iter())
            .find(|season| season["season"] == 3)
            .unwrap();
        assert_eq!(season["wanted"], whole, "{change}");
        assert_eq!(season["parts_wanted"], wanted, "{change}");
        let title = page.title.clone();
        let parts = (page.store).call(move |c| want::parts(c, &title)).await;
        let stored = (parts.unwrap().iter())
            .filter(|part| part.season == Some(3) && part.state != PartState::Skipped)
            .count();
        assert_eq!(stored, wanted, "{change}");
        let delete = page.plan(json!({"seasons_deleted": [3]})).await;
        let refused = delete["refused"].as_array().unwrap().len();
        assert_eq!(refused, usize::from(wanted > 0), "{change}: {delete}");
    }
}

#[tokio::test(start_paused = true)]
async fn deleting_a_season_deletes_its_files_only_and_keeps_a_file_another_season_shares() {
    let page = Page::new().await;
    // One more file holds an episode of each season: it stays.
    page.hold(1, 2, BOTH).await;
    page.hold(2, 1, BOTH).await;
    let saved = page
        .save(json!({"seasons_unwanted": [1], "seasons_deleted": [1]}))
        .await
        .unwrap();
    assert_eq!(saved["deleted"][0]["files"], 2, "{saved}");
    assert_eq!(saved["kept"].as_array().unwrap().len(), 1);
    assert!(!page.path(ONE).exists());
    assert!(page.path(BOTH).exists());
    let title = page.title.clone();
    let states: Vec<_> = (page.store)
        .call(move |c| want::parts(c, &title))
        .await
        .unwrap()
        .iter()
        .filter(|part| part.season == Some(1))
        .map(|part| part.state)
        .collect();
    // Asked for by nothing: not missing, so nothing fetches it again.
    assert_eq!(states, [PartState::Skipped, PartState::Skipped]);
    let gone = page.open_warnings(WarningKind::FileGone).await;
    assert!(gone.is_empty(), "{gone:?}");
    let stored = page.stored().await.join("\n");
    assert!(stored.contains("season.deleted"));
}

/// A folder refuses the delete of a season, then of the whole Title. The answer and the Event name
/// each file that stays and none as deleted, and the next scan does what the answer says.
#[tokio::test(start_paused = true)]
async fn files_the_disk_does_not_delete_are_named_and_found_again() {
    use std::os::unix::fs::PermissionsExt;
    let mut page = Page::new().await;
    page.rig.world.storage.delete_files_of_removed_titles = true;
    page.rig.restart();
    let folder = page.path(ONE).parent().unwrap().to_owned();
    let set = |mode| std::fs::set_permissions(&folder, PermissionsExt::from_mode(mode)).unwrap();
    let event = async |name: &'static str| -> Value {
        let payload: String = (page.store)
            .call(move |c| {
                let sql = "SELECT payload FROM event WHERE name = ?1";
                Ok(c.query_row(sql, [name], |row| row.get(0))?)
            })
            .await
            .unwrap();
        serde_json::from_str(&payload).unwrap()
    };
    let held = async || page.got().await["media_files"].as_array().unwrap().len();

    set(0o555);
    let input = json!({"seasons_unwanted": [1], "seasons_deleted": [1]});
    let saved = page.save(input).await.unwrap();
    set(0o755);
    assert_eq!(saved["kept"].as_array().unwrap().len(), 2, "{saved}");
    let deleted = event("season.deleted").await;
    assert_eq!(deleted["files"], json!([]));
    assert_eq!(deleted["kept"], saved["kept"]);
    assert_eq!(held().await, 1);
    page.engine.scan_library().await.unwrap().unwrap();
    assert_eq!(held().await, 3, "taken back");

    set(0o555);
    let removed = page
        .call(
            "title_delete",
            json!({"title_id": page.title, "deletes_files": true}),
        )
        .await;
    set(0o755);
    assert_eq!(removed["kept"].as_array().unwrap().len(), 2, "{removed}");
    let deleted = event("title.removed").await;
    assert_eq!(deleted["files"].as_array().unwrap().len(), 1, "{deleted}");
    assert_eq!(deleted["kept"], removed["kept"]);
    page.engine.scan_library().await.unwrap().unwrap();
    let listed: i64 = (page.store)
        .call(|c| {
            let sql = "SELECT COUNT(*) FROM library_unmatched
                       WHERE json_extract(body, '$.reason') = 'removed'";
            Ok(c.query_row(sql, [], |row| row.get(0))?)
        })
        .await
        .unwrap();
    assert_eq!(listed, 2);
}

/// A canceled Want leaves its held Parts `available`; their season's files can be deleted too.
#[tokio::test(start_paused = true)]
async fn a_season_deleted_after_a_cancel_leaves_no_part_available_or_missing() {
    let page = Page::new().await;
    page.call("title_cancel", json!({"title_id": page.title}))
        .await;
    page.save(json!({"seasons_deleted": [1, 2]})).await.unwrap();
    let title = page.title.clone();
    let parts = (page.store)
        .call(move |c| want::parts(c, &title))
        .await
        .unwrap();
    let held = [PartState::Available, PartState::Missing];
    assert!(
        parts.iter().all(|part| !held.contains(&part.state)),
        "{parts:?}"
    );
    let show = page.path("shows/Marrow (2024)");
    assert!(!show.exists(), "the show's empty folders");
    assert!(show.parent().unwrap().is_dir(), "the media path");
}

/// A new Tag that another Media path takes only suggests a move; a person makes it.
#[tokio::test(start_paused = true)]
async fn a_tag_whose_rule_matches_another_media_path_suggests_a_move_and_moves_nothing() {
    let page = Page::new().await;
    let suggested = "suggested_media_path_id";
    let other = page.plan(json!({"tags_added": ["favorites"]})).await;
    assert_eq!(other[suggested], Value::Null, "{other}");
    let input = json!({"tags_added": ["keepsakes"]});
    assert_eq!(page.plan(input.clone()).await[suggested], "archive");
    let saved = page.save(input).await.unwrap();
    assert_eq!(saved[suggested], "archive");
    assert_eq!(saved["move"], Value::Null);
    assert!(page.path(ONE).exists());
    let got = page
        .call("title_read", json!({"title_id": page.title}))
        .await;
    assert_eq!(got[suggested], "archive");
}

/// The same save may delete the last file and change where the next goes: nothing is left to move.
#[tokio::test(start_paused = true)]
async fn a_save_that_leaves_no_file_still_changes_the_media_path() {
    let page = Page::new().await;
    let input = json!({
        "seasons_unwanted": [1, 2], "seasons_deleted": [1, 2], "media_path_id": "archive",
    });
    let plan = page.plan(input.clone()).await;
    assert_eq!(
        (&plan["move"], &plan["refused"]),
        (&Value::Null, &json!([]))
    );
    page.save(input).await.unwrap();
    let title = page.title.clone();
    let placed = (page.store)
        .call(move |c| want::media_paths_of_title(c, &title))
        .await
        .unwrap();
    assert_eq!(placed.current, None);
    assert_eq!(placed.picked, Some(MediaPathId::new("archive")));
}

#[tokio::test(start_paused = true)]
async fn a_save_takes_a_release_for_each_of_two_seasons() {
    let page = Page::new().await;
    let names = [
        "Marrow.S02E01.1080p.WEB-DL-GRP",
        "Marrow.S03E01.1080p.WEB-DL-GRP",
    ];
    page.tracker.find(
        names
            .map(|name| common::release_from("tracker", name))
            .to_vec(),
    );
    let saved = page.save(json!({"release_names": names})).await.unwrap();
    assert_eq!(saved["jobs"].as_array().unwrap().len(), 2, "{saved}");
    let twice = json!({"release_names": [names[1], "Marrow.S03E01.720p.WEB-DL-GRP"]});
    page.save(twice).await.unwrap_err();
}

/// A held season nobody wants offers its Releases as a held film does. A pick makes that season
/// wanted and no other, from the page's save and from an agent, with a canceled Want too.
#[tokio::test(start_paused = true)]
async fn a_pick_for_a_season_not_wanted_wants_that_season_alone() {
    let name = "Marrow.S01.1080p.WEB-DL-GRP";
    for off in [vec![1], vec![1, 2, 3]] {
        for pick in ["title_set_pick", "title_update"] {
            let case = format!("{off:?} not wanted, {pick}");
            let page = Page::new().await;
            page.save(json!({"seasons_unwanted": off})).await.unwrap();
            page.tracker
                .find(vec![common::release_from("tracker", name)]);
            let ask = json!({"title_id": page.title, "season": 1});
            let listed = page.call("title_list_releases", ask).await;
            assert_eq!(listed["releases"][0]["pickable"], true, "{case}: {listed}");
            let input = match pick {
                "title_update" => json!({"title_id": page.title, "release_names": [name]}),
                _ => json!({"title_id": page.title, "release_name": name}),
            };
            let taken = page.call(pick, input).await;
            let jobs = taken["jobs"].as_array().unwrap();
            assert_eq!(jobs.len(), 1, "{case}: {taken}");
            assert_eq!(jobs[0]["part_ids"].as_array().unwrap().len(), 2, "{case}");
            let wanted: Vec<u64> = (page.seasons().await.into_iter())
                .filter_map(|(season, wanted, _)| wanted.then_some(season))
                .collect();
            let left = (1..=3).filter(|season| *season == 1 || !off.contains(season));
            assert_eq!(wanted, left.collect::<Vec<u64>>(), "{case}");
        }
    }
}

/// Search now on one season wants it, forgets its picks, and searches no other season.
#[tokio::test(start_paused = true)]
async fn a_season_searched_alone_is_wanted_and_leaves_the_others() {
    let page = Page::new().await;
    let whole = json!({"title_id": page.title, "plan": true});
    let all = page.call("title_search", whole).await["part_ids"].clone();
    let one = json!({"title_id": page.title, "season": 1});
    let one = page.call("title_search", one).await["part_ids"].clone();
    let count = |ids: &Value| ids.as_array().unwrap().len();
    assert_eq!(count(&one), 2, "of {all}");
    assert!(count(&all) > 2, "the other seasons could be searched too");

    let page = Page::new().await;
    page.save(json!({"seasons_unwanted": [1, 2, 3]}))
        .await
        .unwrap();
    let ask =
        |season: u32, plan: bool| json!({"title_id": page.title, "season": season, "plan": plan});
    let before = page.stored().await;
    let plan = page.call("title_search", ask(3, true)).await;
    assert_eq!(plan["part_ids"].as_array().unwrap().len(), 1, "{plan}");
    assert_eq!(page.stored().await, before, "a plan writes nothing");
    let searched = page.call("title_search", ask(3, false)).await;
    assert_eq!(searched["part_ids"], plan["part_ids"], "{searched}");
    let wanted = [(1, false, false), (2, false, false), (3, true, true)];
    assert_eq!(page.seasons().await, wanted);

    page.save(json!({"seasons_wanted": [1, 2]})).await.unwrap();
    let title = page.title.clone();
    let picked = |c: &rusqlite::Connection, title: &TitleId| want::picked(c, title);
    let season_2 = (page.store)
        .call(move |c| {
            let held = want::parts(c, &title)?.into_iter();
            let held = held.filter(|part| part.state == PartState::Available);
            let held: Vec<_> = held.map(|part| (part.season, part.id)).collect();
            let ids: Vec<_> = held.iter().map(|(_, id)| id.clone()).collect();
            want::set_picked(c, &ids, true)?;
            let two = held.into_iter().filter(|(season, _)| *season == Some(2));
            Ok(two.map(|(_, id)| id).collect::<Vec<_>>())
        })
        .await
        .unwrap();
    page.call("title_search", ask(1, false)).await;
    let title = page.title.clone();
    let left = (page.store).call(move |c| picked(c, &title)).await.unwrap();
    assert_eq!(left, season_2, "the picks of season 2 stay");
    let missing = json!({"title_id": page.title, "season": 9});
    page.try_call("title_search", missing).await.unwrap_err();
}

#[tokio::test(start_paused = true)]
async fn in_shadow_a_save_refuses_a_move_and_a_deletion() {
    let page = Page::in_mode(Mode::Shadow).await;
    let plan = page
        .plan(json!({
            "seasons_unwanted": [1], "seasons_deleted": [1], "media_path_id": "archive",
        }))
        .await;
    for (part, reason) in [
        ("move", "Shadow moves no files"),
        ("delete", "Shadow deletes no files"),
    ] {
        let refused = json!({"part": part, "cause": "shadow", "reason": reason});
        let all = plan["refused"].as_array().unwrap();
        assert!(all.contains(&refused), "{part}: {plan}");
    }
    let empty = page
        .plan(json!({"seasons_unwanted": [3], "seasons_deleted": [3]}))
        .await;
    assert_eq!(
        empty["refused"],
        json!([]),
        "season 3 holds no file: {empty}"
    );
    assert!(page.path(ONE).exists());
}

#[tokio::test(start_paused = true)]
async fn a_match_goes_first_so_the_seasons_are_the_new_entrys() {
    let page = Page::new().await;
    page.save(json!({"seasons_unwanted": [1, 2, 3]}))
        .await
        .unwrap();
    let input = json!({"match_ids": {"tmdb_id": OTHER}, "seasons_wanted": [4]});
    let plan = page.plan(input.clone()).await;
    assert_eq!(plan["refused"], json!([]), "{plan}");
    assert_eq!(plan["search"]["seasons"], json!([4]));
    let saved = page.save(input).await.unwrap();
    assert_eq!(saved["title"]["ids"]["tmdb_id"], OTHER);
    assert_eq!(plan["title"]["tags"], saved["title"]["tags"]);
    assert_eq!(saved["jobs"].as_array().unwrap().len(), 1, "{saved}");
}

/// The show's one running Job, its Download at `stage`, as one for the episode given. Its id.
pub(crate) async fn downloading(page: &Page, stage: &str, season: u32, number: u32) -> String {
    let title = page.title.clone();
    let release = common::release_from("tracker", "Marrow.S03E01.1080p.WEB-DL-GRP");
    let body = json!({ "stage": stage, "client_download_id": "hash", "release": release });
    (page.store)
        .call(move |c| {
            let sql = "UPDATE job SET body = json_patch(body, ?1)";
            assert_eq!(c.execute(sql, [body.to_string()])?, 1, "one running job");
            let parts = want::parts(c, &title)?;
            let part = (parts.iter())
                .find(|part| part.season == Some(season) && part.number == Some(number))
                .unwrap();
            c.execute("UPDATE job_part SET part_id = ?1", [&part.id])?;
            Ok(c.query_row("SELECT id FROM job", [], |row| row.get(0))?)
        })
        .await
        .unwrap()
}

/// A Download nothing wants any more is named as canceled, until it is complete: nothing stops
/// it before it is placed, whatever asks (BEHAVIORS.md 5.15), and Locked waits for a better
/// file on its way in.
#[tokio::test(start_paused = true)]
async fn a_download_is_canceled_with_its_season_until_it_moves_into_the_library() {
    let page = Page::new().await;
    page.save(json!({"seasons_unwanted": [3]})).await.unwrap();
    page.save(json!({"seasons_wanted": [3]})).await.unwrap();
    downloading(&page, "fetch", 3, 1).await;
    let plan = page.plan(json!({"seasons_unwanted": [3]})).await;
    let canceled = &plan["canceled"][0];
    let name = "Marrow.S03E01.1080p.WEB-DL-GRP";
    assert_eq!(canceled["release_name"], name, "downloading: {plan}");
    assert_eq!(canceled["seasons"], json!([3]), "downloading");
    let other = page.plan(json!({"seasons_unwanted": [1]})).await;
    assert_eq!(other["canceled"], json!([]), "downloading, season 1");

    downloading(&page, "process", 1, 1).await;
    let plan = page.plan(json!({"locked": true})).await;
    let refusal = json!([{"part": "locked", "cause": "conflict", "reason": want::MOVING}]);
    assert_eq!(plan["refused"], refusal, "a better file moving in: {plan}");

    let job_id = downloading(&page, "process", 3, 1).await;
    let title_id = &page.title;
    let got = page.got().await;
    for (name, input) in [
        ("title_cancel_download", json!({"job_id": job_id})),
        ("title_cancel", json!({"title_id": title_id})),
        (
            "title_delete",
            json!({"title_id": title_id, "deletes_files": true}),
        ),
        ("title_delete", json!({"title_id": title_id, "plan": true})),
    ] {
        let refused = page.try_call(name, input).await.unwrap_err();
        assert_eq!(
            (refused.kind, refused.message.as_str()),
            (ErrorKind::Conflict, want::MOVING),
            "moving in: {name}"
        );
    }
    let input = json!({"seasons_unwanted": [3]});
    let plan = page.plan(input.clone()).await;
    let refusal = json!([{"part": "wanted", "cause": "conflict", "reason": want::MOVING}]);
    assert_eq!(plan["refused"], refusal, "{plan}");
    assert_eq!(plan["canceled"], json!([]));
    page.save(input).await.unwrap_err();
    let after = page.got().await;
    assert_eq!(after["want"]["scope"], got["want"]["scope"], "moving in");

    // What does not stop it is saved.
    page.save(json!({"seasons_unwanted": [1], "locked": true}))
        .await
        .unwrap();
}

impl Page {
    /// Every held file weighs `bytes`.
    async fn weigh(&self, bytes: u64) {
        (self.store)
            .call(move |c| {
                let sql = "UPDATE media_file SET body = json_set(body, '$.bytes', ?1)";
                c.execute(sql, [i64::try_from(bytes).unwrap()])?;
                Ok(())
            })
            .await
            .unwrap();
    }

    /// Season 2's episode as one that joined when it was announced: out of `skipped`, its season
    /// not chosen.
    async fn join_season_2(&self) {
        self.save(json!({"seasons_unwanted": [1, 2, 3]}))
            .await
            .unwrap();
        self.save(json!({"new_episodes": true})).await.unwrap();
        self.set_season_2(PartState::Available).await;
    }

    async fn set_season_2(&self, state: PartState) {
        let title = self.title.clone();
        (self.store)
            .call(move |c| {
                for part in want::parts(c, &title)? {
                    if part.season == Some(2) {
                        want::set_part_state(c, &part.id, state)?;
                    }
                }
                Ok(())
            })
            .await
            .unwrap();
    }
}

/// Season 1, held at 1080p, is turned on under a Profile of 2160p with the Tracker's quota spent: it
/// is searched once the quota resets.
#[tokio::test(start_paused = true)]
async fn a_held_season_turned_on_while_no_tracker_answers_is_searched_once_one_does() {
    let page = Page::new().await;
    page.save(json!({"profile_id": "uhd", "seasons_unwanted": [1, 2, 3]}))
        .await
        .unwrap();
    page.work(60).await;
    let before = page.tracker.searches();
    *page.tracker.quota_spent_until.lock().unwrap() = Some(now() + 3600);
    page.save(json!({"seasons_wanted": [1]})).await.unwrap();
    page.work(60).await;
    assert_eq!(page.tracker.searches(), before, "the quota is spent");
    *page.tracker.quota_spent_until.lock().unwrap() = None;
    page.work(2 * 3600).await;
    let asked = page.tracker.queries();
    let seasons: BTreeSet<_> = asked[before..].iter().filter_map(|q| q.season).collect();
    assert_eq!(seasons, BTreeSet::from([1]), "once it resets");
}

/// Turning a season on searches that season alone, though the others' files want better; a new
/// Profile searches every season (BEHAVIORS 2.8).
#[tokio::test(start_paused = true)]
async fn a_season_turned_on_is_searched_alone_and_a_new_profile_searches_every_season() {
    let page = Page::new().await;
    page.save(json!({"profile_id": "uhd", "seasons_unwanted": [3]}))
        .await
        .unwrap();
    page.pace(now()).await;
    let seasons = |from: usize| {
        let asked = page.tracker.queries();
        let seasons: BTreeSet<_> = asked[from..].iter().filter_map(|q| q.season).collect();
        seasons.into_iter().collect::<Vec<_>>()
    };
    assert_eq!(seasons(0), [1, 2], "a new profile");

    page.save(json!({"locked": true})).await.unwrap();
    let unlock = json!({"locked": false, "seasons_wanted": [3]});
    let planned = page.plan(unlock).await["search"]["seasons"].clone();
    assert_eq!(
        planned,
        json!([1, 2, 3]),
        "unlocked, and season 3 turned on"
    );
    page.save(json!({"seasons_wanted": [3]})).await.unwrap();
    page.pace(now()).await;
    let planned = page.plan(json!({"locked": false})).await["search"]["seasons"].clone();
    assert_eq!(planned, json!([1, 2]), "unlocked: season 3 is only missing");
    page.save(json!({"locked": false, "seasons_unwanted": [3]}))
        .await
        .unwrap();
    page.pace(now()).await;

    let before = page.tracker.queries().len();
    let on = json!({"seasons_wanted": [3]});
    assert_eq!(page.plan(on.clone()).await["search"]["seasons"], json!([3]));
    page.save(on).await.unwrap();
    page.pace(now()).await;
    assert_eq!(seasons(before), [3], "season 3 turned on");

    // Season 1 is held at 1080p, below the Profile's 2160p.
    page.save(json!({"seasons_unwanted": [1]})).await.unwrap();
    page.pace(now()).await;
    let before = page.tracker.queries().len();
    let on = json!({"seasons_wanted": [1]});
    assert_eq!(page.plan(on.clone()).await["search"]["seasons"], json!([1]));
    page.save(on).await.unwrap();
    page.pace(now()).await;
    assert_eq!(seasons(before), [1], "a held season turned on");

    let off = json!({"title_id": page.title, "seasons_unwanted": [3], "new_episodes": false});
    page.save(off).await.unwrap();
    page.pace(now()).await;
    let want = page.got().await["want"]["state"].clone();
    assert_eq!(want, "available", "done without season 3");
    let before = page.tracker.queries().len();
    let mut ask = json!({"kind": "show", "name": "Marrow", "year": 2024});
    ask["ids"] = json!({"tmdb_id": SHOW});
    ask["scope"] = json!({"selection": {"seasons": [3]}, "future": false});
    page.call("title_create", ask).await;
    page.pace(now()).await;
    assert_eq!(seasons(before), [3], "season 3 asked for by title_create");
}

#[tokio::test(start_paused = true)]
async fn a_plan_looks_for_better_only_over_what_stays_wanted() {
    let page = Page::new().await;
    let looks = |unwanted: Value| {
        let input = json!({"profile_id": "uhd", "seasons_unwanted": unwanted});
        async { page.plan(input).await["looks"].clone() }
    };
    let said = |missing: u32, better: u32, seasons: Value, seeks: Value| json!({"missing": missing, "better": better, "better_seasons": seasons, "seeks": seeks, "not_searched": null});
    assert_eq!(
        looks(json!([])).await,
        said(1, 3, json!([1, 2]), json!("better"))
    );
    assert_eq!(
        looks(json!([1])).await,
        said(1, 1, json!([2]), json!("better"))
    );
    assert_eq!(
        looks(json!([1, 2])).await,
        said(1, 0, json!([]), Value::Null)
    );
    let met = page.plan(json!({"profile_id": "any"})).await;
    assert_eq!(
        met["looks"],
        said(1, 3, json!([1, 2]), json!("better")),
        "files that meet the new profile are searched for too"
    );
    let locked = page
        .plan(json!({"profile_id": "uhd", "locked": true}))
        .await;
    assert_eq!(locked["looks"], said(1, 0, json!([]), Value::Null));
}

/// Replace on one episode searches the whole show, and its plan counts each search Apply starts.
#[tokio::test(start_paused = true)]
async fn replacing_one_episode_plans_every_search_it_starts() {
    let page = Page::new().await;
    let file = page.got().await["media_files"][0]["id"].clone();
    let changes = json!([{ "kind": "file.replace", "media_file_id": file }]);
    let add = |plan: bool| json!({ "changes": changes, "search": true, "plan": plan });
    let planned = page.call("task_add", add(true)).await;
    let planned = planned["items"][0]["searches"].as_i64().unwrap();
    assert!(planned > 1, "the episode, and what else the show holds");

    let before = page.jobs_made().await;
    page.call("task_add", add(false)).await;
    let engine = page.engine.clone();
    let running = tokio::spawn(async move { engine.run_tasks().await });
    for _ in 0..60 {
        page.pace(now()).await;
        tokio::time::advance(std::time::Duration::from_secs(1)).await;
    }
    running.abort();
    assert_eq!(page.jobs_made().await - before, planned);

    let page = Page::with(Mode::Active, &[]).await;
    let file = page.got().await["media_files"][0]["id"].clone();
    let changes = json!([{ "kind": "file.replace", "media_file_id": file }]);
    let input = json!({ "changes": changes, "search": true, "plan": true });
    let planned = page.call("task_add", input).await;
    assert_eq!(planned["items"][0]["searches"], 0, "no tracker: {planned}");
}

#[tokio::test(start_paused = true)]
async fn a_file_seeks_a_size_only_at_the_top_level() {
    let page = Page::new().await;
    for (bytes, profile, seeks) in [
        (2_000_000_000, "near", "larger"),
        (5_000_000_000, "near", "smaller"),
        (2_000_000_000, "uhd", "better"),
        (5_000_000_000, "uhd", "better"),
    ] {
        page.weigh(bytes).await;
        let plan = page.plan(json!({"profile_id": profile})).await;
        assert_eq!(plan["looks"]["seeks"], seeks, "{bytes} under {profile}");
        page.save(json!({"profile_id": profile})).await.unwrap();
        let got = page.got().await;
        for file in got["media_files"].as_array().unwrap() {
            assert_eq!(file["seeks"], seeks, "{file:#}");
        }
    }
}

#[tokio::test(start_paused = true)]
async fn a_plan_says_when_nothing_can_be_searched() {
    let page = Page::with(Mode::Active, &[]).await;
    let plan = page.plan(json!({"profile_id": "uhd"})).await;
    assert_eq!(plan["search"], Value::Null);
    assert_eq!(plan["looks"]["not_searched"], "no_tracker", "{plan}");
    assert_eq!(plan["looks"]["better"], 3, "a tracker added later finds it");
}

#[tokio::test(start_paused = true)]
async fn a_season_that_joined_reads_wanted_stays_when_another_is_added_and_can_be_taken_out() {
    let page = Page::new().await;
    page.join_season_2().await;
    assert_eq!(
        page.seasons().await,
        [(1, false, false), (2, true, false), (3, false, true)]
    );
    let error = page.save(json!({"seasons_deleted": [2]})).await;
    assert_eq!(error.unwrap_err().kind, ErrorKind::Conflict, "still wanted");

    page.save(json!({"seasons_wanted": [1]})).await.unwrap();
    assert_eq!(
        page.seasons().await,
        [(1, true, false), (2, true, false), (3, false, true)]
    );
    page.save(json!({"seasons_unwanted": [2]})).await.unwrap();
    assert_eq!(
        page.seasons().await,
        [(1, true, false), (2, false, false), (3, false, true)]
    );
}

#[tokio::test(start_paused = true)]
async fn the_list_and_the_page_give_one_target_the_first_levels_where_none_fits() {
    let page = Page::new().await;
    page.weigh(3_000_000_000).await;
    page.save(json!({"profile_id": "uhd-only"})).await.unwrap();
    let listed = page.call("title_list", json!({})).await;
    let row = &listed["items"][0];
    assert_eq!(row["target"], 8_000_000_000_u64, "{row:#}");
    assert!(row["per_hour"].is_u64(), "{row:#}");
    // The page sizes each file by the minutes it is served with; the list says the same.
    let got = page.got().await;
    let minutes: u64 = (got["media_files"].as_array().unwrap().iter())
        .map(|file| file["measured_minutes"].as_u64().unwrap())
        .sum();
    assert_eq!(row["target_bytes"], 8_000_000_000 * minutes / 60, "{row:#}");
}
