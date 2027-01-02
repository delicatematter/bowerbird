//! Leaving Shadow (BEHAVIORS.md 5.13): the Titles listed, and what Queue, Lock and Skip leave for
//! Active. Whether a file is listed is `CompiledProfile::at_target`'s, tested beside it.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

use crate::common;

use std::ops::Deref;
use std::sync::Arc;
use std::time::Duration;

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::TitleId;
use bowerbird_core::{ErrorKind, Mode, PartState, date};
use bowerbird_titles::want;
use common::{DAY, GB, Rig, World, now, release_gb};
use serde_json::{Value, json};
use tokio::time::Instant;

const HD: &str = r#"{"source":"web_dl","resolution":"1080p","three_d":false,"interlaced":false}"#;
const SMALL: &str = r#"{"source":"web_dl","resolution":"720p","three_d":false,"interlaced":false}"#;

struct Library {
    rig: Rig,
    tracker: Arc<FakeFeed>,
}

impl Deref for Library {
    type Target = Rig;

    fn deref(&self) -> &Rig {
        &self.rig
    }
}

impl Library {
    /// In Shadow, under `p`: 1080p near 3 GB an hour.
    fn new() -> Self {
        let mut world = World::with_media_paths(|dir| {
            vec![("films", dir.join("films")), ("shows", dir.join("shows"))]
        });
        world.mode = Mode::Shadow;
        let tracker = FakeFeed::new(true);
        let level = |target| {
            json!({ "levels": [
                { "resolution": "1080p", "min": "1GB/h", "max": "10GB/h", "target": target },
            ] })
        };
        let profiles = json!({ "p": level("3GB/h"), "large": level("6GB/h") });
        let rig = Rig::with(world, profiles, |plugins| {
            plugins.trackers = common::trackers(vec![("tracker", tracker.clone())]);
        });
        Self { rig, tracker }
    }

    /// A film of 2 hours, holding `held` (bytes and quality), or missing.
    async fn film(&self, name: &str, held: Option<(u64, &'static str)>) -> TitleId {
        let missing = PartState::Missing;
        let (want, part) = (self.matched_film(name, 2021, "p", missing, Some(120))).await;
        let path = format!("{name} (2021)/{name}.mkv");
        (self.store)
            .call(move |c| {
                if let Some((bytes, quality)) = held {
                    common::hold(c, &part, "films", &path, bytes, quality)?;
                    want::set_part_state(c, &part, PartState::Available)?;
                }
                want::found_missing(c, [&part])
            })
            .await
            .unwrap();
        want.title.id
    }

    /// A show of one season of hour-long episodes, each holding what `held` says.
    async fn show(&self, name: &str, held: &[Option<(u64, &'static str)>]) -> TitleId {
        let episodes: Vec<(u32, u32)> = (1..).zip(held).map(|(n, _)| (1, n)).collect();
        let want = (self.matched_show(name, 2020, "p", &episodes, Some(60))).await;
        let (id, held, name) = (want.title.id.clone(), held.to_vec(), name.to_owned());
        (self.store)
            .call(move |c| {
                let parts = want::parts(c, &id)?;
                for (part, held) in parts.iter().zip(held) {
                    if let Some((bytes, quality)) = held {
                        let path = format!("{name}/Season 01/{name} - {}.mkv", part.id);
                        common::hold(c, &part.id, "shows", &path, bytes, quality)?;
                        want::set_part_state(c, &part.id, PartState::Available)?;
                    }
                }
                want::found_missing(c, parts.iter().map(|part| &part.id))
            })
            .await
            .unwrap();
        want.title.id
    }

    /// Starts again in active at `at`, with the scan that start runs.
    async fn start_active(&mut self, at: i64) {
        self.rig.world.mode = Mode::Active;
        self.rig.restart();
        self.run(at).await;
        self.work(5).await;
        self.run(at + 60).await;
        self.run(at + 120).await;
    }

    async fn plan(&self) -> Value {
        self.call("shadow_plan", json!({})).await
    }

    async fn leave(&self, upgrades: &str) -> Value {
        (self.call("shadow_leave", json!({ "upgrades": upgrades }))).await
    }

    /// The Release of each running Job with a Shadow choice, by name.
    async fn choices(&self) -> Vec<String> {
        let jobs = self.call("job_list", json!({ "state": "running" })).await;
        let mut names: Vec<String> = (jobs["items"].as_array().unwrap().iter())
            .filter(|job| job["shadowed_at"].is_string())
            .map(|job| job["release_name"].as_str().unwrap().to_owned())
            .collect();
        names.sort();
        names
    }

    /// How many Parts the running Jobs hold.
    async fn job_parts(&self) -> i64 {
        (self.count(
            "SELECT count(*) FROM job_part JOIN job ON job.id = job_part.job_id
             WHERE json_extract(job.body, '$.state') = 'running'",
        ))
        .await
    }

    /// How many queued Tasks may start by `now`.
    async fn due(&self, now: i64) -> usize {
        let starts = |task: &Value| task["not_before"].as_str().and_then(date::seconds);
        (self.queued().await.iter())
            .filter(|task| starts(task).is_none_or(|at| at <= now))
            .count()
    }

    /// Queued Tasks, first to start first.
    async fn queued(&self) -> Vec<Value> {
        let listed = self.call("task_list", json!({ "limit": 100 })).await;
        let mut queued: Vec<Value> = (listed["items"].as_array().unwrap().iter())
            .filter(|task| task["state"] == "queued")
            .cloned()
            .collect();
        queued.sort_by_key(|task| task["not_before"].as_str().map(str::to_owned));
        queued
    }
}

fn names(plan: &Value) -> Vec<&str> {
    (plan["unmet"].as_array().unwrap().iter())
        .map(|title| title["name"].as_str().unwrap())
        .collect()
}

/// Sizes are of the files that would be replaced alone; one that meets its
/// Profile, a Locked Title's and one nothing asks for are left out. A new Profile judges the one
/// Title again.
#[tokio::test]
async fn the_plan_lists_each_title_with_files_its_profile_would_replace() {
    let library = Library::new();
    let small = library.film("The Low Tide", Some((GB, SMALL))).await;
    library.film("Even Keel", Some((6 * GB, HD))).await;
    let locked = library.film("Old Mill", Some((GB, SMALL))).await;
    library.film("Open Field", None).await;
    let held = [
        Some((GB, SMALL)),
        Some((10 * GB, HD)),
        Some((3 * GB, HD)),
        None,
    ];
    let show = library.show("Harbor Lights", &held).await;
    let unwanted = library.film("Dry Dock", Some((GB, SMALL))).await;
    let lock = json!({ "title_id": locked, "locked": true });
    library.call("title_update", lock).await;
    (library.store)
        .call(move |c| {
            c.execute("DELETE FROM want WHERE title_id = ?1", [&unwanted])?;
            Ok(())
        })
        .await
        .unwrap();

    let plan = library.plan().await;
    assert_eq!(plan["titles"], 5, "{plan}");
    assert_eq!(names(&plan), ["Harbor Lights", "The Low Tide"], "{plan}");
    let row = &plan["unmet"][0];
    let numbers = ["bytes", "target_bytes"];
    let numbers = numbers.map(|key| row[key].as_u64().unwrap());
    assert_eq!(numbers, [11 * GB, 6 * GB], "{row}");
    assert_eq!(row["quality_met"], false);
    let resolutions = ["720p", "1080p"].map(|r| json!(r));
    assert_eq!(
        [0, 1].map(|n| row["qualities"][n]["resolution"].clone()),
        resolutions
    );

    let of = |id: &TitleId| json!({ "title_id": id });
    let one = library.call("shadow_plan", of(&show)).await;
    assert_eq!(one["unmet"], json!([row]), "one title reads as in the list");
    for (profile, bytes) in [("large", 12 * GB), ("p", 6 * GB)] {
        let set = json!({ "title_id": small, "profile_id": profile });
        library.call("title_update", set).await;
        let one = library.call("shadow_plan", of(&small)).await;
        assert_eq!(one["unmet"][0]["target_bytes"], bytes, "{profile}: {one}");
    }
}

const FILM: &str = "Low.Tide.2021.1080p.WEB-DL-GRP";
const MISSING: &str = "Open.Field.2021.1080p.WEB-DL-GRP";
const EPISODE: &str = "Harbor.Lights.S01E02.1080p.WEB-DL-GRP";
const EPISODE_3: &str = "Harbor.Lights.S01E03.1080p.WEB-DL-GRP";

/// Every choice keeps what is missing for Active and drops the upgrades picked in Shadow. Lock
/// alone locks, the listed Titles only; Queue alone queues; after Skip a Feed still upgrades.
#[tokio::test(start_paused = true)]
async fn queue_lock_and_skip_leave_active_the_missing_and_their_own_share_of_the_upgrades() {
    let sorted = |names: &[&str]| {
        let mut names: Vec<String> = names.iter().map(|&name| name.to_owned()).collect();
        names.sort();
        names
    };
    for (choice, locked, queued, later) in [
        ("queue", 0, 2, true),
        ("lock", 2, 0, false),
        ("skip", 0, 0, true),
    ] {
        let mut library = Library::new();
        let film = library.film("Low Tide", Some((GB, SMALL))).await;
        library.film("Even Keel", Some((6 * GB, HD))).await;
        library.film("Open Field", None).await;
        let show = (library.show("Harbor Lights", &[Some((GB, SMALL)), None, None])).await;
        let offered = [
            release_gb(FILM, 6),
            release_gb(MISSING, 6),
            release_gb(EPISODE, 3),
            release_gb(EPISODE_3, 3),
        ];
        library.tracker.publish(offered);
        library.run(now()).await;
        library.run(now() + 60).await;
        let all = sorted(&[FILM, MISSING, EPISODE, EPISODE_3]);
        assert_eq!(library.choices().await, all, "{choice}: picked in shadow");
        let plan = library.plan().await;
        assert_eq!(plan["missing_titles"], 2, "{choice}: 2 of one show");

        let left = library.leave(choice).await;
        assert_eq!(left["titles"], locked + queued, "{choice}");
        let missing = sorted(&[MISSING, EPISODE, EPISODE_3]);
        assert_eq!(library.choices().await, missing, "{choice}: left waiting");
        assert_eq!(library.queued().await.len(), queued, "{choice}");
        let titles = library.call("title_list", json!({ "locked": true })).await;
        assert_eq!(titles["total"], locked, "{choice}: {titles}");

        library.tracker.find(vec![
            release_gb(MISSING, 6),
            release_gb(EPISODE, 3),
            release_gb(EPISODE_3, 3),
        ]);
        library.start_active(now() + 120).await;
        let mut taken = library.taken();
        taken.sort();
        assert_eq!(taken, missing, "{choice}: downloaded after the switch");
        library
            .tracker
            .publish([release_gb("Low.Tide.2021.1080p.WEB-DL-NEW", 6)]);
        library.run(now() + 1200).await;
        library.run(now() + 1260).await;
        let upgraded = library.taken().len() > missing.len();
        assert_eq!(
            upgraded, later,
            "{choice}: a feed's better release, {film} {show}"
        );
    }
}

const PACK: &str = "Harbor.Lights.S01.1080p.WEB-DL-GRP";

/// A waiting season pack better than the files held brings Skip and Lock what is missing, and
/// nothing when that is one episode. So does its search when a Tracker's limit held it back.
/// Queue alone replaces.
#[tokio::test(start_paused = true)]
async fn skip_and_lock_fill_a_season_and_replace_none_of_it() {
    let (held, gap) = (Some((2 * GB, HD)), None);
    for (choice, episodes, paused, brings) in [
        ("skip", [held, held, held, gap, gap], false, 2),
        ("skip", [held, held, held, gap, gap], true, 2),
        ("skip", [held, held, held, held, gap], false, 0),
        ("lock", [held, held, held, gap, gap], false, 2),
        ("queue", [held, held, held, gap, gap], false, 5),
    ] {
        let case = format!("{choice}, {brings} of 5, paused {paused}");
        let mut library = Library::new();
        library.show("Harbor Lights", &episodes).await;
        library.tracker.publish([release_gb(PACK, 15)]);
        library.run(now()).await;
        library.run(now() + 60).await;
        assert_eq!(library.choices().await, [PACK], "{case}");
        assert_eq!(library.job_parts().await, 5, "{case}: chosen in shadow");

        library.leave(choice).await;
        library.tracker.find(vec![release_gb(PACK, 15)]);
        if paused {
            *library.tracker.paused_until.lock().unwrap() = Some(now() + 600);
        }
        library.start_active(now() + 120).await;
        if paused {
            assert!(library.taken().is_empty(), "{case}");
            *library.tracker.paused_until.lock().unwrap() = None;
            library.work(120).await;
        }
        assert_eq!(library.taken().len(), usize::from(brings > 0), "{case}");
        assert_eq!(library.job_parts().await, brings, "{case}");
    }
}

/// An episode and a film another program placed since the last scan, one with a choice and one
/// still to be chosen, are held before anything is searched for.
#[tokio::test(start_paused = true)]
async fn what_came_on_disk_before_the_switch_is_not_downloaded() {
    let mut library = Library::new();
    let show = (library.show("Harbor Lights", &[Some((3 * GB, HD)), None])).await;
    library.tracker.publish([release_gb(EPISODE, 3)]);
    library.run(now()).await;
    library.run(now() + 60).await;
    assert_eq!(library.choices().await, [EPISODE]);
    let film = library.film("Open Field", None).await;
    library
        .call("title_search", json!({ "title_id": film }))
        .await;
    assert_eq!(library.job_parts().await, 2, "the film's search waits");
    let placed = [
        (
            "shows",
            "Harbor Lights/Season 01/Harbor Lights - S01E02.mkv",
        ),
        ("films", "Open Field (2021)/Open Field (2021).mkv"),
    ];
    (library.store)
        .call(move |c| {
            for (media_path, path) in placed {
                common::on_disk(c, media_path, path, 3 * GB);
            }
            Ok(())
        })
        .await
        .unwrap();

    library.leave("skip").await;
    let others = [
        "Harbor.Lights.S01E02.1080p.WEB-DL-NEW",
        "Open.Field.2021.1080p.WEB-DL-NEW",
    ];
    library
        .tracker
        .find(others.map(|name| release_gb(name, 3)).to_vec());
    library.start_active(now() + 2 * 3600).await;
    assert!(library.taken().is_empty(), "{:?}", library.taken());
    for id in [show, film] {
        let title = library.call("title_read", json!({ "title_id": id })).await;
        assert_eq!(title["parts_missing"], 0, "{title}");
    }
}

/// Locked is refused while a better file is moving into the Library (BEHAVIORS.md 5.15), and then
/// none of the Titles listed is Locked and no choice is dropped.
#[tokio::test]
async fn lock_changes_nothing_while_a_title_listed_is_moving_in() {
    let library = Library::new();
    library.film("Even Keel", Some((GB, SMALL))).await;
    let moving = library.film("Low Tide", Some((GB, SMALL))).await;
    library.tracker.publish([release_gb(FILM, 6)]);
    library.run(now()).await;
    library.run(now() + 60).await;
    assert_eq!(library.choices().await, [FILM]);
    (library.store)
        .call(move |c| {
            let sql = "UPDATE job SET body = json_set(body, '$.stage', 'process',
                 '$.client_download_id', 'hash') WHERE title_id = ?1";
            assert_eq!(c.execute(sql, [&moving])?, 1, "one running job");
            Ok(())
        })
        .await
        .unwrap();

    let lock = json!({ "upgrades": "lock" });
    let refused = library.try_call("shadow_leave", lock).await.unwrap_err();
    assert_eq!(refused.kind, ErrorKind::Conflict);
    let titles = library.call("title_list", json!({ "locked": true })).await;
    assert_eq!(titles["total"], 0, "{titles}");
    assert_eq!(library.choices().await, [FILM]);
}

/// Ten a day, the first at once, each Title once however often Queue is pressed. One Locked or
/// removed by its turn is not searched, and one put off can still be searched now.
#[tokio::test(start_paused = true)]
async fn queued_upgrades_are_searched_ten_a_day() {
    let mut library = Library::new();
    let mut titles = Vec::new();
    for n in 10..22 {
        let (name, held) = (format!("Title {n}"), Some((GB, SMALL)));
        titles.push(match n {
            // Its missing episode would still be searched for.
            13 => library.show(&name, &[held, None]).await,
            _ => library.film(&name, held).await,
        });
    }
    let start = now();
    assert_eq!(library.leave("queue").await["titles"], 12);
    let again = library.leave("queue").await;
    assert_eq!(
        (&again["titles"], &again["change"]),
        (&json!(0), &Value::Null)
    );
    let queued = library.queued().await;
    let starts: Vec<i64> = (queued.iter())
        .map(|task| date::seconds(task["not_before"].as_str().unwrap()).unwrap())
        .collect();
    assert_eq!(starts.len(), 12);
    assert!((starts[0] - start).abs() <= 5, "the first at once");
    let gaps: Vec<i64> = starts.windows(2).map(|pair| pair[1] - pair[0]).collect();
    assert_eq!(gaps, [DAY / 10; 11]);
    assert_eq!(library.due(now()).await, 1);

    library.rig.world.mode = Mode::Active;
    library.rig.restart();
    let lock = json!({ "title_id": titles[3], "locked": true });
    library.call("title_update", lock).await;
    let remove = json!({ "title_id": titles[4], "deletes_files": true });
    library.call("title_delete", remove).await;
    let now_too =
        json!({ "search": true, "changes": [{ "kind": "title.search", "title_id": titles[11] }] });
    let added = library.call("task_add", now_too).await;
    assert_eq!(added["items"][0]["refused"], Value::Null, "{added}");
    assert_eq!(library.due(now()).await, 2);

    let clock = Instant::now();
    let mut searched = Vec::new();
    for half_days in 0..4 {
        let until = clock + Duration::from_secs(half_days * 43_200);
        while Instant::now() < until {
            let next = Instant::now() + Duration::from_secs(1800);
            tokio::time::sleep_until(next.min(until)).await;
            library.work(120).await;
        }
        library.work(120).await;
        let passed = i64::try_from(clock.elapsed().as_secs()).unwrap();
        assert_eq!(library.due(now() + passed).await, 0, "the rest put off");
        assert_eq!(library.queued().await.is_empty(), half_days == 3);
        let mut names: Vec<String> = (library.tracker.queries().into_iter())
            .map(|query| query.name)
            .collect();
        names.sort();
        names.dedup();
        searched.push(names.len());
    }
    // The first and the one asked for now; then five each half day, less the Locked and the
    // removed.
    assert_eq!(searched, [2, 5, 10, 10]);
}

/// An upgrade put off and asked to run now is searched at once, and the others keep their times.
/// One Locked since is not searched. One whose Tracker takes no search waits for it, and cannot
/// be asked again until then.
#[tokio::test(start_paused = true)]
async fn a_queued_upgrade_run_now_waits_only_for_its_tracker() {
    let mut library = Library::new();
    let mut titles = Vec::new();
    let held = Some((GB, SMALL));
    for name in ["Amber", "Birch", "Cedar", "Dune", "Elm"] {
        titles.push(match name {
            // Its missing episode would still be searched for.
            "Dune" => library.show(name, &[held, None]).await,
            _ => library.film(name, held).await,
        });
    }
    library.leave("queue").await;
    library.rig.world.mode = Mode::Active;
    library.rig.restart();
    library.work(60).await;
    let searched = || library.tracker.queries().len();
    assert_eq!((searched(), library.queued().await.len()), (1, 4));
    let waiting = library.queued().await;
    let run = |n: usize| {
        let task = waiting
            .iter()
            .find(|task| task["change"]["title_id"] == json!(titles[n]));
        json!({ "task_id": task.unwrap()["id"] })
    };

    let last = library.call("task_run", run(4)).await;
    assert!(last["change"].is_string(), "{last}");
    library.work(60).await;
    assert_eq!(searched(), 2, "the last one, now");
    let left = library.queued().await;
    assert_eq!(left, waiting[..3], "the others keep their times");

    let lock = json!({ "title_id": titles[3], "locked": true });
    library.call("title_update", lock).await;
    library.call("task_run", run(3)).await;
    library.work(60).await;
    assert_eq!((searched(), library.queued().await.len()), (2, 2), "Locked");

    let until = now() + DAY;
    *library.tracker.paused_until.lock().unwrap() = Some(until);
    library.call("task_run", run(2)).await;
    library.work(60).await;
    assert_eq!(searched(), 2, "its tracker is held");
    let held = library.queued().await;
    let held = (held.iter()).find(|task| task["id"] == run(2)["task_id"]);
    assert_eq!(held.unwrap()["waits"]["until"], date::timestamp(until));
    let refused = library.try_call("task_run", run(2)).await.unwrap_err();
    assert_eq!(refused.kind, ErrorKind::Conflict);

    *library.tracker.paused_until.lock().unwrap() = None;
    library.work(120).await;
    assert_eq!((searched(), library.queued().await.len()), (3, 1));
}
