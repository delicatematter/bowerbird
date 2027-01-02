//! Marks, Keep and approval through the operations, the timer, the `enumerate` pass, and each way
//! files go (BEHAVIORS.md 5.54, 5.55).
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]
#![allow(clippy::disallowed_methods, reason = "tests delete their own files")]

use bowerbird_core::id::PartId;
use bowerbird_core::{ErrorKind, Mode, PartState, Span};
use bowerbird_engine::CleanupSettings;
use bowerbird_titles::want;
use serde_json::{Value, json};

use crate::title_update::{Page, downloading};

const DAY: i64 = 86_400;
const SEASONS: &str = "fn run(event) { if event.season.wanted { [] } else { [cleanup_mark()] } }";

impl Page {
    async fn mark_all(&self) {
        self.automate(
            "titles",
            json!({"name": "Old titles", "triggers": ["title.enumerated"],
                "code": "fn run(event) { [cleanup_mark()] }"}),
        )
        .await;
        self.automate(
            "seasons",
            json!({"name": "Old seasons", "triggers": ["season.enumerated"],
                "code": "fn run(event) { [cleanup_mark()] }"}),
        )
        .await;
        self.engine.enumerate().await.unwrap();
    }

    /// The episode has no file any more, and is wanted.
    async fn missing(&self, season: u32, number: u32) -> PartId {
        let title = self.title.clone();
        self.store
            .call(move |c| {
                let part = (want::parts(c, &title)?.into_iter())
                    .find(|part| (part.season, part.number) == (Some(season), Some(number)))
                    .unwrap();
                c.execute("DELETE FROM media_file WHERE part_id = ?1", [&part.id])?;
                want::set_part_state(c, &part.id, PartState::Missing)?;
                Ok(part.id)
            })
            .await
            .unwrap()
    }

    async fn pending(&self) -> Vec<(Option<u64>, bool)> {
        rows(&self.call("cleanup_list", json!({})).await)
    }

    /// Season, marked, approved and kept of each row `title_read` serves.
    async fn stands(&self) -> Vec<(Option<u64>, bool, bool, bool)> {
        let got = self.got().await;
        (got["cleanup"].as_array().into_iter().flatten())
            .map(|row| {
                (
                    row["season"].as_u64(),
                    row["marked_at"].is_string(),
                    row["approved_at"].is_string(),
                    row["keep"].as_bool().unwrap(),
                )
            })
            .collect()
    }

    async fn approve(&self, season: Option<u32>) -> Value {
        let input = json!({"title_id": self.title, "season": season});
        self.call("cleanup_approve", input).await
    }

    /// Marks set `days` ago.
    async fn age_marks(&self, days: i64) {
        self.store
            .call(move |c| {
                let at = bowerbird_core::date::timestamp(crate::common::now() - days * DAY);
                c.execute(
                    "UPDATE cleanup SET body = json_set(body, '$.marked_at', ?1)",
                    [at],
                )?;
                Ok(())
            })
            .await
            .unwrap();
    }

    /// The season's own mark set `days` ago.
    async fn age_season(&self, season: u32, days: i64) {
        self.store
            .call(move |c| {
                let at = bowerbird_core::date::timestamp(crate::common::now() - days * DAY);
                let set = "UPDATE cleanup SET body = json_set(body, '$.marked_at', ?1)
                     WHERE season = ?2";
                c.execute(set, (at, season))?;
                Ok(())
            })
            .await
            .unwrap();
    }

    async fn events(&self, like: &'static str) -> Vec<(String, Option<String>)> {
        self.store
            .call(move |c| {
                let mut rows = c.prepare(
                    "SELECT name, json_extract(payload, '$.by') FROM event
                     WHERE name LIKE ?1 ORDER BY seq",
                )?;
                let rows = rows.query_map([like], |row| Ok((row.get(0)?, row.get(1)?)))?;
                Ok(rows.collect::<Result<_, _>>()?)
            })
            .await
            .unwrap()
    }
}

fn rows(listed: &Value) -> Vec<(Option<u64>, bool)> {
    (listed["items"].as_array().unwrap().iter())
        .map(|row| (row["season"].as_u64(), row["approved_at"].is_string()))
        .collect()
}

/// The whole way: the pass marks, a person approves and keeps, and the list and `title_read` say so.
#[tokio::test(start_paused = true)]
async fn a_mark_is_listed_approved_and_kept() {
    let page = Page::new().await;
    page.automate(
        "seasons",
        json!({"name": "Old seasons", "triggers": ["season.enumerated"], "code": SEASONS}),
    )
    .await;
    page.save(json!({"seasons_unwanted": [1, 2]}))
        .await
        .unwrap();
    let said = |outcome: bowerbird_engine::schedules::Outcome| (outcome.nothing, outcome.said);
    let first = page.engine.enumerate().await.unwrap();
    assert_eq!(said(first), (false, "1 title marked".to_owned()));
    let again = page.engine.enumerate().await.unwrap();
    assert_eq!(said(again), (true, "Nothing marked".to_owned()));

    // Two seasons of one show are two rows, and one Title.
    let listed = page.call("cleanup_list", json!({"limit": 1})).await;
    assert_eq!(
        (&listed["total"], &listed["waiting"]),
        (&json!(2), &json!(1))
    );
    assert_eq!(listed["items"][0]["bytes"], 80, "{listed}");
    assert_eq!(page.approve(Some(1)).await["change"], "approved");
    assert_eq!(page.approve(Some(1)).await["change"], Value::Null);
    let listed = page.call("cleanup_list", json!({})).await;
    assert_eq!(rows(&listed), [(Some(1), true), (Some(2), false)]);
    assert_eq!(listed["waiting"], 1);
    page.approve(Some(2)).await;
    let listed = page.call("cleanup_list", json!({})).await;
    assert_eq!(
        (&listed["total"], &listed["waiting"]),
        (&json!(2), &json!(0))
    );

    let saved = page.save(json!({"seasons_kept": [1]})).await.unwrap();
    assert_eq!(saved["change"], "season 1 kept");
    assert_eq!(page.pending().await, [(Some(2), true)]);
    assert_eq!(
        page.stands().await,
        [(Some(1), false, false, true), (Some(2), true, true, false)]
    );
    let input = json!({"title_id": page.title, "season": 1});
    let refused = page.try_call("cleanup_approve", input).await.unwrap_err();
    assert_eq!(refused.kind, ErrorKind::Conflict);
    page.save(json!({"seasons_kept": [2]})).await.unwrap();
    let outcome = page.engine.enumerate().await.unwrap();
    assert!(outcome.nothing, "what is kept is not marked again");

    let names: Vec<_> = (page.events("season.%").await.into_iter())
        .map(|(name, by)| (name, by.unwrap()))
        .collect();
    let marked = ("season.cleanup_marked".to_owned(), "automation".to_owned());
    assert_eq!(names[..2], [marked.clone(), marked]);
    let names: Vec<_> = names[2..].iter().map(|(name, _)| name.as_str()).collect();
    let approved = "season.cleanup_approved";
    assert_eq!(names, [approved, approved, "season.kept", "season.kept"]);
}

/// One approval of a whole show is of its seasons' marks too, one set later as well. A season's own
/// is of that season alone.
#[tokio::test(start_paused = true)]
async fn a_shows_approval_is_of_its_seasons_too() {
    let page = Page::new().await;
    page.mark_all().await;
    assert_eq!(page.approve(Some(1)).await["change"], "approved");
    assert_eq!(page.approve(None).await["change"], "approved");
    assert_eq!(page.pending().await, [(None, true)], "the show is one row");
    let all = [(None, true), (Some(1), true), (Some(2), true)];
    let stands: Vec<_> = (page.stands().await.into_iter())
        .map(|(season, _, approved, _)| (season, approved))
        .collect();
    assert_eq!(stands, all, "the page says the same");
    let listed = page.call("cleanup_list", json!({})).await;
    assert_eq!(listed["waiting"], 0);
    assert_eq!(page.approve(Some(2)).await["change"], Value::Null);
}

/// Nothing is up for deletion without a row that says so: a season that stands otherwise than its
/// show has its own, which the show's size leaves out.
#[tokio::test(start_paused = true)]
async fn a_season_that_differs_from_its_show_has_its_own_row() {
    let page = Page::new().await;
    page.mark_all().await;
    // Season, bytes, approved and kept of each row, and how many Titles wait.
    let listed = async || {
        let listed = page.call("cleanup_list", json!({})).await;
        let rows: Vec<_> = (listed["items"].as_array().unwrap().iter())
            .map(|row| {
                let bytes = row["bytes"].as_u64().unwrap();
                let approved = row["approved_at"].is_string();
                assert_ne!(row["marked_at"].is_string(), row["keep"] == true, "{row}");
                (row["season"].as_u64(), bytes, approved, row["keep"] == true)
            })
            .collect();
        (rows, listed["waiting"].as_u64().unwrap())
    };
    let (rows, waiting) = listed().await;
    let [(None, all, false, false)] = rows[..] else {
        panic!("all of it waits: {rows:?}");
    };
    assert_eq!(waiting, 1);

    page.approve(Some(1)).await;
    let (rows, waiting) = listed().await;
    let [(None, rest, false, false), (Some(1), first, true, false)] = rows[..] else {
        panic!("season 1 is approved, its show waits: {rows:?}");
    };
    assert_eq!((rest + first, waiting), (all, 1));

    page.save(json!({"seasons_kept": [1]})).await.unwrap();
    let kept = (Some(1), first, false, true);
    assert_eq!(listed().await, (vec![(None, rest, false, false), kept], 1));
    page.approve(None).await;
    assert_eq!(listed().await, (vec![(None, rest, true, false), kept], 0));

    page.save(json!({"keep": true})).await.unwrap();
    assert_eq!(listed().await, (vec![], 0), "Keep on the show is of all");
}

/// A season marked before its show is approved and deleted sooner, so its row says so. One marked
/// after it goes with its show.
#[tokio::test(start_paused = true)]
async fn a_season_due_before_its_show_has_its_own_row() {
    let page = Page::new().await;
    page.mark_all().await;
    page.age_marks(2).await;
    page.age_season(1, 14).await;
    page.age_season(2, 1).await;
    let dates = |rows: &Value| -> Vec<_> {
        (rows.as_array().unwrap().iter())
            .map(|row| {
                let due = row["approves_at"].as_str().map(str::to_owned);
                (row["season"].as_u64(), due)
            })
            .collect()
    };
    let listed = page.call("cleanup_list", json!({})).await;
    let rows = dates(&listed["items"]);
    let [(None, Some(show)), (Some(1), Some(season))] = &rows[..] else {
        panic!("season 1 is due by itself: {listed}");
    };
    assert!(season < show, "{listed}");
    assert_eq!(listed["waiting"], 1, "one title");
    let read = dates(&page.got().await["cleanup"]);
    let due = |date: &String| Some(date.clone());
    let says = [
        (None, due(show)),
        (Some(1), due(season)),
        (Some(2), due(show)),
    ];
    assert_eq!(read, says, "the show's page says the same");

    page.engine.approve_marks().await.unwrap();
    assert_eq!(page.pending().await, [(None, false), (Some(1), true)]);

    // With the timer off nothing is due, so nothing is sooner.
    let mut page = Page::new().await;
    page.mark_all().await;
    page.age_season(1, 14).await;
    let mut settings = CleanupSettings::default();
    settings.auto_approve.enabled = false;
    page.restart_with(settings);
    assert_eq!(page.pending().await, [(None, false)]);
    page.approve(Some(1)).await;
    assert_eq!(page.pending().await, [(None, false), (Some(1), true)]);
}

/// Before a show is approved, its row gives all that goes: its seasons with a row of their own, due
/// sooner or approved, and none that is kept.
#[tokio::test(start_paused = true)]
async fn a_show_says_all_that_its_approval_covers() {
    let page = Page::new().await;
    page.mark_all().await;
    let listed = async || page.call("cleanup_list", json!({})).await["items"].clone();
    let rows = listed().await;
    assert_eq!(rows[0]["whole_show"], Value::Null, "the row is all: {rows}");
    let all = rows[0]["bytes"].clone();

    page.age_season(1, 5).await;
    let rows = listed().await;
    let covers = json!({"bytes": all, "seasons": [1], "kept": []});
    assert_eq!(rows[0]["whole_show"], covers, "season 1 is due sooner");
    assert_ne!(rows[0]["bytes"], all);
    assert_eq!(rows[1]["whole_show"], Value::Null, "a season is itself");
    page.approve(Some(1)).await;
    assert_eq!(listed().await[0]["whole_show"], covers, "and is approved");

    page.save(json!({"seasons_kept": [1]})).await.unwrap();
    let rows = listed().await;
    let covers = json!({"bytes": rows[0]["bytes"], "seasons": [], "kept": [1]});
    assert_eq!(rows[0]["whole_show"], covers);
    page.approve(None).await;
    assert_eq!(page.pending().await, [(None, true), (Some(1), false)]);

    let page = Page::new().await;
    page.mark_all().await;
    page.age_season(1, 5).await;
    page.approve(None).await;
    let rows = page.call("cleanup_list", json!({})).await["items"].clone();
    let rows = rows.as_array().unwrap();
    assert_eq!(
        (rows.len(), &rows[0]["bytes"]),
        (1, &all),
        "it took what the row said"
    );
}

/// With every season approved on its own, the show's row would hold nothing.
#[tokio::test(start_paused = true)]
async fn a_show_with_each_season_approved_is_its_seasons() {
    let page = Page::new().await;
    page.mark_all().await;
    page.approve(Some(1)).await;
    page.approve(Some(2)).await;
    assert_eq!(page.pending().await, [(Some(1), true), (Some(2), true)]);
    page.approve(None).await;
    assert_eq!(page.pending().await, [(None, true)]);
}

/// What is marked is wanted by Keep alone: the tick is refused, and a save may keep and untick.
#[tokio::test(start_paused = true)]
async fn a_marked_season_is_wanted_only_once_kept() {
    let page = Page::new().await;
    page.automate(
        "one",
        json!({"name": "One", "triggers": ["season.enumerated"],
            "code": "fn run(event) { if event.season.number == 1 { [cleanup_mark()] } else { [] } }"}),
    )
    .await;
    page.engine.enumerate().await.unwrap();
    let wanted = async || {
        let seasons = page.seasons().await;
        (seasons.into_iter())
            .filter_map(|(season, wanted, _)| wanted.then_some(season))
            .collect::<Vec<_>>()
    };
    assert_eq!(wanted().await, [2, 3]);
    let plan = json!({"seasons_wanted": [1], "plan": true});
    let plan = page.save(plan).await.unwrap();
    assert_eq!(plan["refused"][0]["part"], "wanted", "{plan}");
    page.save(json!({"seasons_wanted": [1]})).await.unwrap_err();
    // Not of season 1.
    page.save(json!({"new_episodes": true})).await.unwrap();
    let refused = page.save(json!({"keep": true})).await.unwrap_err();
    assert_eq!(refused.kind, ErrorKind::Conflict, "the show is not marked");

    page.save(json!({"seasons_kept": [1]})).await.unwrap();
    assert_eq!(wanted().await, [1, 2, 3]);
    page.save(json!({"seasons_unwanted": [1]})).await.unwrap();
    assert_eq!(wanted().await, [2, 3], "kept, and a person's to untick");
}

/// Keep fetches what the season misses, as ticking Wanted does.
#[tokio::test(start_paused = true)]
async fn keep_searches_for_what_is_missing() {
    let page = Page::new().await;
    let part = page.missing(1, 2).await;
    page.mark_all().await;
    let jobs = page.jobs_made().await;
    let saved = page.save(json!({"keep": true})).await.unwrap();
    assert_eq!(saved["jobs"].as_array().unwrap().len(), 1, "{saved}");
    assert_eq!(saved["jobs"][0]["part_ids"], json!([part]));
    assert_eq!(page.jobs_made().await, jobs + 1);
    let refused = page.save(json!({"keep": false})).await.unwrap_err();
    assert_eq!(refused.kind, ErrorKind::InvalidInput, "Keep is for good");
}

/// A search, a pick and a new ask are refused as the tick is, before a Tracker is asked.
#[tokio::test(start_paused = true)]
async fn nothing_but_keep_wants_what_is_marked() {
    let page = Page::new().await;
    page.mark_all().await;
    let (jobs, seasons) = (page.jobs_made().await, page.seasons().await);
    let title = &page.title;
    let name = "Marrow.S02.1080p.WEB-DL.H.264-NTb";
    for (tool, input) in [
        ("title_search", json!({"title_id": title})),
        ("title_search", json!({"title_id": title, "season": 2})),
        (
            "title_search",
            json!({"title_id": title, "season": 2, "plan": true}),
        ),
        (
            "title_set_pick",
            json!({"title_id": title, "release_name": name}),
        ),
        (
            "title_update",
            json!({"title_id": title, "release_names": [name]}),
        ),
        (
            "title_create",
            json!({"kind": "show", "name": "Marrow", "year": 2024, "profile_id": "any"}),
        ),
    ] {
        let refused = page.try_call(tool, input.clone()).await.unwrap_err();
        assert_eq!(refused.kind, ErrorKind::Conflict, "{tool} {input}");
        assert!(refused.message.contains("keep it first"), "{refused:?}");
    }
    let plan = json!({"title_id": title, "plan": true});
    let plan = page.call("title_search", plan).await;
    assert_eq!(plan["not_searched"], "canceled");
    assert_eq!(page.jobs_made().await, jobs);
    assert_eq!(page.seasons().await, seasons);
    assert_eq!(page.stands().await.len(), 3);

    page.save(json!({"seasons_kept": [2]})).await.unwrap();
    page.call("title_search", json!({"title_id": title})).await;
}

/// Nothing stops a Download moving into the Library, so its season waits for the next pass.
#[tokio::test(start_paused = true)]
async fn a_season_with_a_download_moving_in_is_marked_later() {
    let page = Page::new().await;
    page.save(json!({"seasons_unwanted": [3]})).await.unwrap();
    page.save(json!({"seasons_wanted": [3]})).await.unwrap();
    downloading(&page, "process", 1, 1).await;
    page.automate(
        "seasons",
        json!({"name": "Old seasons", "triggers": ["season.enumerated"],
            "code": "fn run(event) { [cleanup_mark()] }"}),
    )
    .await;
    page.engine.enumerate().await.unwrap();
    assert_eq!(page.pending().await, [(Some(2), false)]);
    downloading(&page, "fetch", 1, 1).await;
    page.engine.enumerate().await.unwrap();
    assert_eq!(page.pending().await, [(Some(1), false), (Some(2), false)]);
}

/// A Title with no Profile yet can still be given one, and is wanted by Keep.
#[tokio::test(start_paused = true)]
async fn a_new_profile_wants_nothing_of_what_is_marked() {
    let page = Page::new().await;
    let title = page.title.clone();
    (page.store)
        .call(move |c| {
            c.execute("DELETE FROM want WHERE title_id = ?1", [&title])?;
            let none = "UPDATE title SET body = json_remove(body, '$.profile_id') WHERE id = ?1";
            c.execute(none, [&title])?;
            Ok(())
        })
        .await
        .unwrap();
    page.mark_all().await;
    page.save(json!({"profile_id": "any"})).await.unwrap();
    assert!(page.seasons().await.iter().all(|(_, wanted, _)| !wanted));
    page.save(json!({"keep": true})).await.unwrap();
    let seasons = page.seasons().await;
    assert_eq!(
        seasons,
        [(1, true, false), (2, true, false), (3, false, true)]
    );
}

#[tokio::test(start_paused = true)]
async fn deleted_seasons_end_their_marks_and_keep_stays() {
    let page = Page::new().await;
    page.mark_all().await;
    page.save(json!({"seasons_kept": [1]})).await.unwrap();
    page.save(json!({"seasons_unwanted": [1, 2], "seasons_deleted": [1]}))
        .await
        .unwrap();
    assert_eq!(
        page.stands().await,
        [
            (None, true, false, false),
            (Some(1), false, false, true),
            (Some(2), true, false, false)
        ]
    );
    page.save(json!({"seasons_deleted": [2]})).await.unwrap();
    assert_eq!(page.stands().await, [(Some(1), false, false, true)]);
}

#[tokio::test(start_paused = true)]
async fn files_a_scan_finds_gone_end_their_marks() {
    let page = Page::new().await;
    page.mark_all().await;
    assert_eq!(page.stands().await.len(), 3);
    let season = page.path("shows/Marrow (2024)/Season 02");
    std::fs::remove_dir_all(season).unwrap();
    page.engine.scan_library().await.unwrap().unwrap();
    assert_eq!(
        page.stands().await,
        [(None, true, false, false), (Some(1), true, false, false)]
    );
}

#[tokio::test(start_paused = true)]
async fn another_match_ends_the_marks() {
    let page = Page::new().await;
    page.mark_all().await;
    page.approve(None).await;
    page.save(json!({"seasons_kept": [2]})).await.unwrap();
    page.save(json!({"match_ids": {"tmdb_id": 870_002}}))
        .await
        .unwrap();
    assert_eq!(page.stands().await, [(Some(2), false, false, true)]);
}

/// In Shadow too: an approval deletes nothing. One approval of the show is of its seasons too.
#[tokio::test(start_paused = true)]
async fn the_timer_approves_by_its_settings() {
    for mode in [Mode::Active, Mode::Shadow] {
        for (enabled, days, age, approved) in [
            (true, 14, 14, 1),
            (true, 14, 13, 0),
            (true, 1, 13, 1),
            (false, 1, 90, 0),
        ] {
            let mut page = Page::in_mode(mode).await;
            page.mark_all().await;
            page.age_marks(age).await;
            let mut settings = CleanupSettings::default();
            settings.auto_approve.enabled = enabled;
            settings.auto_approve.after = Span::days(days);
            page.restart_with(settings);
            page.engine.approve_marks().await.unwrap();
            let events = page.events("%cleanup_approved").await;
            assert_eq!(events.len(), approved, "{mode:?} {enabled} {days} {age}");
            assert!(events.iter().all(|(_, by)| by.is_none()));
            let listed = page.call("cleanup_list", json!({})).await;
            let says = !listed["items"][0]["approves_at"].is_null();
            assert_eq!(says, enabled && approved == 0, "{listed}");
        }
    }
}
