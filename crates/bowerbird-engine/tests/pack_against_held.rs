//! #2561, BEHAVIORS 4.5: a season pack against the held files of a season, in Shadow. It
//! is taken for what it fills or betters, keeps the files it does not better, and its
//! Comparisons name only its Job's Parts.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]
#![allow(
    clippy::disallowed_methods,
    reason = "tests lay out their own Library files"
)]

mod common;

use std::collections::BTreeMap;
use std::sync::Arc;

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::{ProfileId, UserId};
use bowerbird_core::{CallContext, Caller, Mode, Profile, Release};
use bowerbird_engine::{Engine, Plugins};
use bowerbird_rules::Profiles;
use common::{World, now};
use serde_json::{Value, json};
use tokio::sync::watch;

const MINUTE: i64 = 60;
const GB: u64 = 1_000_000_000;
type Saved = Arc<BTreeMap<ProfileId, Profile>>;

const PACK: &str = "Reed.Hollow.S01.2160p.WEB-DL.x265-GRP";

/// What an episode's file holds.
#[derive(Clone, Copy)]
enum File {
    /// 2160p HDR10+.
    Hdr,
    /// 2160p, its headers read and stating no HDR.
    Sdr,
    Missing,
}

struct Harness {
    world: World,
    tracker: Arc<FakeFeed>,
    /// Sends a saved Profile, as a Config save does.
    save: watch::Sender<Saved>,
    profiles: Profiles,
    engine: Engine,
}

impl std::ops::Deref for Harness {
    type Target = World;

    fn deref(&self) -> &World {
        &self.world
    }
}

impl Harness {
    /// Reed Hollow, six hour-long episodes under [`profile`]. Each held file is 6 GB, its
    /// headers read: off target, so it wants better. Shadow; every search finds an SDR pack
    /// on target, 54 GB.
    async fn new(prefer_hdr: bool, files: [File; 6]) -> Self {
        let world = World::new();
        let (save, read) = watch::channel(profile(prefer_hdr));
        let profiles = Profiles::new(read);
        let episodes: Vec<(u32, u32)> = (1..=6).map(|number| (1, number)).collect();
        world
            .matched_show("Reed Hollow", 2024, "hdr", &episodes, Some(60))
            .await;
        for (number, file) in (1..).zip(files) {
            let hdr = match file {
                File::Hdr => Some("hdr10_plus"),
                File::Sdr => None,
                File::Missing => continue,
            };
            let relative = format!("Reed Hollow (2024)/Season 01/Reed.Hollow.S01E0{number}.mkv");
            // On disk too, or the Guard takes the empty Media path for a drive not mounted.
            let on_disk = world.path("films").join(&relative);
            std::fs::create_dir_all(on_disk.parent().unwrap()).unwrap();
            std::fs::write(&on_disk, b"").unwrap();
            let quality = json!({"source": "web_dl", "resolution": "2160p", "hdr": hdr});
            world
                .store
                .call(move |c| {
                    let part: String = c.query_row(
                        "SELECT id FROM part WHERE json_extract(body, '$.number') = ?1",
                        [number],
                        |r| r.get(0),
                    )?;
                    c.execute(
                        "UPDATE part SET body = json_set(body, '$.state', 'available') WHERE id = ?1",
                        [&part],
                    )?;
                    let part = part.parse().unwrap();
                    let id = common::hold(c, &part, "films", &relative, 6 * GB, &quality.to_string())?;
                    c.execute(
                        "UPDATE media_file SET body = json_set(body,
                             '$.headers_read', json_object('version', '0.1.0', 'color_stated', json('true')),
                             '$.width', 3840, '$.height', 2160)
                         WHERE id = ?1",
                        [id.to_string()],
                    )?;
                    Ok(())
                })
                .await
                .unwrap();
        }
        let tracker = FakeFeed::new(true);
        tracker.find(vec![Release {
            bytes: Some(54 * GB),
            ..common::release_from("tracker", PACK)
        }]);
        let engine = shadow_engine(&world, &tracker, &profiles);
        Self {
            world,
            tracker,
            save,
            profiles,
            engine,
        }
    }

    /// A new build's first start: every waiting choice is judged again.
    fn restart(&mut self) {
        self.engine = shadow_engine(&self.world, &self.tracker, &self.profiles);
    }

    async fn run(&self, at: i64) {
        self.engine.follow(at).await;
        self.engine.pace_at(at).await;
        self.engine.tick_at(at).await.unwrap();
    }

    async fn call(&self, name: &str, input: Value) -> Value {
        let registry = self.registry_with(&self.profiles, &self.engine);
        let caller = Caller::User(UserId::generate());
        registry
            .call(CallContext { caller }, name, input)
            .await
            .unwrap()
    }

    /// Every Job, as `job_get` serves it, with its Parts as episode labels.
    async fn jobs(&self) -> Vec<(Value, Vec<String>)> {
        let ids: Vec<String> = self
            .store
            .call(|c| {
                let mut statement = c.prepare("SELECT id FROM job ORDER BY id")?;
                let rows = statement.query_map([], |r| r.get::<_, String>(0))?;
                Ok(rows.collect::<Result<Vec<_>, _>>()?)
            })
            .await
            .unwrap();
        let mut jobs = Vec::new();
        for job_id in ids {
            let job = self.call("job_get", json!({ "job_id": job_id })).await;
            let part_ids: Vec<String> =
                serde_json::from_value(job["job"]["part_ids"].clone()).unwrap();
            let labels = self
                .store
                .call(move |c| {
                    let mut labels = Vec::new();
                    for part_id in &part_ids {
                        let number: u32 = c.query_row(
                            "SELECT json_extract(body, '$.number') FROM part WHERE id = ?1",
                            [part_id],
                            |r| r.get(0),
                        )?;
                        labels.push(format!("S01E{number:02}"));
                    }
                    labels.sort();
                    Ok(labels)
                })
                .await
                .unwrap();
            jobs.push((job, labels));
        }
        jobs
    }

    /// The Job holding the pack as its choice, with its Parts.
    async fn chose_pack(&self) -> Option<(Value, Vec<String>)> {
        (self.jobs().await.into_iter())
            .find(|(job, _)| job["job"]["release_name"] == PACK && job["job"]["state"] == "running")
    }

    /// Every `release_shadowed`'s Release name.
    async fn shadowed(&self) -> Vec<String> {
        self.store
            .call(|c| {
                let mut statement = c.prepare(
                    "SELECT json_extract(payload, '$.release_name') FROM event
                     WHERE name = 'release_shadowed' ORDER BY seq",
                )?;
                let rows = statement.query_map([], |r| r.get::<_, String>(0))?;
                Ok(rows.collect::<Result<Vec<_>, _>>()?)
            })
            .await
            .unwrap()
    }
}

/// Under a Level of 2160p on target at 9 GB/h.
fn profile(prefer_hdr: bool) -> Saved {
    let profiles = json!({"hdr": {
        "levels": [{"resolution": "2160p", "min": "4GB/h", "max": "45GB/h",
                    "target": "9GB/h", "prefer_hdr": prefer_hdr}],
        "choose_after": "0s"}});
    Arc::new(serde_json::from_value(profiles).unwrap())
}

fn shadow_engine(world: &World, tracker: &Arc<FakeFeed>, profiles: &Profiles) -> Engine {
    let plugins = Plugins {
        indexers: common::indexers(vec![("tracker", tracker.clone())]),
        profiles: profiles.clone(),
        download_client: Arc::new(|| None),
        ..world.plugins()
    };
    let library = world.library_config.clone();
    world.engine_as(Mode::Shadow, world.settings(), plugins, library)
}

/// The newest `rule chain` step about the pack.
fn pack_step(job: &Value) -> Value {
    (job["steps"].as_array().unwrap().iter())
        .rfind(|step| step["step"] == "rule chain" && step["release_name"] == PACK)
        .cloned()
        .unwrap_or_else(|| panic!("no step for the pack: {job}"))
}

/// The episodes a Comparison's `parts` names: `S01E03–E05, S01E07` is four.
fn episodes(parts: &str) -> Vec<String> {
    let mut episodes = Vec::new();
    for run in parts.split(", ") {
        let (first, last) = run.split_once('–').unwrap_or((run, &run[3..]));
        let (season, from) = first.split_at(3);
        let (from, to): (u32, u32) = (from[1..].parse().unwrap(), last[1..].parse().unwrap());
        episodes.extend((from..=to).map(|number| format!("{season}E{number:02}")));
    }
    episodes
}

/// Each Job's pack step names in its Comparisons only Parts the Job holds.
async fn comparisons_within_their_jobs(h: &Harness) {
    for (job, labels) in h.jobs().await {
        let step = pack_step(&job);
        for compared in step["detail"]["compared"].as_array().into_iter().flatten() {
            let named = episodes(compared["parts"].as_str().unwrap());
            assert!(
                named.iter().all(|episode| labels.contains(episode)),
                "{named:?} outside the Job's {labels:?}: {step}"
            );
        }
    }
}

/// Every held file reads HDR10+ and nothing is missing: the SDR pack betters none, so no
/// Job chooses it.
///
/// Mutation: `PackParts::judge` taking a refused Part: the pack is chosen.
#[tokio::test(start_paused = true)]
async fn a_pack_worse_than_every_held_file_is_not_chosen() {
    let h = Harness::new(true, [File::Hdr; 6]).await;
    let start = now();
    h.run(start).await;
    h.run(start + MINUTE).await;
    assert_eq!(h.shadowed().await, Vec::<String>::new());
    let jobs = h.jobs().await;
    assert!(!jobs.is_empty(), "the held episodes are searched");
    for (job, _) in &jobs {
        let step = pack_step(job);
        assert_eq!(step["outcome"], "rejected", "{step}");
        assert_eq!(step["detail"]["compared"][0]["reason"], "hdr_loss");
    }
}

/// Under a Profile that does not prefer HDR, the pack on target is chosen over the HDR10+
/// files. The Profile is saved preferring HDR: judged again, the choice ends.
///
/// Mutation: `shadow_waits`'s `stale` always false: the choice stands.
#[tokio::test(start_paused = true)]
async fn a_pack_judged_again_worse_than_every_held_file_ends() {
    let h = Harness::new(false, [File::Hdr; 6]).await;
    let start = now();
    h.run(start).await;
    h.run(start + MINUTE).await;
    assert_eq!(h.shadowed().await, [PACK]);

    h.save.send_replace(profile(true));
    h.run(start + 10 * MINUTE).await;
    let (job, _) = (h.jobs().await.into_iter())
        .find(|(job, _)| job["job"]["release_name"] == PACK)
        .unwrap();
    assert_eq!(job["job"]["state"], "canceled", "{job}");
    let step = pack_step(&job);
    assert_eq!(step["outcome"], "rejected", "{step}");
    assert_eq!(step["detail"]["compared"][0]["reason"], "hdr_loss");
    assert!(h.chose_pack().await.is_none());
}

/// Four held HDR10+ files and two missing episodes: the pack is taken for the two, keeps the
/// four, and its step serves only the two, at a first choice and judged again.
///
/// Mutation: `PackParts::judge` taking a refused Part: the Job holds all six.
#[tokio::test(start_paused = true)]
async fn a_pack_taken_for_missing_parts_keeps_the_better_held_files() {
    let (hdr, missing) = (File::Hdr, File::Missing);
    let mut h = Harness::new(true, [hdr, hdr, hdr, hdr, missing, missing]).await;
    let start = now();
    h.run(start).await;
    h.run(start + MINUTE).await;
    for round in [0, 1] {
        let (job, labels) = h.chose_pack().await.expect("the pack is chosen");
        assert_eq!(labels, ["S01E05", "S01E06"], "round {round}");
        let step = pack_step(&job);
        assert_eq!(step["outcome"], "accepted");
        assert!(
            (step["reason"].as_str().unwrap()).ends_with("fills S01E05 and S01E06"),
            "{step}"
        );
        assert_eq!(step["detail"].get("compared"), None, "{step}");
        h.restart();
        h.run(start + (10 + round) * MINUTE).await;
    }
    assert_eq!(h.shadowed().await, [PACK], "chosen once");
}

/// Two held HDR10+ files the pack does not better, two held SDR files it does, two missing.
/// The Job that takes it holds the four it brings; its Comparisons name those, never the
/// HDR10+ two. No Job's pack step names a Part outside it.
///
/// Mutation: `PackParts::judge` showing every Comparison: `S01E01–E02` reads `hdr_loss` on
/// the Job holding S01E03 to S01E06.
#[tokio::test(start_paused = true)]
async fn a_comparisons_parts_are_its_jobs_parts() {
    let (hdr, sdr, missing) = (File::Hdr, File::Sdr, File::Missing);
    let mut h = Harness::new(true, [hdr, hdr, sdr, sdr, missing, missing]).await;
    let start = now();
    h.run(start).await;
    h.run(start + MINUTE).await;
    let (job, labels) = h.chose_pack().await.expect("the pack is chosen");
    assert_eq!(labels, ["S01E03", "S01E04", "S01E05", "S01E06"]);
    let step = pack_step(&job);
    let compared = step["detail"]["compared"].as_array().unwrap();
    let named: Vec<&Value> = compared.iter().map(|c| &c["parts"]).collect();
    assert_eq!(named, [&json!("S01E03–E04")], "{step}");
    comparisons_within_their_jobs(&h).await;

    h.restart();
    h.run(start + 10 * MINUTE).await;
    comparisons_within_their_jobs(&h).await;
}
