//! Marks, Keep and approval through the operations, the timer, the `enumerate` pass, and each way
//! files go (BEHAVIORS.md 5.54, 5.55).
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]
#![allow(clippy::disallowed_methods, reason = "tests delete their own files")]

use bowerbird_core::{ErrorKind, Mode, Span};
use bowerbird_engine::CleanupSettings;
use serde_json::{Value, json};

use crate::title_update::Page;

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
    assert_eq!(said(first), (false, "1 Title marked".to_owned()));
    let again = page.engine.enumerate().await.unwrap();
    assert_eq!(said(again), (true, "Nothing marked".to_owned()));

    let listed = page.call("cleanup_list", json!({"limit": 1})).await;
    assert_eq!(
        (&listed["total"], &listed["waiting"]),
        (&json!(2), &json!(2))
    );
    assert_eq!(listed["items"][0]["bytes"], 80, "{listed}");
    assert_eq!(page.approve(Some(1)).await["change"], "approved");
    assert_eq!(page.approve(Some(1)).await["change"], Value::Null);
    let listed = page.call("cleanup_list", json!({})).await;
    assert_eq!(rows(&listed), [(Some(1), true), (Some(2), false)]);
    assert_eq!(listed["waiting"], 1);

    page.save(json!({"seasons_kept": [1]})).await.unwrap();
    assert_eq!(page.pending().await, [(Some(2), false)]);
    assert_eq!(
        page.stands().await,
        [(Some(1), true, true, true), (Some(2), true, false, false)]
    );
    page.save(json!({"keep": true})).await.unwrap();
    assert_eq!(page.pending().await, []);
    let input = json!({"title_id": page.title, "season": 2});
    let refused = page.try_call("cleanup_approve", input).await.unwrap_err();
    assert_eq!(refused.kind, ErrorKind::Conflict);

    page.save(json!({"keep": false, "seasons_not_kept": [1]}))
        .await
        .unwrap();
    assert_eq!(page.pending().await, [(Some(1), false), (Some(2), false)]);
    let names: Vec<_> = (page.events("%cleanup%").await.into_iter())
        .map(|(name, by)| (name, by.unwrap()))
        .collect();
    let marked = ("season.cleanup_marked".to_owned(), "automation".to_owned());
    assert_eq!(names[..2], [marked.clone(), marked]);
    assert_eq!(names[2].0, "season.cleanup_approved");
    assert_eq!(names.len(), 3);
}

#[tokio::test(start_paused = true)]
async fn a_save_says_what_keep_did_and_refuses_what_is_not_there() {
    let page = Page::new().await;
    let plan = json!({"keep": true, "seasons_kept": [9], "plan": true});
    let plan = page.save(plan).await.unwrap();
    assert_eq!(plan["refused"][0]["part"], "keep", "{plan}");
    assert_eq!(page.stands().await, []);
    let both = json!({"seasons_kept": [1], "seasons_not_kept": [1]});
    assert_eq!(
        page.save(both).await.unwrap_err().kind,
        ErrorKind::InvalidInput
    );
    let saved = page.save(json!({"keep": true, "seasons_kept": [1]})).await;
    assert_eq!(saved.unwrap()["change"], "kept · season 1 kept");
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

/// In Shadow too: an approval deletes nothing.
#[tokio::test(start_paused = true)]
async fn the_timer_approves_by_its_settings() {
    for mode in [Mode::Active, Mode::Shadow] {
        for (enabled, days, age, approved) in [
            (true, 14, 14, 3),
            (true, 14, 13, 0),
            (true, 1, 13, 3),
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
