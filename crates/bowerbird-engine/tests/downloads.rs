//! What the engine asks the download client, and how often: one request per tick for
//! every running Download and one list of its category, one more every 2 s while a page
//! is open.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

use crate::common;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::TitleId;
use bowerbird_core::plugin::{
    ClientDownloadId, DownloadFigures, DownloadFile, DownloadProgress, DownloadState,
};
use bowerbird_core::{
    ErrorKind, Nudge, OperationError, PartState, Release, RemoveWhen, SeedingRule, date,
};
use bowerbird_engine::SeedingRules;
use bowerbird_titles::want;
use common::{DAY, Rig, Saved, World, fixed, levels, managed};
use serde_json::{Value, json};

/// `Heronaa`, `Heronab`, ...: one word, so no part reads as a language or a tag.
fn name(n: usize) -> String {
    let (first, second) = (b'a' + (n / 26) as u8, b'a' + (n % 26) as u8);
    format!("Heron{}{}", first as char, second as char)
}

fn release(n: usize) -> Release {
    common::release_from("fake", &format!("{}.2020.1080p.WEB-DL-GROUP", name(n)))
}

fn up() -> Value {
    json!({ "up": levels(&["1080p"]) })
}

/// `count` films, each with its Download added and running.
async fn downloading(count: usize, seeding_rules: Arc<SeedingRules>) -> (Rig, Vec<TitleId>) {
    let releases = (0..count).map(release).collect();
    let rig = Rig::with(World::new(), up(), |plugins| {
        plugins.trackers = common::trackers(vec![("fake", FakeFeed::finding(releases))]);
        plugins.seeding_rules = seeding_rules;
    });
    let mut titles = Vec::new();
    for n in 0..count {
        let (want, _) = rig
            .matched_film(&name(n), 2020, "up", PartState::Missing, None)
            .await;
        let search = rig.engine.search_title(want.title.id.clone());
        search.await.unwrap();
        titles.push(want.title.id);
    }
    rig.engine.tick_at(common::now()).await.unwrap();
    assert_eq!(rig.taken().len(), count, "every download added");
    (rig, titles)
}

fn id(n: usize) -> ClientDownloadId {
    ClientDownloadId::new(format!("fake-{}", n + 1))
}

/// When the client gave the figures stored for the film's Download.
async fn reported_at(world: &World, title_id: &TitleId) -> Option<String> {
    let title_id = title_id.clone();
    world
        .store
        .call(move |c| want::downloads(c, std::slice::from_ref(&title_id)))
        .await
        .unwrap()
        .into_values()
        .flatten()
        .next()
        .map(|progress| progress.reported_at)
}

#[tokio::test]
async fn many_running_downloads_are_read_in_one_request_per_tick() {
    let (rig, titles) = downloading(10, unmanaged()).await;
    let half = |bytes_done| DownloadFigures {
        bytes: Some(100),
        bytes_done: Some(bytes_done),
        ..DownloadFigures::default()
    };
    for n in 0..10 {
        rig.client
            .set_status(&id(n), DownloadState::Downloading, 0.5, half(50));
    }
    let start = common::now();
    let before = rig.client.downloads_calls();
    rig.engine.tick_at(start).await.unwrap();
    assert_eq!(rig.client.downloads_calls(), before + 1, "one for all 10");
    let first = Some(date::timestamp(start));
    assert_eq!(reported_at(&rig, &titles[0]).await, first);

    rig.engine.tick_at(start + 30).await.unwrap();
    assert_eq!(rig.client.downloads_calls(), before + 2);
    assert_eq!(
        reported_at(&rig, &titles[0]).await,
        first,
        "the same figures are not written again"
    );

    rig.client
        .set_status(&id(0), DownloadState::Downloading, 0.6, half(60));
    rig.engine.tick_at(start + 60).await.unwrap();
    assert_eq!(
        reported_at(&rig, &titles[0]).await,
        Some(date::timestamp(start + 60)),
        "moved on"
    );
    assert_eq!(reported_at(&rig, &titles[1]).await, first);
}

/// From a Want's cancel until the round that removes its Download, every page serves
/// the Download as stopping, not gone.
#[tokio::test]
async fn a_canceled_wants_download_reads_stopping_until_it_leaves_the_client() {
    let (rig, titles) = downloading(1, unmanaged()).await;
    let half = DownloadFigures {
        bytes: Some(100),
        bytes_done: Some(50),
        ..DownloadFigures::default()
    };
    rig.client
        .set_status(&id(0), DownloadState::Downloading, 0.5, half);
    rig.engine.tick_at(common::now()).await.unwrap();
    let title_id = &titles[0];
    // As the Want and Title pages read it.
    let input = json!({"title_id": title_id, "held_or_wanted": true});
    let stopping = || async {
        let got = rig.call("title_read", input.clone()).await;
        let listed = rig.call("download_list", json!({})).await;
        [&got["downloads"], &listed["items"]].map(|served| {
            let served = served.as_array().unwrap();
            assert_eq!(served.len(), 1, "{served:?}");
            served[0]["stopping"] == true
        })
    };
    assert_eq!(stopping().await, [false; 2], "running");

    rig.call("title_cancel", json!({"title_id": title_id}))
        .await;
    assert_eq!(stopping().await, [true; 2], "canceled, still in the client");

    rig.engine.tick_at(common::now()).await.unwrap();
    assert_eq!(rig.client.removed(), [id(0)]);
    let got = rig.call("title_read", input.clone()).await;
    assert_eq!(got["downloads"], json!([]), "gone with the download");
}

/// Two Jobs share one Download, each for its own episode. The newer one's episode
/// leaves the Scope: that Job stops, the Download stays for the other, and every page
/// serves it running, Cancel acting on the Job that goes on.
#[tokio::test]
async fn a_download_another_job_still_holds_does_not_read_stopping() {
    let shared = |name: &str| Release {
        info_hash: Some(format!("{:040x}", 9).parse().unwrap()),
        ..common::release_from("fake", name)
    };
    let found = [
        shared("Shoal.Bay.S01E01.1080p.WEB-DL-GROUP"),
        shared("Shoal.Bay.S02E01.1080p.WEB-DL-GROUP"),
    ];
    let rig = Rig::with(World::new(), up(), |plugins| {
        plugins.trackers = common::trackers(vec![("fake", FakeFeed::finding(found.to_vec()))]);
    });
    let want = rig
        .matched_show("Shoal Bay", 2020, "up", &[(1, 1), (2, 1)], None)
        .await;
    let title_id = want.title.id.clone();
    let season_2 = |field: &str| json!({"title_id": want.title.id, field: [2]});
    let listed = || async {
        let items = rig.call("download_list", json!({})).await["items"].clone();
        assert_eq!(items.as_array().unwrap().len(), 1, "{items}");
        items[0].clone()
    };

    rig.call("title_update", season_2("seasons_unwanted")).await;
    rig.engine.search_title(title_id.clone()).await.unwrap();
    rig.engine.tick_at(common::now()).await.unwrap();
    let first = listed().await["job_id"].clone();
    rig.call("title_update", season_2("seasons_wanted")).await;
    rig.engine.search_title(title_id.clone()).await.unwrap();
    rig.engine.tick_at(common::now()).await.unwrap();
    assert_eq!(rig.client.added().len(), 2, "each job added its release");
    // `listed` finds one Download: the client keeps one per info hash.
    listed().await;

    let half = DownloadFigures {
        bytes: Some(100),
        bytes_done: Some(50),
        ..DownloadFigures::default()
    };
    rig.client
        .set_status(&id(0), DownloadState::Downloading, 0.5, half);
    rig.engine.tick_at(common::now()).await.unwrap();
    rig.call("title_update", season_2("seasons_unwanted")).await;

    let row = listed().await;
    assert_eq!(
        (&row["stopping"], &row["job_id"]),
        (&json!(false), &first),
        "{row}"
    );
    let input = json!({"title_id": title_id, "held_or_wanted": true});
    let got = rig.call("title_read", input).await;
    assert_eq!(got["downloads"][0]["stopping"], false, "{got}");

    rig.engine.tick_at(common::now()).await.unwrap();
    assert!(rig.client.removed().is_empty(), "the first job holds it");
    assert_eq!(listed().await["stopping"], false);
}

#[tokio::test]
async fn the_seeding_sweep_reads_every_ratio_from_the_rounds_one_list() {
    let rule = managed(Some(2.0), None, RemoveWhen::Any);
    let (rig, _) = downloading(3, fixed(rule)).await;
    for n in 0..3 {
        let path = PathBuf::from(format!("/downloads/{}.mkv", name(n)));
        rig.client
            .complete(&id(n), vec![DownloadFile { path, bytes: 1 }]);
    }
    let start = common::now();
    let before = rig.client.list_calls();
    rig.engine.tick_at(start).await.unwrap();
    assert_eq!(rig.client.list_calls(), before + 1, "placed, then one list");
    assert_eq!(rig.client.removed(), []);

    let seeded = DownloadFigures {
        ratio: Some(2.5),
        ..DownloadFigures::default()
    };
    rig.client
        .set_status(&id(0), DownloadState::Completed, 1.0, seeded);
    rig.engine.tick_at(start + 30).await.unwrap();
    assert_eq!(
        rig.client.list_calls(),
        before + 2,
        "one call for all three"
    );
    assert_eq!(rig.client.removed(), [id(0)], "only the one past its ratio");
}

/// rTorrent's files are Bowerbird's to delete: one it may not delete holds back no other removal.
#[tokio::test]
async fn a_download_that_cannot_be_removed_holds_back_no_other() {
    let rule = managed(None, Some(5), RemoveWhen::Any);
    let (rig, _) = downloading(3, fixed(rule)).await;
    for n in 0..3 {
        let path = PathBuf::from(format!("/downloads/{}.mkv", name(n)));
        rig.client
            .complete(&id(n), vec![DownloadFile { path, bytes: 1 }]);
    }
    let start = common::now();
    rig.engine.tick_at(start).await.unwrap();
    let refused = OperationError::new(ErrorKind::Unavailable, "cannot delete a file");
    rig.client.fail_removals_of(&id(0), refused.clone());
    rig.client.fail_removals_of(&id(1), refused);
    rig.engine.tick_at(start + 5 * DAY).await.unwrap();
    assert_eq!(rig.client.removed(), [id(2)]);

    let listed = rig.call("download_list", json!({})).await;
    assert_eq!(listed["items"].as_array().unwrap().len(), 2, "tried again");
}

fn unmanaged() -> Arc<SeedingRules> {
    fixed(SeedingRule::UNMANAGED)
}

/// One film, its Download completed and placed at the time it returns.
async fn placed(rules: Arc<SeedingRules>) -> (Rig, i64) {
    let (rig, _) = downloading(1, rules).await;
    let path = PathBuf::from("/downloads/heron.mkv");
    rig.client
        .complete(&id(0), vec![DownloadFile { path, bytes: 1 }]);
    let start = common::now();
    rig.engine.tick_at(start).await.unwrap();
    (rig, start)
}

/// Sets the Download's ratio as the client reports it; `None` reports none.
fn seed_to(rig: &Rig, ratio: Option<f64>) {
    let figures = DownloadFigures {
        ratio,
        ..DownloadFigures::default()
    };
    rig.client
        .set_status(&id(0), DownloadState::Completed, 1.0, figures);
}

/// Each rule over days at a ratio: `any` goes at its ratio or its seed time, whichever first,
/// `all` once both hold. A ratio the client does not report is not met.
#[tokio::test]
async fn a_placed_download_goes_once_its_tracker_s_rule_is_met() {
    let two_or_five_days = |when| managed(Some(2.0), Some(5), when);
    let (any, all) = (
        two_or_five_days(RemoveWhen::Any),
        two_or_five_days(RemoveWhen::All),
    );
    // The rule; the days it stays, each with the ratio then; the day it goes.
    type Day = (i64, Option<f64>);
    let cases: [(SeedingRule, &[Day], Option<Day>); 7] = [
        (SeedingRule::UNMANAGED, &[(365, Some(50.0))], None),
        (
            managed(None, Some(0), RemoveWhen::Any),
            &[],
            Some((0, None)),
        ),
        (any.clone(), &[(4, Some(1.9))], Some((4, Some(2.0)))),
        (any.clone(), &[(4, Some(0.1))], Some((5, Some(0.1)))),
        (any, &[(4, None)], Some((5, None))),
        (
            all.clone(),
            &[(4, Some(3.0)), (6, Some(1.0))],
            Some((6, Some(2.0))),
        ),
        (all, &[(365, None)], None),
    ];
    for (rule, stays, goes) in cases {
        let (rig, start) = placed(fixed(rule.clone())).await;
        for &(day, ratio) in stays {
            seed_to(&rig, ratio);
            rig.engine.tick_at(start + day * DAY).await.unwrap();
            let removed = rig.client.removed();
            assert_eq!(removed, [], "{rule:?}: day {day}, ratio {ratio:?}");
        }
        let Some((day, ratio)) = goes else { continue };
        // A seed time of 0s went as it was placed.
        if day > 0 {
            seed_to(&rig, ratio);
            rig.engine.tick_at(start + day * DAY).await.unwrap();
        }
        let removed = rig.client.removed();
        assert_eq!(removed, [id(0)], "{rule:?}: day {day}, ratio {ratio:?}");
    }
}

/// A Download follows its Tracker's rule as saved now: `download_list` serves it, one whose
/// Tracker is removed from Config is left, and a saved change applies at the next round.
#[tokio::test]
async fn a_placed_download_follows_its_tracker_s_rule_as_saved_now() {
    let saved = Saved::new(managed(Some(2.0), Some(5), RemoveWhen::All));
    let (rig, start) = placed(saved.rules()).await;
    let listed = rig.call("download_list", json!({})).await;
    assert_eq!(
        listed["items"][0]["remove_seeded"],
        json!({"enabled": true, "ratio": 2.0, "seed_time": "5d", "remove_when": "all"}),
        "as placed"
    );

    saved.set(None);
    seed_to(&rig, Some(5.0));
    rig.engine.tick_at(start + 6 * DAY).await.unwrap();
    assert_eq!(rig.client.removed(), [], "its tracker removed");

    saved.set(Some(SeedingRule::UNMANAGED));
    rig.engine.tick_at(start + 7 * DAY).await.unwrap();
    assert_eq!(rig.client.removed(), [], "Unmanaged");

    saved.set(Some(managed(Some(2.0), None, RemoveWhen::Any)));
    rig.engine.tick_at(start + 7 * DAY + 30).await.unwrap();
    assert_eq!(rig.client.removed(), [id(0)], "managed, its ratio met");
}

/// Moves the paused clock on in steps, letting the Live read run at each.
async fn pass(span: Duration) {
    let step = Duration::from_millis(100);
    let mut passed = Duration::ZERO;
    while passed < span {
        tokio::time::advance(step).await;
        tokio::task::yield_now().await;
        passed += step;
    }
}

/// Rows the store's connection has changed, and the newest Event.
async fn writes(world: &World) -> (u64, Option<String>) {
    world
        .store
        .call(|c| {
            let last = bowerbird_core::store::event_log::last_id(c)?;
            Ok((c.total_changes(), last.map(|id| id.as_str().to_owned())))
        })
        .await
        .unwrap()
}

#[tokio::test]
async fn running_downloads_are_read_every_two_seconds_only_while_a_live_stream_is_open() {
    let (rig, _) = downloading(2, unmanaged()).await;
    let figures = |bytes_done| DownloadFigures {
        bytes: Some(100),
        bytes_done: Some(bytes_done),
        ..DownloadFigures::default()
    };
    for n in 0..2 {
        rig.client
            .set_status(&id(n), DownloadState::Downloading, 0.1, figures(10));
    }
    rig.engine.tick_at(common::now()).await.unwrap();
    let mut nudges = rig.store.bus().subscribe_nudges();
    tokio::time::pause();
    let reader = rig.engine.clone();
    let reading = tokio::spawn(async move { reader.read_live_progress().await });

    let before = rig.client.downloads_calls();
    pass(Duration::from_secs(60)).await;
    assert_eq!(rig.client.downloads_calls(), before, "no page open");

    let open = rig.store.bus().open_live_stream();
    let stored = writes(&rig).await;
    for step in 1..=4u32 {
        rig.client.set_status(
            &id(0),
            DownloadState::Downloading,
            0.1 * step as f32,
            figures(10 * u64::from(step)),
        );
        pass(Duration::from_secs(2)).await;
    }
    pass(Duration::from_secs(1)).await;
    assert_eq!(
        rig.client.downloads_calls(),
        before + 5,
        "at 0, 2, 4, 6 and 8 s"
    );
    assert_eq!(writes(&rig).await, stored, "nothing stored, no event");
    let mut batches = Vec::new();
    while let Ok(nudge) = nudges.try_recv() {
        if let Nudge::Downloads { downloads } = nudge {
            batches.push(downloads);
        }
    }
    assert_eq!(batches.len(), 5, "one nudge per read");
    assert!(
        batches.iter().all(|batch| batch.len() == 2),
        "every download in each"
    );
    let progress = |batch: &[DownloadProgress]| {
        batch
            .iter()
            .find(|download| download.client_download_id == id(0))
            .map(|download| download.figures.bytes_done)
    };
    assert_eq!(progress(&batches[0]), Some(Some(10)));
    assert_eq!(progress(&batches[4]), Some(Some(40)));

    drop(open);
    let closed = rig.client.downloads_calls();
    pass(Duration::from_secs(60)).await;
    assert_eq!(rig.client.downloads_calls(), closed, "the page closed");
    reading.abort();
}

#[tokio::test]
async fn with_nothing_in_fetch_an_open_page_asks_nothing() {
    let rig = Rig::with(World::new(), json!({}), |_| {});
    tokio::time::pause();
    let reader = rig.engine.clone();
    let reading = tokio::spawn(async move { reader.read_live_progress().await });
    let _open = rig.store.bus().open_live_stream();
    pass(Duration::from_secs(60)).await;
    assert_eq!(rig.client.downloads_calls(), 0);
    reading.abort();
}

/// BEHAVIORS.md 5.32: from the Take on, `title_read`, `title_list_wanted` and
/// `download_list` read one word for the Download at each state the client walks through,
/// before the round's next check: the Live read and `download_list` store the state they read.
#[tokio::test]
async fn a_download_reads_one_word_in_title_read_title_list_wanted_and_download_list() {
    let (rig, titles) = downloading(1, unmanaged()).await;
    let input = json!({"title_id": titles[0], "held_or_wanted": true});
    let got = rig.call("title_read", input).await;
    let want_id = got["want"]["id"].clone();
    let want_word = || async {
        let got = rig.call("title_read", json!({"want_id": want_id})).await;
        got["want"]["state"].as_str().unwrap().to_owned()
    };
    let listed_word = || async {
        let listed = rig.call("title_list_wanted", json!({})).await;
        listed["items"][0]["state"].as_str().unwrap().to_owned()
    };
    let download_row = || async {
        let listed = rig.call("download_list", json!({})).await;
        let row = &listed["items"][0];
        (row["state"].clone(), row["stuck"]["kind"].clone())
    };
    let none = DownloadFigures::default();
    let set = |state| rig.client.set_status(&id(0), state, 0.0, none.clone());

    // The fake client holds an added Download queued.
    assert_eq!(
        [want_word().await, listed_word().await],
        ["queued"; 2],
        "right after the Take"
    );
    assert_eq!(download_row().await, (json!("queued"), json!(null)));

    // Stalled with no peer: qBittorrent says it downloads.
    set(DownloadState::Downloading);
    live_read(&rig, DownloadState::Downloading).await;
    assert_eq!(
        [want_word().await, listed_word().await],
        ["downloading"; 2],
        "the live read"
    );
    assert_eq!(download_row().await, (json!("downloading"), json!(null)));

    tokio::time::pause();
    rig.engine.tick_at(common::now()).await.unwrap();
    tokio::time::advance(Duration::from_secs(90 * 60)).await;
    rig.engine.tick_at(common::now()).await.unwrap();
    tokio::time::resume();
    assert_eq!(
        [want_word().await, listed_word().await],
        ["not_started"; 2],
        "no byte in an hour and a half"
    );
    assert_eq!(
        download_row().await,
        (json!("downloading"), json!("not_started"))
    );

    set(DownloadState::Paused);
    live_read(&rig, DownloadState::Paused).await;
    assert_eq!(
        [want_word().await, listed_word().await],
        ["paused"; 2],
        "the live read"
    );
    assert_eq!(download_row().await, (json!("paused"), json!(null)));

    // No page open: `download_list`'s own read moves the Want.
    set(DownloadState::Queued);
    assert_eq!(download_row().await, (json!("queued"), json!(null)));
    assert_eq!([want_word().await, listed_word().await], ["queued"; 2]);
}

/// Opens a page until the Live read stores `state`, as its Nudge says. Waits on the Nudge,
/// not the clock.
async fn live_read(rig: &Rig, state: DownloadState) {
    let mut nudges = rig.store.bus().subscribe_nudges();
    let reader = rig.engine.clone();
    let reading = tokio::spawn(async move { reader.read_live_progress().await });
    let open = rig.store.bus().open_live_stream();
    let stored = async {
        loop {
            if let Ok(Nudge::Download { download }) = nudges.recv().await
                && download.state == state
            {
                return;
            }
        }
    };
    let waited = tokio::time::timeout(Duration::from_secs(60), stored).await;
    drop(open);
    reading.abort();
    assert!(waited.is_ok(), "the live read stored no {state:?}");
}

/// The sample of `series` exactly, e.g. `bowerbird_download_client_failing`.
fn sample(rendered: &str, series: &str) -> Option<f64> {
    rendered
        .lines()
        .find_map(|line| line.strip_prefix(series)?.strip_prefix(' ')?.parse().ok())
}

/// Each round's list of the category feeds every transfer name: the counter on the
/// recorder the round runs under, the gauges into each scrape's.
#[tokio::test]
async fn a_scrape_shows_what_the_category_moved() {
    let global = bowerbird_core::prometheus::PrometheusRecorder::default();
    let _global = metrics::set_default_local_recorder(&global);
    let (rig, _) = downloading(1, unmanaged()).await;
    let figures = |downloaded, uploaded| DownloadFigures {
        bytes_per_second: Some(300),
        upload_bytes_per_second: Some(20),
        bytes_downloaded: Some(downloaded),
        bytes_uploaded: Some(uploaded),
        ..DownloadFigures::default()
    };
    let scrape = || async {
        let recorder = bowerbird_core::prometheus::PrometheusRecorder::default();
        let handle = recorder.clone();
        rig.engine.set_gauges(Arc::new(recorder)).await.unwrap();
        format!("{}{}", global.render(), handle.render())
    };
    let start = common::now();
    rig.client
        .set_status(&id(0), DownloadState::Downloading, 0.5, figures(1_000, 10));
    rig.engine.tick_at(start).await.unwrap();
    rig.client
        .set_status(&id(0), DownloadState::Downloading, 0.6, figures(4_000, 30));
    rig.engine.tick_at(start + 30).await.unwrap();

    let rendered = scrape().await;
    for (series, value) in [
        ("bowerbird_download_client_failing", 0.0),
        (
            r#"bowerbird_downloads_speed_bytes{direction="down"}"#,
            300.0,
        ),
        (r#"bowerbird_downloads_speed_bytes{direction="up"}"#, 20.0),
        (
            r#"bowerbird_transferred_bytes_total{direction="down",tracker="fake"}"#,
            3_000.0,
        ),
        (
            r#"bowerbird_transferred_bytes_total{direction="up",tracker="fake"}"#,
            20.0,
        ),
        (r#"bowerbird_downloads_complete{tracker="fake"}"#, 0.0),
    ] {
        assert_eq!(
            sample(&rendered, series),
            Some(value),
            "{series}\n{rendered}"
        );
    }

    rig.client
        .fail_lists(Some(bowerbird_core::OperationError::new(
            bowerbird_core::ErrorKind::Unavailable,
            "connection refused",
        )));
    rig.engine.tick_at(start + 60).await.unwrap();
    let rendered = scrape().await;
    assert_eq!(
        sample(&rendered, "bowerbird_download_client_failing"),
        Some(1.0),
        "{rendered}"
    );
    assert!(
        !rendered.contains("bowerbird_downloads_speed_bytes{"),
        "{rendered}"
    );
}
