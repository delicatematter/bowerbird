//! BEHAVIORS.md 8.50 to 8.53: what Tidy rules list, and what they and Make room delete. Every file
//! is one the test wrote in its own Library.
#![allow(
    clippy::unwrap_used,
    clippy::disallowed_methods,
    reason = "tests over files they wrote"
)]

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use bowerbird_core::fake::{FakeFeed, FakePlacer};
use bowerbird_core::id::{JobId, TidyRuleId, TitleId};
use bowerbird_core::plugin::{
    DestinationPath, Placed, PlacedAs, PlacementMethod, Placer, Retire, SourcePath, StorageProbe,
};
use bowerbird_core::{
    Kind, Mode, OperationError, PartState, Release, TagOrigin, TidyRule, WarningKind, date,
};
use bowerbird_engine::{Tidy, TidySettings};
use bowerbird_wants::{tag, want};
use futures::future::BoxFuture;
use serde_json::{Value, json};

use crate::common::{self, Rig, World, release_from};

const DAY: i64 = 86_400;
const GB: u64 = 1_000_000_000;

/// Every folder on one disk with `free` bytes.
struct OneDisk {
    free: AtomicU64,
    files: Arc<FakePlacer>,
}

impl Placer for OneDisk {
    fn place(
        &self,
        source: SourcePath,
        destination: DestinationPath,
        job: &JobId,
        methods: &[PlacementMethod],
        retire: Option<Retire>,
    ) -> BoxFuture<'_, Result<Placed, OperationError>> {
        self.files.place(source, destination, job, methods, retire)
    }

    fn probe(&self, dir: PathBuf) -> BoxFuture<'_, Result<StorageProbe, OperationError>> {
        self.files.probe(dir)
    }

    fn check_copy(
        &self,
        _: PathBuf,
        _: PathBuf,
    ) -> BoxFuture<'_, Result<PlacedAs, OperationError>> {
        Box::pin(std::future::ready(Ok(PlacedAs::HardLink)))
    }

    fn shares_room(&self, _: &Path, _: &Path) -> bool {
        true
    }

    fn free_bytes(&self, _: &Path) -> Option<u64> {
        Some(self.free.load(Ordering::SeqCst))
    }
}

type Rules = Arc<Mutex<std::collections::BTreeMap<TidyRuleId, TidyRule>>>;

struct Shelves {
    rig: Rig,
    rules: Rules,
    settings: Arc<Mutex<TidySettings>>,
    disk: Arc<OneDisk>,
}

/// A rule of `delete` for films of the year 2000 or later, as a save reads it.
fn rule(delete: &str) -> Value {
    json!({
        "name": "Later films",
        "conditions": [
            {"fact": "kind", "test": "is", "values": ["film"]},
            {"fact": "year", "test": "from", "values": ["2000"]},
        ],
        "delete": delete,
    })
}

fn shelves(mode: Mode) -> Shelves {
    let mut world = World::new();
    world.mode = mode;
    // Tidy deletes files whatever a removal does with them.
    world.storage.delete_files_of_removed_titles = false;
    let (rules, settings) = (Rules::default(), Arc::<Mutex<TidySettings>>::default());
    let disk = Arc::new(OneDisk {
        free: AtomicU64::new(0),
        files: world.placer.clone(),
    });
    let wanted = Release {
        bytes: Some(100 * GB),
        ..release_from("tracker", "Dune.2021.1080p.WEB-DL-GROUP")
    };
    let rig = Rig::with(world, common::hd(), |plugins| {
        let tracker = FakeFeed::finding(vec![wanted]);
        plugins.indexers = common::indexers(vec![("tracker", tracker)]);
        plugins.placer = disk.clone();
        let (rules, settings) = (rules.clone(), settings.clone());
        plugins.tidy = Tidy {
            rules: Arc::new(move || rules.lock().unwrap().clone()),
            limit: Arc::new(move || settings.lock().unwrap().limit()),
        };
    });
    Shelves {
        rig,
        rules,
        settings,
        disk,
    }
}

impl Shelves {
    fn save(&self, id: &str, rule: Value) {
        let rule = serde_json::from_value(rule).unwrap();
        self.rules.lock().unwrap().insert(TidyRuleId::new(id), rule);
    }

    fn limit(&self, limit: Value) {
        *self.settings.lock().unwrap() = serde_json::from_value(limit).unwrap();
    }

    /// A film with one file of `gb`, there for `days`.
    async fn film(&self, name: &str, year: u16, gb: u64, days: i64) -> TitleId {
        let (want, part_id) = (self
            .rig
            .matched_film(name, year, "hd", PartState::Available, None))
        .await;
        let path = format!("{name} ({year})/{name}.mkv");
        let arrived = date::timestamp(date::now_seconds() - days * DAY);
        let title_id = want.title.id.clone();
        (self.rig.store)
            .call(move |c| {
                let file = common::hold(c, &part_id, "films", &path, gb * GB, "{}")?;
                c.execute(
                    "UPDATE media_file SET body = json_set(body, '$.arrived_at', ?2) WHERE id = ?1",
                    (&file, arrived),
                )?;
                want::fulfill(c, &want.title.id)?;
                Ok(())
            })
            .await
            .unwrap();
        title_id
    }

    fn file(&self, name: &str, year: u16) -> PathBuf {
        self.rig.path(format!("films/{name} ({year})/{name}.mkv"))
    }

    /// Every listed Title was listed `days` earlier.
    async fn wait(&self, days: i64) {
        (self.rig.store)
            .call(move |c| {
                c.execute("UPDATE tidy_listed SET since = since - ?1", [days * DAY])?;
                Ok(())
            })
            .await
            .unwrap();
    }

    /// One pass, and the deletions it queued.
    async fn pass(&self) {
        self.rig.engine.tidy().await.unwrap();
        self.rig.engine.run_tasks().await;
    }

    async fn got(&self) -> Value {
        self.rig.call("tidy_get", json!({})).await
    }

    /// The Titles `rule` lists, by name.
    async fn listed(&self, rule: &str) -> BTreeSet<String> {
        let got = self.got().await;
        let rules = got["rules"].as_array().unwrap();
        let list = rules.iter().find(|list| list["rule_id"] == rule).unwrap();
        names(&list["titles"])
    }

    /// The names on the Warning.
    async fn warned(&self) -> BTreeSet<String> {
        let open = self.rig.open_warnings(WarningKind::TitlesToDelete).await;
        let titles = open.into_iter().flat_map(|warning| warning.titles);
        titles.map(|title| title.name).collect()
    }

    async fn failed_tasks(&self) -> i64 {
        let sql = "SELECT count(*) FROM task WHERE json_extract(body, '$.state') = 'failed'";
        self.rig.count(sql).await
    }

    async fn keep(&self, title_id: &TitleId) {
        let title_id = title_id.clone();
        (self.rig.store)
            .call(move |c| {
                let keep = bowerbird_core::Tag::new("keep").unwrap();
                tag::set(c, &title_id, &keep, TagOrigin::Added).map(|_| ())
            })
            .await
            .unwrap();
    }
}

fn names(titles: &Value) -> BTreeSet<String> {
    let titles = titles.as_array().unwrap().iter();
    titles
        .map(|title| title["name"].as_str().unwrap().to_owned())
        .collect()
}

fn set(names: &[&str]) -> BTreeSet<String> {
    names.iter().map(|&name| name.to_owned()).collect()
}

/// 8.50: a pass lists what a rule matches and deletes none of it; the Warning names it. A Title kept,
/// or no longer matched, leaves, and one edited rule starts its wait again.
#[tokio::test]
async fn a_rule_that_asks_lists_its_titles_and_deletes_nothing() {
    let shelves = shelves(Mode::Active);
    for (name, year) in [("Arrival", 2016), ("Sicario", 2015), ("Heat", 1995)] {
        shelves.film(name, year, 10, 400).await;
    }
    shelves.save("later", rule("asks_first"));
    assert_eq!(shelves.listed("later").await, set(&[]), "before a pass");
    assert_eq!(shelves.got().await["rules"][0]["matches"], 2);
    shelves.pass().await;
    shelves.wait(400).await;
    shelves.pass().await;
    assert_eq!(shelves.listed("later").await, set(&["Arrival", "Sicario"]));
    assert_eq!(shelves.warned().await, set(&["Arrival", "Sicario"]));
    for (name, year) in [("Arrival", 2016), ("Sicario", 2015), ("Heat", 1995)] {
        assert!(shelves.file(name, year).exists(), "{name}");
    }

    let since = async || shelves.got().await["rules"][0]["titles"][0]["since"].clone();
    let before = since().await;
    let mut renamed = rule("asks_first");
    renamed["name"] = json!("Another name");
    shelves.save("later", renamed);
    shelves.pass().await;
    assert_eq!(since().await, before, "a name changes nothing it does");
    let mut edited = rule("asks_first");
    edited["conditions"][1]["values"] = json!(["2016"]);
    shelves.save("later", edited);
    assert_eq!(
        shelves.listed("later").await,
        set(&[]),
        "until the next pass"
    );
    shelves.pass().await;
    assert_eq!(shelves.listed("later").await, set(&["Arrival"]));
    assert_ne!(since().await, before, "it waits from the edit");
    assert_eq!(shelves.warned().await, set(&["Arrival"]));

    let kept = shelves.got().await["rules"][0]["titles"][0]["title_id"].clone();
    shelves.keep(&serde_json::from_value(kept).unwrap()).await;
    assert_eq!(shelves.listed("later").await, set(&[]), "kept");
    shelves.pass().await;
    assert_eq!(shelves.warned().await, set(&[]), "no Warning is left");
}

/// 8.51: a rule deletes by itself once its Titles are listed for its days, the one limit counting
/// every rule's; a Title larger than the limit waits for a person.
#[tokio::test]
async fn rules_delete_by_themselves_within_one_limit() {
    let shelves = shelves(Mode::Active);
    for (name, gb) in [("Arrival", 40), ("Sicario", 30), ("Enemy", 60)] {
        shelves.film(name, 2015, gb, 400).await;
    }
    shelves.film("Heat", 1995, 30, 400).await;
    let mut older = rule("by_itself");
    older["conditions"][1] = json!({"fact": "year", "test": "to", "values": ["1999"]});
    older["name"] = json!("Older films");
    shelves.save("later", rule("by_itself"));
    shelves.save("older", older);
    shelves.pass().await;
    shelves.wait(6).await;
    shelves.pass().await;
    assert!(shelves.file("Arrival", 2015).exists(), "six days");
    assert_eq!(
        shelves.warned().await,
        set(&["Enemy"]),
        "larger than the limit"
    );

    shelves.wait(1).await;
    shelves.pass().await;
    let left = |name: &str, year| shelves.file(name, year).exists();
    assert!(!left("Arrival", 2015), "the largest first");
    assert!(left("Sicario", 2015) && left("Heat", 1995) && left("Enemy", 2015));
    assert_eq!(shelves.failed_tasks().await, 0);
    let by = "SELECT count(*) FROM event WHERE name = 'title_removed'
         AND json_extract(payload, '$.rule') = 'Later films'
         AND json_extract(payload, '$.files_deleted')";
    assert_eq!(shelves.rig.count(by).await, 1, "Activity names the rule");
    shelves.pass().await;
    assert!(
        left("Sicario", 2015) && left("Heat", 1995),
        "the limit is reached for both rules"
    );

    (shelves.rig.store)
        .call(|c| Ok(c.execute("UPDATE tidy_deleted SET at = at - 604800", [])?))
        .await
        .unwrap();
    shelves.limit(json!({"limit_size": "500GB", "limit_titles": 1}));
    shelves.pass().await;
    let gone = [("Sicario", 2015), ("Heat", 1995), ("Enemy", 2015)];
    let gone = gone
        .iter()
        .filter(|(name, year)| !left(name, *year))
        .count();
    assert_eq!(gone, 1, "one Title a week");

    shelves.limit(json!({"limit_size": null, "limit_titles": null}));
    shelves.pass().await;
    let on_disk = [
        left("Sicario", 2015),
        left("Heat", 1995),
        left("Enemy", 2015),
    ];
    assert_eq!(
        on_disk.iter().filter(|left| **left).count(),
        2,
        "no limit, no deletion"
    );
}

/// 8.51: all of a Title goes or nothing of it, and nothing whose space stays taken, whose disk is not
/// there. Everything is asked again when a queued deletion runs.
#[tokio::test]
async fn a_rule_deletes_nothing_it_should_not() {
    for case in [
        "linked",
        "shared",
        "not loaded",
        "shadow",
        "seeding",
        "kept once queued",
        "rule changed once queued",
        "linked once queued",
        "limit used up once queued",
        "listed anew once queued",
    ] {
        let mode = if case == "shadow" {
            Mode::Shadow
        } else {
            Mode::Active
        };
        let shelves = shelves(mode);
        let arrival = shelves.film("Arrival", 2016, 10, 400).await;
        let file = shelves.file("Arrival", 2016);
        shelves.save("later", rule("by_itself"));
        shelves.pass().await;
        shelves.wait(8).await;
        let mut kept_at = file.clone();
        match case {
            "linked" => std::fs::hard_link(&file, shelves.rig.path("other name.mkv")).unwrap(),
            "shared" => {
                let (_, part_id) =
                    (shelves
                        .rig
                        .matched_film("Heat", 1995, "hd", PartState::Available, None))
                    .await;
                (shelves.rig.store)
                    .call(move |c| {
                        let path = "Arrival (2016)/Arrival.mkv";
                        common::hold(c, &part_id, "films", path, 10 * GB, "{}").map(|_| ())
                    })
                    .await
                    .unwrap();
            }
            "not loaded" => {
                std::fs::rename(shelves.rig.path("films"), shelves.rig.path("away")).unwrap();
                kept_at = shelves.rig.path("away/Arrival (2016)/Arrival.mkv");
            }
            "seeding" => {
                let title_id = arrival.clone();
                (shelves.rig.store)
                    .call(move |c| {
                        c.execute(
                            "INSERT INTO job (id, title_id, body) VALUES (?1, ?2, ?3)",
                            (
                                JobId::generate(),
                                &title_id,
                                r#"{"state": "succeeded", "seeding_since": 1}"#,
                            ),
                        )?;
                        Ok(())
                    })
                    .await
                    .unwrap();
            }
            _ => {}
        }
        if case.ends_with("once queued") {
            shelves.rig.engine.tidy().await.unwrap();
            match case {
                "kept once queued" => shelves.keep(&arrival).await,
                "rule changed once queued" => shelves.save("later", rule("asks_first")),
                "linked once queued" => {
                    std::fs::hard_link(&file, shelves.rig.path("other name.mkv")).unwrap();
                }
                "limit used up once queued" => {
                    let used = "INSERT INTO tidy_deleted (title_id, rule_id, at, bytes)
                         VALUES ('title_other', 'later', unixepoch(), 45000000000)";
                    (shelves.rig.store)
                        .call(move |c| Ok(c.execute(used, [])?))
                        .await
                        .unwrap();
                }
                _ => shelves.wait(-8).await,
            }
            shelves.rig.engine.run_tasks().await;
            assert_eq!(shelves.failed_tasks().await, 1, "{case}: it was queued");
        } else {
            shelves.pass().await;
        }
        assert!(kept_at.exists(), "{case}");
        let removed = "SELECT count(*) FROM event WHERE name = 'title_removed'";
        assert_eq!(shelves.rig.count(removed).await, 0, "{case}");
        assert_eq!(
            (shelves.rig)
                .count("SELECT count(*) FROM tidy_deleted WHERE title_id <> 'title_other'")
                .await,
            0,
            "{case}"
        );
    }
}

/// 8.52: a download of a Title with no file has its room made by the rules that delete when space
/// runs low: only as much as it needs, and with no Warning.
#[tokio::test]
async fn a_download_with_no_room_gets_only_what_it_needs() {
    let shelves = shelves(Mode::Active);
    // Size times months: Sicario, Arrival, then Enemy.
    for (name, gb, months) in [("Arrival", 40, 20), ("Sicario", 45, 20), ("Enemy", 30, 3)] {
        shelves.film(name, 2015, gb, months * 30).await;
    }
    shelves.film("Heat", 1995, 90, 900).await;
    shelves.save("low", rule("when_space_runs_low"));
    shelves.limit(json!({"limit_size": "90GB"}));
    shelves.pass().await;
    shelves.wait(8).await;
    shelves.pass().await;
    assert!(shelves.file("Sicario", 2015).exists(), "space is not low");

    shelves.disk.free.store(130 * GB, Ordering::SeqCst);
    let rig = &shelves.rig;
    let (want, _) = rig
        .matched_film("Dune", 2021, "hd", PartState::Missing, None)
        .await;
    rig.engine.search(want.id).await.unwrap();
    // It needs 200 GB, counted as a copy: 70 more.
    rig.tick().await;
    let full = async || rig.open_warnings(WarningKind::MediaPathFull).await.len();
    assert_eq!(full().await, 0, "room is being made");
    rig.engine.follow_room().await.unwrap();
    assert!(rig.taken().is_empty());
    rig.engine.run_tasks().await;
    let left = |name: &str, year| shelves.file(name, year).exists();
    assert!(
        !left("Sicario", 2015) && !left("Arrival", 2015),
        "the two that free enough"
    );
    assert!(left("Enemy", 2015) && left("Heat", 1995), "and no more");
    shelves.disk.free.store(215 * GB, Ordering::SeqCst);
    rig.engine.follow_room().await.unwrap();
    rig.tick().await;
    assert_eq!(rig.taken().len(), 1, "it starts");
    assert_eq!(full().await, 0);
}

/// 8.52: when the rules' Titles cannot make the room, nothing is deleted and the download waits under
/// its Warning. Room is made once: what did not help is not tried with more.
#[tokio::test]
async fn nothing_is_deleted_when_it_would_not_make_the_room() {
    let limit = json!({"limit_size": "500GB"});
    for (case, limit, listed_for, held) in [
        ("they free too little", limit.clone(), 8, false),
        (
            "the limit is reached",
            json!({"limit_size": "79GB"}),
            8,
            false,
        ),
        ("not listed long enough", limit.clone(), 6, false),
        ("a better file for a Title held", limit.clone(), 8, true),
        ("the room stayed taken", limit, 8, false),
    ] {
        let shelves = shelves(Mode::Active);
        shelves.film("Arrival", 2015, 50, 600).await;
        shelves.film("Sicario", 2015, 30, 600).await;
        shelves.save("low", rule("when_space_runs_low"));
        shelves.limit(limit);
        shelves.pass().await;
        shelves.wait(listed_for).await;
        let free = if case == "they free too little" {
            110
        } else {
            125
        };
        shelves.disk.free.store(free * GB, Ordering::SeqCst);
        let rig = &shelves.rig;
        let (want, part_id) = rig
            .matched_film("Dune", 2021, "hd", PartState::Missing, None)
            .await;
        if held {
            (rig.store)
                .call(move |c| {
                    let quality = r#"{"resolution": "480p", "source": "dvd"}"#;
                    common::hold(c, &part_id, "films", "Dune (2021)/a.mkv", GB, quality)?;
                    want::set_part_state(c, &part_id, PartState::Missing)
                })
                .await
                .unwrap();
        }
        rig.engine.search(want.id).await.unwrap();
        rig.tick().await;
        rig.engine.run_tasks().await;
        let gone = [("Arrival", 2015), ("Sicario", 2015)]
            .iter()
            .filter(|(name, year)| !shelves.file(name, *year).exists())
            .count();
        if case == "the room stayed taken" {
            assert_eq!(gone, 2, "{case}");
            shelves.film("Enemy", 2015, 200, 600).await;
            shelves.pass().await;
            shelves.wait(8).await;
            rig.engine.follow_room().await.unwrap();
            rig.tick().await;
            shelves.pass().await;
            assert!(shelves.file("Enemy", 2015).exists(), "{case}");
        } else {
            assert_eq!(gone, 0, "{case}");
        }
        let full = rig.open_warnings(WarningKind::MediaPathFull).await;
        assert_eq!(full.len(), 1, "{case}: it waits and says so");
        assert!(rig.taken().is_empty(), "{case}");
    }
}

/// 8.53: Make room answers what to delete first with no rule saved, and says why the rest is not in it.
#[tokio::test]
async fn make_room_ranks_by_size_and_time_and_leaves_out_what_is_in_use() {
    let shelves = shelves(Mode::Active);
    let mut ids = Vec::new();
    for (name, gb, months) in [
        ("Arrival", 40, 20),
        ("Sicario", 45, 20),
        ("Enemy", 30, 3),
        ("Prisoners", 80, 20),
        ("Blade", 70, 0),
        ("Oslo", 60, 20),
    ] {
        ids.push(shelves.film(name, 2015, gb, months * 30).await);
    }
    shelves.keep(&ids[3]).await;
    let played = json!({"at": date::timestamp(date::now_seconds() - 9 * DAY), "begun": true});
    let oslo = ids[5].clone();
    (shelves.rig.store)
        .call(move |c| {
            c.execute(
                "INSERT INTO on_player (title_id, body) VALUES (?1, ?2)",
                (&oslo, played.to_string()),
            )?;
            Ok(())
        })
        .await
        .unwrap();
    let asked = json!({"media_path_id": "films", "bytes": 70 * GB});
    let got = shelves.rig.call("tidy_get", asked).await;
    let ranked: Vec<(&str, bool)> = (got["room"]["titles"].as_array().unwrap().iter())
        .map(|one| (one["name"].as_str().unwrap(), one["recommended"] == true))
        .collect();
    assert_eq!(
        ranked,
        [("Sicario", true), ("Arrival", true), ("Enemy", false)]
    );
    let left_out: Vec<(&str, &str)> = (got["room"]["left_out"].as_array().unwrap().iter())
        .map(|one| {
            (
                one["name"].as_str().unwrap(),
                one["reason"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        left_out,
        [("Prisoners", "keep"), ("Blade", "new"), ("Oslo", "played")]
    );
}

/// A rule not saved yet is answered with what it would list, and one that would list everything is
/// refused. At a person's word a Title goes with its files, whatever a removal keeps.
#[tokio::test]
async fn a_draft_rule_is_previewed_and_a_person_deletes_at_once() {
    let shelves = shelves(Mode::Active);
    let arrival = shelves.film("Arrival", 2016, 40, 1).await;
    shelves.film("Sicario", 2015, 45, 1).await;
    let got = shelves
        .rig
        .call("tidy_get", json!({"rule": rule("asks_first")}))
        .await;
    let names = json!(["Sicario", "Arrival"]);
    assert_eq!(
        got["matches"],
        json!({"titles": 2, "bytes": 85 * GB, "names": names})
    );
    let all = json!({"rule": {"name": "All", "conditions": []}});
    assert!(shelves.rig.try_call("tidy_get", all).await.is_err());

    let changes = json!({"changes": [{"kind": "title.tidy", "title_id": arrival}]});
    let added = shelves.rig.call("task_add", changes).await;
    assert_eq!(added["items"][0]["deletes_files"], true, "{added}");
    shelves.rig.engine.run_tasks().await;
    assert!(!shelves.file("Arrival", 2016).exists());
    assert!(shelves.file("Sicario", 2015).exists());
    let title = (shelves.rig.store)
        .call(move |c| want::title(c, &arrival))
        .await
        .unwrap();
    assert!(title.removed && title.kind == Kind::Film);
}
