//! Tasks, through `task_add`, `task_list` and `task_cancel`, against real folders: a
//! list of changes runs in order, survives a restart, and a queued Task can be canceled.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]
#![allow(clippy::disallowed_methods, reason = "tests set up their own files")]

use crate::common;

use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use bowerbird_core::id::{JobId, PartId, TitleId};
use bowerbird_core::plugin::{
    DestinationPath, Placed, PlacementMethod, Placer, Retire, SourcePath, StorageProbe,
};
use bowerbird_core::{ErrorKind, LoggedEvent, Mode, OperationError, PartState};
use bowerbird_files::placer::FilePlacer;
use common::{Across, Rig, World, levels, read};
use futures::FutureExt;
use futures::future::BoxFuture;
use serde_json::{Value, json};
use tokio::sync::broadcast;

struct Lib {
    rig: Rig,
    events: broadcast::Receiver<LoggedEvent>,
}

impl Deref for Lib {
    type Target = Rig;

    fn deref(&self) -> &Rig {
        &self.rig
    }
}

/// A held film in `films`: its id and its folder's name.
struct Film {
    id: TitleId,
    folder: String,
}

fn lib(placer: Arc<dyn Placer>) -> Lib {
    let world = World::with_media_paths(|dir| {
        vec![
            ("films", dir.join("films")),
            ("archive", dir.join("archive")),
        ]
    });
    let profiles = json!({ "hd": levels(&["1080p"]), "uhd": levels(&["2160p"]) });
    let rig = Rig::with(world, profiles, |plugins| plugins.placer = placer);
    let events = rig.bus.subscribe();
    Lib { rig, events }
}

impl Lib {
    async fn film(&self, name: &str) -> Film {
        let (want, part) = self
            .matched_film(name, 2019, "hd", PartState::Available, None)
            .await;
        let folder = format!("{name} (2019)");
        let file = format!("{folder}/{name} (2019).mkv");
        self.write(&format!("films/{file}"), name.as_bytes());
        self.hold(&part, file).await;
        Film {
            id: want.title.id,
            folder,
        }
    }

    fn write(&self, relative: &str, bytes: &[u8]) {
        let path = self.path(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }

    async fn hold(&self, part: &PartId, path: String) {
        let part = part.clone();
        self.store
            .call(move |c| {
                common::hold(
                    c,
                    &part,
                    "films",
                    &path,
                    4,
                    r#"{"resolution":"720p","three_d":false,"interlaced":false}"#,
                )
            })
            .await
            .unwrap();
    }

    async fn add(&self, changes: Value) -> Vec<Value> {
        let added = self.call("task_add", json!({"changes": changes})).await;
        added["items"].as_array().unwrap().clone()
    }

    /// The newest run's Tasks: `(kind, state, reason)`, in the order queued.
    async fn tasks(&self) -> Vec<(String, String, String)> {
        let listed = self.call("task_list", json!({})).await;
        common::queue_order(&listed)
            .iter()
            .map(|task| {
                (
                    task["change"]["kind"].as_str().unwrap().to_owned(),
                    task["state"].as_str().unwrap().to_owned(),
                    task["reason"].as_str().unwrap_or_default().to_owned(),
                )
            })
            .collect()
    }

    async fn states(&self) -> Vec<String> {
        self.tasks().await.into_iter().map(|task| task.1).collect()
    }

    async fn profile_of(&self, film: &Film) -> String {
        let got = self.call("title_read", json!({"title_id": film.id})).await;
        got["title"]["profile_id"].as_str().unwrap().to_owned()
    }

    /// The names of the Events logged since the last call.
    fn logged(&mut self) -> Vec<String> {
        let mut names = Vec::new();
        while let Ok(logged) = self.events.try_recv() {
            names.push(logged.event.name().to_owned());
        }
        names
    }

    fn in_place(&self, media_path: &str, film: &Film) -> bool {
        let video = format!("{media_path}/{0}/{0}.mkv", film.folder);
        self.path(video).is_file()
    }

    /// The names in `archive`.
    fn archive(&self) -> Vec<String> {
        std::fs::read_dir(self.path("archive"))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect()
    }

    /// A fresh Engine over the same store and folders, through `Engine::start`'s first steps.
    /// Its Placer never stalls.
    async fn restart(&mut self) -> Arc<Across> {
        let across = Arc::new(Across::default());
        self.rig.plugins.placer = across.clone();
        self.rig.restart();
        self.engine.remove_placing_leftovers(None).await;
        self.engine.remove_unpack_folders().await;
        self.engine.requeue_cut_short_tasks().await;
        across
    }
}

/// The files `placer` was asked to copy, by name, in order.
fn copied(placer: &Across) -> Vec<String> {
    (placer.sources.lock().unwrap().iter())
        .map(|source| source.file_name().unwrap().to_string_lossy().into_owned())
        .collect()
}

/// A Profile, a move, a removal and a move whose files changed after it was queued: the
/// moves and the removal run in the order given, one at a time; the Profile runs beside them.
/// Each ends done, or failed with its reason. A change its plan refuses is
/// answered refused and never queued.
#[tokio::test]
async fn a_list_of_mixed_changes_runs_in_order_and_each_ends_done_or_failed() {
    let mut lib = lib(Arc::new(FilePlacer));
    let (a, b, c, d) = (
        lib.film("Amber Field").await,
        lib.film("Birch Lane").await,
        lib.film("Cedar Point").await,
        lib.film("Dune Road").await,
    );
    lib.logged();
    let added = lib
        .add(json!([
            {"kind": "title.set_profile", "title_id": a.id, "profile_id": "uhd"},
            {"kind": "file.move", "title_id": b.id, "media_path_id": "archive"},
            {"kind": "title.remove", "title_id": c.id, "deletes_files": true},
            {"kind": "file.move", "title_id": d.id, "media_path_id": "archive"},
            {"kind": "file.move", "title_id": a.id, "media_path_id": "films"},
        ]))
        .await;
    assert!(
        added[..4]
            .iter()
            .all(|item| item["task_ids"].as_array().unwrap().len() == 1),
        "{added:?}"
    );
    assert!(
        added[4]["refused"].as_str().unwrap().contains("already"),
        "{added:?}"
    );
    // Dune Road's file grows after its plan.
    let video = lib.path(format!("films/{0}/{0}.mkv", d.folder));
    std::fs::write(&video, b"a longer file than the plan read").unwrap();

    lib.engine.run_tasks().await;

    let tasks = lib.tasks().await;
    let states: Vec<(&str, &str)> = tasks
        .iter()
        .map(|(kind, state, _)| (kind.as_str(), state.as_str()))
        .collect();
    assert_eq!(
        states,
        [
            ("title.set_profile", "done"),
            ("file.move", "done"),
            ("title.remove", "done"),
            ("file.move", "failed")
        ]
    );
    assert!(tasks[3].2.contains("changed"), "{tasks:?}");
    let mut logged = lib.logged();
    let profile = logged
        .iter()
        .position(|name| name == "title.profile_updated")
        .unwrap();
    logged.remove(profile);
    assert_eq!(
        logged,
        ["title.moved", "title.request_canceled", "title.removed"]
    );
    assert_eq!(lib.profile_of(&a).await, "uhd");
    assert!(lib.in_place("archive", &b) && !lib.in_place("films", &b));
    assert!(lib.in_place("films", &d) && !lib.in_place("archive", &d));
}
/// Three copies of 10, 10 and 5 bytes with 16 free: the second does not fit beside the first,
/// the smaller third does. The plan and the apply answer alike. A copy still queued takes
/// its room from every later move, however it is asked; once it has ended, only the free space
/// counts.
#[tokio::test]
async fn copies_past_the_room_are_refused_in_one_list_and_beside_the_queued_ones() {
    let lib = lib(Arc::new(Across {
        free: Some(16),
        ..Across::default()
    }));
    let (a, b, c, tiny) = (
        lib.film("Birch Lane").await,
        lib.film("Cedar Glen").await,
        lib.film("Dunes").await,
        lib.film("E").await,
    );
    let no_room = |step: &str, reason: &Value, needs: &str| {
        let reason = reason.as_str().unwrap_or_default();
        assert!(
            reason.contains(needs) && reason.contains("16 B"),
            "{step}: {reason}"
        );
    };
    let changes = moves_to_archive(&[&a, &b, &c]);
    let planned = lib
        .call("task_add", json!({"changes": changes, "plan": true}))
        .await;
    for (step, added) in [
        ("plan", planned["items"].as_array().unwrap().clone()),
        ("apply", lib.add(changes).await),
    ] {
        assert!(added[0]["refused"].is_null(), "{step}: {added:?}");
        no_room(step, &added[1]["refused"], "20 B");
        let refused = added[1]["refused"].as_str().unwrap();
        assert!(refused.starts_with("no_room"), "{step}: {refused}");
        assert!(added[2]["refused"].is_null(), "{step}: {added:?}");
    }

    let later = lib.add(moves_to_archive(&[&b])).await;
    no_room("beside the queued", &later[0]["refused"], "25 B");
    for name in ["title_move", "title_update"] {
        let mut input = json!({"title_id": b.id, "media_path_id": "archive", "plan": true});
        let planned = lib.call(name, input.clone()).await;
        assert_eq!(planned["refused"][0]["cause"], "no_room", "{name}");
        no_room(name, &planned["refused"][0]["reason"], "25 B");
        input["plan"] = json!(false);
        if name == "title_move" {
            input["files"] = planned["files"].clone();
        }
        assert!(lib.try_call(name, input).await.is_err(), "{name}");
    }
    assert_eq!(lib.tasks().await.len(), 2, "only the two that fit queued");
    let fits = lib.add(moves_to_archive(&[&tiny])).await;
    assert!(
        fits[0]["refused"].is_null(),
        "one that still fits: {fits:?}"
    );

    lib.engine.run_tasks().await;
    for film in [&a, &c, &tiny] {
        assert!(lib.in_place("archive", film), "ran: {}", film.folder);
    }
    assert!(
        lib.in_place("films", &b) && !lib.in_place("archive", &b),
        "ran: the refused one stays"
    );
    let ended = lib.add(moves_to_archive(&[&b])).await;
    assert!(ended[0]["refused"].is_null(), "once they ended: {ended:?}");
}

/// Copies to two Media paths take each other no room: each has 16 bytes free, and gets 10.
#[tokio::test]
async fn copies_to_two_media_paths_are_not_added_up() {
    let lib = lib(Arc::new(Across {
        free: Some(16),
        ..Across::default()
    }));
    let (a, b) = (lib.film("Birch Lane").await, lib.film("Cedar Glen").await);
    lib.add(moves_to_archive(&[&a])).await;
    lib.engine.run_tasks().await;
    assert!(lib.in_place("archive", &a));
    let added = lib
        .add(json!([
            {"kind": "file.move", "title_id": a.id, "media_path_id": "films"},
            {"kind": "file.move", "title_id": b.id, "media_path_id": "archive"},
        ]))
        .await;
    assert!(
        added.iter().all(|item| item["refused"].is_null()),
        "{added:?}"
    );
}

/// The free space is already without what a running copy wrote: 6 of its 10 bytes are there,
/// so 14 free hold its last 4 and another 10.
#[tokio::test]
async fn a_running_copy_takes_only_the_room_it_has_left() {
    let across = Arc::new(Across {
        free: Some(14),
        stall: Some(1),
        ..Across::default()
    });
    let lib = lib(across.clone());
    let (a, b) = (lib.film("Birch Lane").await, lib.film("Cedar Glen").await);
    lib.add(moves_to_archive(&[&a])).await;
    let engine = lib.engine.clone();
    let running = tokio::spawn(async move { engine.run_tasks().await });
    across.stalled.notified().await;
    let added = lib.add(moves_to_archive(&[&b])).await;
    assert!(!added[0]["refused"].is_null(), "4 bytes written");
    let folder = std::fs::read_dir(lib.path(format!("archive/{}", a.folder))).unwrap();
    let [copy] = &folder
        .map(|entry| entry.unwrap().path())
        .collect::<Vec<_>>()[..]
    else {
        panic!("one copy");
    };
    std::fs::write(copy, b"Birch ").unwrap();
    let added = lib.add(moves_to_archive(&[&b])).await;
    assert!(added[0]["refused"].is_null(), "6 bytes written: {added:?}");
    running.abort();
}

fn moves_to_archive(films: &[&Film]) -> Value {
    (films.iter())
        .map(|film| json!({"kind": "file.move", "title_id": film.id, "media_path_id": "archive"}))
        .collect()
}

/// A canceled Task never runs; the one before it does. A Task that ran cannot be canceled.
/// A run that ended more than 30 days ago is deleted with its Tasks; one younger stays.
#[tokio::test]
async fn a_queued_task_canceled_never_runs_and_its_run_is_deleted_after_30_days() {
    let lib = lib(Arc::new(FilePlacer));
    let (a, c) = (lib.film("Amber Field").await, lib.film("Cedar Point").await);
    let added = lib
        .add(json!([
            {"kind": "title.remove", "title_id": c.id, "deletes_files": true},
            {"kind": "title.set_profile", "title_id": a.id, "profile_id": "uhd"},
        ]))
        .await;
    let task = |n: usize| json!({"task_id": added[n]["task_ids"][0]});
    lib.call("task_cancel", task(1)).await;

    lib.engine.run_tasks().await;

    assert_eq!(lib.states().await, ["done", "canceled"], "ran");
    assert_eq!(
        lib.profile_of(&a).await,
        "hd",
        "ran: the canceled one did not"
    );
    let refused = lib.try_call("task_cancel", task(0)).await.unwrap_err();
    assert!(refused.message.contains("done"), "cancel: {refused:?}");
    let mut both = task(0);
    both["all"] = json!(true);
    for input in [json!({}), both] {
        let refused = lib.try_call("task_cancel", input).await.unwrap_err();
        assert_eq!(refused.kind, ErrorKind::InvalidInput, "one of the two");
    }

    let now = common::now();
    lib.engine.prune_tasks(now + 29 * common::DAY).await;
    assert_eq!(lib.tasks().await.len(), 2, "29 days on");
    lib.engine.prune_tasks(now + 31 * common::DAY).await;
    assert_eq!(lib.tasks().await, [], "31 days on");
}

/// The five files of `Fives (2019)`'s folder, in the order a move takes them.
const FIVES: [&str; 5] = [
    "Fives (2019)/1 cover.jpg",
    "Fives (2019)/2 fanart.jpg",
    "Fives (2019)/3 Fives (2019).mkv",
    "Fives (2019)/4 Fives (2019).en.srt",
    "Fives (2019)/5 Fives (2019).nfo",
];

impl Lib {
    /// A held film in `films` whose folder holds [`FIVES`], each holding its own name. The
    /// store records each as a piece of the film.
    async fn fives(&self) -> TitleId {
        self.fives_recording(&FIVES).await
    }

    /// [`Self::fives`], the store recording only `recorded`.
    async fn fives_recording(&self, recorded: &[&str]) -> TitleId {
        let (want, part) = self
            .matched_film("Fives", 2019, "hd", PartState::Available, None)
            .await;
        for file in FIVES {
            self.write(&format!("films/{file}"), file.as_bytes());
        }
        for file in recorded {
            self.hold(&part, (*file).to_owned()).await;
        }
        want.title.id
    }

    /// Which of [`FIVES`] are whole in `media_path`, by number from 1.
    fn whole_in(&self, media_path: &str) -> Vec<usize> {
        (FIVES.iter().enumerate())
            .filter(|(_, file)| {
                std::fs::read(self.path(format!("{media_path}/{file}")))
                    .is_ok_and(|bytes| bytes == file.as_bytes())
            })
            .map(|(n, _)| n + 1)
            .collect()
    }

    /// The Media path `title_list` lists the Title under.
    async fn listed_under(&self, title: &TitleId) -> String {
        let listed = self.call("title_list", json!({})).await;
        let item = (listed["items"].as_array().unwrap().iter())
            .find(|item| item["title"]["id"] == json!(title))
            .unwrap();
        item["media_path_id"].as_str().unwrap().to_owned()
    }

    /// Where `title_read` has the Title's files: `media_path:path`, by path.
    async fn files_of(&self, title: &TitleId) -> Vec<String> {
        let got = self.call("title_read", json!({"title_id": title})).await;
        let mut files: Vec<(String, String)> = (got["media_files"].as_array().unwrap().iter())
            .map(|file| {
                let text = |key: &str| file[key].as_str().unwrap().to_owned();
                (text("path"), text("media_path_id"))
            })
            .collect();
        files.sort();
        files
            .into_iter()
            .map(|(path, media_path)| format!("{media_path}:{path}"))
            .collect()
    }

    async fn move_to_archive(&self, title: &TitleId) -> Vec<Value> {
        let added = self
            .add(json!([{"kind": "file.move", "title_id": title, "media_path_id": "archive"}]))
            .await;
        added[0]["task_ids"].as_array().unwrap().clone()
    }

    /// Each queued Task's file, in the order queued.
    async fn queued_files(&self) -> Vec<String> {
        let listed = self.call("task_list", json!({})).await;
        (common::queue_order(&listed).iter())
            .map(|task| task["file"].as_str().unwrap_or_default().to_owned())
            .collect()
    }
}

/// A move of a Title with five files queues five Tasks, one per file, run in the order of
/// the plan's files. A restart during the third file's copy leaves that file whole in its old
/// place with no partial copy, the first two in their new place and the last two in their old.
/// After the start the rest of the queue runs, no Task twice.
#[tokio::test]
async fn a_restart_during_the_third_files_copy_leaves_it_whole_and_the_queue_finishes() {
    let across = Arc::new(Across {
        stall: Some(3),
        ..Across::default()
    });
    let mut lib = lib(across.clone());
    let (a, c) = (lib.film("Amber Field").await, lib.film("Cedar Point").await);
    let title = lib.fives().await;
    lib.logged();
    let added = lib
        .add(json!([
            {"kind": "title.set_profile", "title_id": a.id, "profile_id": "uhd"},
            {"kind": "file.move", "title_id": title, "media_path_id": "archive"},
            {"kind": "title.remove", "title_id": c.id, "deletes_files": true},
        ]))
        .await;
    assert_eq!(added[1]["task_ids"].as_array().unwrap().len(), 5, "queued");
    assert_eq!(lib.queued_files().await[1..6], FIVES, "queued");
    let engine = lib.engine.clone();
    let running = tokio::spawn(async move { engine.run_tasks().await });
    across.stalled.notified().await;
    running.abort();

    let names: Vec<&str> = FIVES.iter().map(|file| &file[13..]).collect();
    assert_eq!(copied(&across), names[..3], "before the restart");
    let after = lib.restart().await;
    assert_eq!(lib.whole_in("films"), [3, 4, 5], "restarted");
    assert_eq!(lib.whole_in("archive"), [1, 2], "restarted");
    assert_eq!(
        lib.archive(),
        ["Fives (2019)"],
        "restarted: the partial copy's folder is gone"
    );
    assert_eq!(lib.listed_under(&title).await, "films", "restarted");

    lib.engine.run_tasks().await;
    assert_eq!(copied(&after), names[2..], "finished: only what was left");
    assert_eq!(lib.states().await, ["done"; 7], "finished");
    assert_eq!(lib.whole_in("archive"), [1, 2, 3, 4, 5], "finished");
    assert!(!lib.path("films/Fives (2019)").exists(), "finished");
    assert_eq!(lib.listed_under(&title).await, "archive", "finished");
    assert_eq!(lib.profile_of(&a).await, "uhd", "finished");
    let logged = lib.logged();
    for name in ["title.profile_updated", "title.moved", "title.removed"] {
        let times = logged.iter().filter(|logged| *logged == name).count();
        assert_eq!(times, 1, "finished: {name}: {logged:?}");
    }
}

/// Of [`FIVES`] only the film is a file of the Title's in the store; the rest ride
/// along. Its Task goes last, so with it canceled the other four move and the Title is still
/// listed under `films`.
#[tokio::test]
async fn a_titles_recorded_file_moves_last_so_it_is_listed_where_it_was_until_then() {
    let lib = lib(Arc::new(Across::default()));
    let title = lib.fives_recording(&[FIVES[2]]).await;

    let task_ids = lib.move_to_archive(&title).await;
    assert_eq!(
        lib.queued_files().await,
        [FIVES[0], FIVES[1], FIVES[3], FIVES[4], FIVES[2]]
    );
    lib.call("task_cancel", json!({"task_id": task_ids[4]}))
        .await;
    lib.engine.run_tasks().await;

    assert_eq!(lib.whole_in("archive"), [1, 2, 4, 5]);
    assert_eq!(lib.whole_in("films"), [3]);
    assert_eq!(lib.listed_under(&title).await, "films");
}

/// A move queued while Active and run after a restart in Shadow moves nothing: each
/// file's Task fails and every file stays whole where it was.
#[tokio::test]
async fn a_move_queued_before_a_restart_in_shadow_moves_nothing() {
    let mut lib = lib(Arc::new(Across::default()));
    let title = lib.fives().await;
    lib.move_to_archive(&title).await;

    lib.rig.world.mode = Mode::Shadow;
    lib.restart().await;
    lib.engine.run_tasks().await;

    assert_eq!(lib.states().await, ["failed"; 5]);
    assert_eq!(lib.whole_in("films"), [1, 2, 3, 4, 5]);
    assert_eq!(lib.whole_in("archive"), Vec::<usize>::new());
}

/// The third file's Task fails, here on a file already at its destination. The other
/// files go on; the third is whole in its old place, the stranger's file is untouched, and
/// the Title is still listed under its old Media path while each file reads where it is. The
/// Organizer counts four done of five, failed, with why. Queued again once the stranger's file
/// is gone, the move is one Task, and it lands the Title.
#[tokio::test]
async fn a_file_that_cannot_move_stays_whole_and_the_move_queued_again_lands_the_title() {
    let mut lib = lib(Arc::new(Across::default()));
    let title = lib.fives().await;
    lib.move_to_archive(&title).await;
    let stranger = format!("archive/{}", FIVES[2]);
    lib.write(&stranger, b"a stranger's file");
    lib.engine.run_tasks().await;

    let tasks = lib.tasks().await;
    assert_eq!(
        lib.states().await,
        ["done", "done", "failed", "done", "done"],
        "third failed"
    );
    assert!(tasks[2].2.contains("taken"), "third failed: {tasks:?}");
    assert_eq!(lib.whole_in("archive"), [1, 2, 4, 5], "third failed");
    assert_eq!(lib.whole_in("films"), [3], "third failed");
    assert_eq!(
        read(&lib.path(&stranger)),
        b"a stranger's file",
        "third failed"
    );
    assert_eq!(lib.listed_under(&title).await, "films", "third failed");
    let at = |n: usize| if n == 2 { "films" } else { "archive" };
    let expected: Vec<String> = (FIVES.iter().enumerate())
        .map(|(n, file)| format!("{}:{file}", at(n)))
        .collect();
    assert_eq!(lib.files_of(&title).await, expected, "third failed");

    let listed = lib
        .call("task_list", json!({"limit": 1, "titles": true}))
        .await;
    let counts = &listed["titles"][0];
    assert_eq!(counts["title_id"], json!(title), "counts");
    assert_eq!(
        (&counts["tasks"], &counts["done"], &counts["failed"]),
        (&json!(5), &json!(4), &json!(1)),
        "counts"
    );
    assert!(
        counts["reason"].as_str().unwrap().contains("taken"),
        "counts: {listed}"
    );
    let plain = lib.call("task_list", json!({"limit": 1})).await;
    assert_eq!(plain["titles"], json!([]), "counts not asked for");

    std::fs::remove_file(lib.path(&stranger)).unwrap();
    lib.logged();
    assert_eq!(lib.move_to_archive(&title).await.len(), 1, "queued again");
    lib.engine.run_tasks().await;

    assert_eq!(lib.states().await, ["done"], "again: a run of its own");
    assert_eq!(lib.whole_in("archive"), [1, 2, 3, 4, 5], "again");
    assert!(!lib.path("films/Fives (2019)").exists(), "again");
    assert_eq!(lib.listed_under(&title).await, "archive", "again");
    let expected: Vec<String> = FIVES.iter().map(|file| format!("archive:{file}")).collect();
    assert_eq!(lib.files_of(&title).await, expected, "again");
    assert_eq!(lib.logged(), ["title.moved"], "again");
}

/// A run of 600 Tasks (a move of 600 files) lists in pages of at most 500.
#[tokio::test]
async fn the_task_list_pages_past_500() {
    let lib = lib(Arc::new(FilePlacer));
    let film = lib.film("Many parts").await;
    for n in 0..599 {
        lib.write(&format!("films/{}/extra {n:03}.txt", film.folder), b"x");
    }
    assert_eq!(lib.move_to_archive(&film.id).await.len(), 600);

    let first = lib.call("task_list", json!({"limit": 500})).await;
    assert_eq!(first["items"].as_array().unwrap().len(), 500);
    assert_eq!(
        (&first["total"], &first["queued"]),
        (&json!(600), &json!(600))
    );
    let next = &first["next_offset"];
    let second = lib
        .call("task_list", json!({"offset": next, "limit": 500}))
        .await;
    let items = second["items"].as_array().unwrap();
    assert_eq!(items.len(), 100);
    assert_ne!(items[0]["id"], first["items"][0]["id"]);
    assert_eq!(second["next_offset"], json!(null));
}

/// A copy that writes four bytes and then hangs, as on a stuck mount.
#[derive(Default)]
struct Stuck {
    started: tokio::sync::Notify,
}

impl Placer for Stuck {
    fn place_file(
        &self,
        _: SourcePath,
        destination: DestinationPath,
        job: &JobId,
        _: &[PlacementMethod],
        _: Option<Retire>,
    ) -> BoxFuture<'_, Result<Placed, OperationError>> {
        let writing = destination.placing_path(job).unwrap();
        async move {
            std::fs::create_dir_all(writing.parent().unwrap()).unwrap();
            std::fs::write(&writing, b"half").unwrap();
            self.started.notify_one();
            futures::future::pending().await
        }
        .boxed()
    }

    fn probe(&self, dir: PathBuf) -> BoxFuture<'_, Result<StorageProbe, OperationError>> {
        FilePlacer.probe(dir)
    }

    fn renames_between(&self, _: &Path, _: &Path) -> std::io::Result<bool> {
        Ok(false)
    }
}

/// A move whose copy moves no byte for 10 minutes quits on its own: its Task fails
/// with its reason, the next start removes the half-written copy and the film is whole where it was. Another
/// Title's Profile change runs beside it.
#[tokio::test(start_paused = true)]
async fn a_move_whose_copy_moves_no_byte_for_10_minutes_fails_and_then_the_next_runs() {
    let stuck = Arc::new(Stuck::default());
    let lib = lib(stuck.clone());
    let (a, b) = (lib.film("Amber Field").await, lib.film("Birch Lane").await);
    lib.add(json!([
        {"kind": "file.move", "title_id": a.id, "media_path_id": "archive"},
        {"kind": "title.set_profile", "title_id": b.id, "profile_id": "uhd"},
    ]))
    .await;
    let start = tokio::time::Instant::now();
    let engine = lib.engine.clone();
    let mut worker = tokio::spawn(async move { engine.run_tasks().await });
    stuck.started.notified().await;
    assert!(!lib.archive().is_empty(), "the half-written copy");

    tokio::time::sleep_until(start + Duration::from_secs(10 * 60 + 30)).await;
    assert_eq!(lib.states().await, ["running", "done"]);

    let ended = tokio::time::timeout(Duration::from_secs(60 * 60), &mut worker).await;
    let tasks = lib.tasks().await;
    worker.abort();
    assert!(ended.is_ok(), "{tasks:?}");
    assert_eq!(
        tasks,
        [
            (
                "file.move".to_owned(),
                "failed".to_owned(),
                "the copy moved no bytes for 10 mins".to_owned()
            ),
            (
                "title.set_profile".to_owned(),
                "done".to_owned(),
                String::new()
            ),
        ]
    );
    // Nothing is asked of a disk that does not answer: the next start removes it.
    lib.engine.remove_placing_leftovers(None).await;
    let left = lib.path(format!("archive/{}", a.folder));
    assert_eq!(std::fs::read_dir(left).map_or(0, Iterator::count), 0);
    assert_eq!(
        read(&lib.path(format!("films/{0}/{0}.mkv", a.folder))),
        b"Amber Field"
    );
}

/// `task_add` takes only a kind with a handler. A
/// file with a queued or running Task gets no second one: not from a second move in the same
/// list, nor from a later list. Once it ended, a move of it queues again.
#[tokio::test]
async fn task_add_takes_no_unknown_kind_and_no_second_move_of_a_waiting_file() {
    let lib = lib(Arc::new(FilePlacer));
    let film = lib.film("Birch Lane").await;
    let unknown =
        json!({"changes": [{"kind": "file", "title_id": film.id, "media_path_id": "archive"}]});
    assert!(
        lib.try_call("task_add", unknown).await.is_err(),
        "no handler"
    );
    assert_eq!(lib.tasks().await, [], "no handler");

    let to = |media_path: &str| json!({"kind": "file.move", "title_id": film.id, "media_path_id": media_path});
    let added = lib.add(json!([to("archive"), to("archive")])).await;
    assert_eq!(
        added[0]["task_ids"].as_array().unwrap().len(),
        1,
        "same list: {added:?}"
    );
    assert_eq!(
        (&added[1]["task_ids"], &added[1]["refused"]),
        (&json!([]), &json!("queued already")),
        "same list: {added:?}"
    );
    let again = lib.add(json!([to("archive")])).await;
    assert!(again[0]["refused"].is_string(), "later list: {again:?}");
    assert_eq!(lib.tasks().await.len(), 1, "later list");

    lib.engine.run_tasks().await;
    let back = lib.add(json!([to("films")])).await;
    assert_eq!(
        back[0]["task_ids"].as_array().unwrap().len(),
        1,
        "once it ended: {back:?}"
    );
}
