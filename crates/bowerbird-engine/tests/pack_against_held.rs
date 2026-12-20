//! #2561, BEHAVIORS 4.5: a season pack against the held files of a season, in Shadow. It
//! is taken for what it fills or betters, keeps the files it does not better, and its
//! Comparisons name only its Job's Parts. #2570: a file too short is no copy to better.
//! #2571: a pack under another order reads the same held files in every reader.
//! #2871: a choice judged again for fewer episodes lets go of the rest; in Active such a pack
//! places only the episodes it betters.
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
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::{ProfileId, UserId};
use bowerbird_core::plugin::{
    ClientDownloadId, Color, Container, ContainerReader, DownloadFile, EpisodeOrder,
    EpisodeOrderName, OrderedEpisode, PartMetadata, Picture, ReadFailure, ReleaseDates,
    TitleMetadata,
};
use bowerbird_core::{
    CallContext, Caller, ExternalIds, Kind, Mode, PartState, Points, Profile, Release,
};
use bowerbird_engine::{Engine, Plugins};
use bowerbird_rules::Profiles;
use common::{World, now};
use futures::FutureExt as _;
use futures::future::BoxFuture;
use serde_json::{Value, json};
use tokio::sync::watch;

const MINUTE: i64 = 60;
const GB: u64 = 1_000_000_000;
type Saved = Arc<BTreeMap<ProfileId, Profile>>;

const PACK: &str = "Reed.Hollow.S01.2160p.WEB-DL.x265-GRP";
/// [`PACK`] named by the `alternate` order, whose S02 is aired S01.
const ALTERNATE_PACK: &str = "Reed.Hollow.S02.2160p.WEB-DL.x265-GRP";

/// What an episode's file holds.
#[derive(Clone, Copy)]
enum File {
    /// 2160p HDR10+.
    Hdr,
    /// 1080p, no HDR: below the Profile's one Level.
    Hd,
    /// 2160p, its headers read and stating no HDR.
    Sdr,
    /// [`File::Sdr`] whose container declares twice its size: `cut_short`.
    CutShort,
    Missing,
}

struct Harness {
    world: World,
    tracker: Arc<FakeFeed>,
    /// Sends a saved Profile, as a Config save does.
    save: watch::Sender<Saved>,
    profiles: Profiles,
    engine: Engine,
    pack: &'static str,
    mode: Mode,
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
        Self::built(prefer_hdr, files, false, Mode::Shadow).await
    }

    /// [`Harness::new`] in Active: the pack is fetched, and each of its files reads an hour
    /// of 2160p stating no HDR.
    async fn active(prefer_hdr: bool, files: [File; 6]) -> Self {
        Self::built(prefer_hdr, files, false, Mode::Active).await
    }

    /// [`Harness::new`], with `alternate`'s S02 being aired S01 and an aired S02E01 left out
    /// by hand; every search finds [`ALTERNATE_PACK`].
    async fn alternate(prefer_hdr: bool, files: [File; 6]) -> Self {
        Self::built(prefer_hdr, files, true, Mode::Shadow).await
    }

    async fn built(prefer_hdr: bool, files: [File; 6], alternate: bool, mode: Mode) -> Self {
        let world = World::new();
        let (save, read) = watch::channel(profile(prefer_hdr));
        // HDR weighs a whole target here, so an HDR10+ file off target outscores the SDR pack on
        // target: 1410 against 1000.
        let profiles = Profiles::new(read).with_points(Arc::new(|| Points {
            hdr: 1000,
            ..Points::default()
        }));
        let want = world.matched_metadata(reed_hollow(alternate), "hdr").await;
        if alternate {
            let title_id = want.title.id.clone();
            world
                .store
                .call(move |c| {
                    let skipped = (bowerbird_wants::want::parts(c, &title_id)?.into_iter())
                        .find(|part| part.season == Some(2))
                        .unwrap();
                    bowerbird_wants::want::set_part_state(c, &skipped.id, PartState::Skipped)?;
                    Ok(())
                })
                .await
                .unwrap();
        }
        for (number, file) in (1..).zip(files) {
            let hdr = match file {
                File::Hdr => Some("hdr10_plus"),
                File::Hd | File::Sdr | File::CutShort => None,
                File::Missing => continue,
            };
            let (resolution, width, height) = match file {
                File::Hd => ("1080p", 1920, 1080),
                _ => ("2160p", 3840, 2160),
            };
            let declared = match file {
                File::CutShort => Some(12 * GB),
                _ => None,
            };
            let relative = format!("Reed Hollow (2024)/Season 01/Reed.Hollow.S01E0{number}.mkv");
            // On disk too, or the Guard takes the empty Media path for a drive not mounted.
            let on_disk = world.path("films").join(&relative);
            std::fs::create_dir_all(on_disk.parent().unwrap()).unwrap();
            std::fs::write(&on_disk, b"").unwrap();
            let quality = json!({"source": "web_dl", "resolution": resolution, "hdr": hdr});
            world
                .store
                .call(move |c| {
                    let part: String = c.query_row(
                        "SELECT id FROM part WHERE json_extract(body, '$.season') = 1
                             AND json_extract(body, '$.number') = ?1",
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
                             '$.width', ?2, '$.height', ?3)
                         WHERE id = ?1",
                        (id.to_string(), width, height),
                    )?;
                    if let Some(declared) = declared {
                        c.execute(
                            &format!(
                                "UPDATE media_file SET body = json_set(body,
                                     '$.unchecked', 'cut_short', '$.declared_bytes', {declared})
                                 WHERE id = ?1"
                            ),
                            [id.to_string()],
                        )?;
                    }
                    Ok(())
                })
                .await
                .unwrap();
        }
        let pack = if alternate { ALTERNATE_PACK } else { PACK };
        let tracker = FakeFeed::new(true);
        tracker.find(vec![Release {
            bytes: Some(54 * GB),
            ..common::release_from("tracker", pack)
        }]);
        let engine = engine(&world, &tracker, &profiles, mode);
        Self {
            world,
            tracker,
            save,
            profiles,
            engine,
            pack,
            mode,
        }
    }

    /// A new build's first start: every waiting choice is judged again.
    fn restart(&mut self) {
        self.engine = engine(&self.world, &self.tracker, &self.profiles, self.mode);
    }

    async fn run(&self, at: i64) {
        self.engine.follow(at).await;
        self.engine.pace_at(at).await;
        self.engine.tick_at(at).await.unwrap();
    }

    async fn call(&self, name: &str, input: Value) -> Value {
        let mut registry = self.registry_with(&self.profiles, &self.engine);
        bowerbird_rules::register(
            &mut registry,
            &self.profiles,
            (
                bowerbird_wants::testing::default_languages(),
                self.engine.place_unchecked_of(),
            ),
            bowerbird_wants::want::title_of(self.store.clone()),
            self.engine.decide_of(),
        )
        .unwrap();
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
                        let label: String = c.query_row(
                            "SELECT printf('S%02dE%02d', json_extract(body, '$.season'),
                                 json_extract(body, '$.number'))
                             FROM part WHERE id = ?1",
                            [part_id],
                            |r| r.get(0),
                        )?;
                        labels.push(label);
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
        (self.jobs().await.into_iter()).find(|(job, _)| {
            job["job"]["release_name"] == self.pack && job["job"]["state"] == "running"
        })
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

/// Reed Hollow: aired S01 of six hour-long episodes. `alternate`: an aired S02E01 too, and
/// an `alternate` order whose S02 is aired S01.
fn reed_hollow(alternate: bool) -> TitleMetadata {
    let mut episodes: Vec<(u32, u32, u64)> = (1..=6).map(|n| (1, n, 100 + u64::from(n))).collect();
    let mut orders = Vec::new();
    if alternate {
        episodes.push((2, 1, 201));
        let mut numbered: Vec<OrderedEpisode> = (episodes.iter())
            .map(|&(season, number, tvdb_id)| OrderedEpisode {
                tvdb_id,
                season: 3 - season,
                number,
            })
            .collect();
        numbered.sort_by_key(|episode| (episode.season, episode.number));
        orders.push(EpisodeOrder {
            order: EpisodeOrderName::Alternate,
            episodes: numbered,
        });
    }
    TitleMetadata {
        kind: Kind::Show,
        name: "Reed Hollow".into(),
        year: Some(2024),
        ids: ExternalIds {
            tvdb_id: Some(424_242),
            ..ExternalIds::default()
        },
        parts: (episodes.into_iter())
            .map(|(season, number, tvdb_id)| PartMetadata {
                season: Some(season),
                number: Some(number),
                release_dates: ReleaseDates {
                    air: Some("2024-01-01".into()),
                    ..ReleaseDates::default()
                },
                running_minutes: Some(60),
                tvdb_id: Some(tvdb_id),
                ..PartMetadata::default()
            })
            .collect(),
        poster: None,
        aliases: Vec::new(),
        original_name: None,
        overview: None,
        status: None,
        facts: Default::default(),
        orders,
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

/// Shadow runs with no download client.
fn engine(world: &World, tracker: &Arc<FakeFeed>, profiles: &Profiles, mode: Mode) -> Engine {
    let mut plugins = Plugins {
        indexers: common::indexers(vec![("tracker", tracker.clone())]),
        profiles: profiles.clone(),
        container_reader: Arc::new(SdrHour),
        ..world.plugins()
    };
    if mode == Mode::Shadow {
        plugins.download_client = Arc::new(|| None);
    }
    let library = world.library_config.clone();
    world.engine_as(mode, world.settings(), plugins, library)
}

/// Every video runs an hour of 2160p whose headers state no HDR.
struct SdrHour;

impl ContainerReader for SdrHour {
    fn read<'a>(&'a self, _: &'a Path) -> BoxFuture<'a, Result<Option<Container>, ReadFailure>> {
        let container = Container {
            duration: Some(Duration::from_secs(3600)),
            picture: Some(Picture {
                width: 3840,
                height: 2160,
            }),
            color: Some(Color {
                dolby_vision: false,
                hdr: None,
                silent: false,
            }),
            ..Container::default()
        };
        futures::future::ready(Ok(Some(container))).boxed()
    }
}

/// The newest `rule chain` step about [`PACK`].
fn pack_step(job: &Value) -> Value {
    step_of(job, PACK)
}

/// The newest `rule chain` step about `pack`.
fn step_of(job: &Value, pack: &str) -> Value {
    (job["steps"].as_array().unwrap().iter())
        .rfind(|step| step["step"] == "rule chain" && step["release_name"] == pack)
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
        assert_eq!(step["detail"]["compared"][0]["reason"], "score_short");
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
    assert_eq!(step["detail"]["compared"][0]["reason"], "score_short");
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
/// Mutation: `PackParts::judge` showing every Comparison: `S01E01–E02` reads `score_short` on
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

/// #2570: one episode missing, and one whose held file is cut short, which holds no copy to
/// better. The pack fills both and keeps the four HDR10+ files it does not better.
///
/// Mutation: `PackParts::of` reading every `available` Part as one with a file: the pack
/// would bring S01E06 alone and waits for its own Release.
#[tokio::test(start_paused = true)]
async fn a_pack_beside_a_missing_episode_and_a_file_cut_short_takes_both() {
    let (hdr, short, missing) = (File::Hdr, File::CutShort, File::Missing);
    let h = Harness::new(true, [short, hdr, hdr, hdr, hdr, missing]).await;
    let start = now();
    h.run(start).await;
    h.run(start + MINUTE).await;
    let (job, labels) = h.chose_pack().await.expect("the pack is chosen");
    assert_eq!(labels, ["S01E01", "S01E06"]);
    let step = pack_step(&job);
    assert_eq!(step["outcome"], "accepted", "{step}");
    assert!(
        (step["reason"].as_str().unwrap()).ends_with("fills S01E01 and S01E06"),
        "{step}"
    );
}

/// What each reader serves for the alternate pack: the Job step's Comparisons, the season
/// list's, and `release_explain`'s one, each with no Tracker named.
async fn alternate_pack_read(h: &Harness, title_id: &Value) -> (Value, Value, Value) {
    let unlisted = |compared: &Value| {
        let mut compared = compared.clone();
        for one in compared.as_array_mut().into_iter().flatten() {
            one["release"]["tracker"] = Value::Null;
        }
        compared
    };
    let list = h
        .call("release_list", json!({"title_id": title_id, "season": 1}))
        .await;
    let row = (list["releases"].as_array().unwrap().iter())
        .find(|row| row["name"] == ALTERNATE_PACK)
        .unwrap_or_else(|| panic!("not listed: {list:#}"));
    let explained = h
        .call(
            "release_explain",
            json!({"profile_id": "hdr", "title_id": title_id,
                   "releases": [{"name": ALTERNATE_PACK, "bytes": 54 * GB}]}),
        )
        .await;
    let start = now();
    h.run(start).await;
    h.run(start + MINUTE).await;
    let (job, _) = h.chose_pack().await.unwrap();
    let step = step_of(&job, ALTERNATE_PACK);
    let explained = json!([explained["releases"][0]["upgrade"].clone()]);
    (
        unlisted(&step["detail"]["compared"]),
        unlisted(&row["compared"]),
        unlisted(&explained),
    )
}

/// #2571: a pack read under another order's season betters the held files of that season, as
/// one read in the aired order does (4.5), though they are not its Job's. It is taken for the
/// four SDR files and the two missing episodes.
///
/// Mutation: `reads` reading a Job's pack under another order for the Job's Parts alone: the
/// Job takes S01E05 and S01E06 and compares with no held file.
#[tokio::test(start_paused = true)]
async fn a_pack_under_another_order_betters_the_held_files_of_its_season() {
    let (sdr, missing) = (File::Sdr, File::Missing);
    let h = Harness::alternate(true, [sdr, sdr, sdr, sdr, missing, missing]).await;
    let start = now();
    h.run(start).await;
    h.run(start + MINUTE).await;
    let (job, labels) = h.chose_pack().await.expect("the pack is chosen");
    let season: Vec<String> = (1..=6).map(|n| format!("S01E{n:02}")).collect();
    assert_eq!(labels, season);
    let step = step_of(&job, ALTERNATE_PACK);
    assert_eq!(step["outcome"], "accepted", "{step}");
    let named: Vec<&Value> = (step["detail"]["compared"].as_array().unwrap().iter())
        .map(|c| &c["parts"])
        .collect();
    assert_eq!(named, [&json!("S01E01–E04")], "{step}");
}

/// #2571: the Job step, the season's Pick Release list and `release_explain` compare a pack
/// under another order with the same held files.
///
/// Mutation: as `a_pack_under_another_order_betters_the_held_files_of_its_season`: the step
/// compares with none, the list and `release_explain` with S01E01 to S01E04.
#[tokio::test(start_paused = true)]
async fn every_reader_compares_a_pack_under_another_order_with_the_same_held_files() {
    let (sdr, missing) = (File::Sdr, File::Missing);
    let h = Harness::alternate(true, [sdr, sdr, sdr, sdr, missing, missing]).await;
    let title_id: Value = h
        .store
        .call(|c| Ok(c.query_row("SELECT id FROM title", [], |r| r.get::<_, String>(0))?))
        .await
        .unwrap()
        .into();
    let (step, listed, explained) = alternate_pack_read(&h, &title_id).await;
    assert_eq!(step.as_array().map(Vec::len), Some(1), "{step:#}");
    assert_eq!(listed, step, "the season's list");
    assert_eq!(explained, step, "release_explain");
}

/// A 2160p SDR pack against HDR10+ files on E01, E02, E04 and E06 and 1080p files
/// on E03 and E05.
const SILO: [File; 6] = [
    File::Hdr,
    File::Hdr,
    File::Hd,
    File::Hdr,
    File::Hd,
    File::Hdr,
];

impl Harness {
    /// Each episode, as `title_get` serves it: its label, its state and its live files' names.
    async fn episodes(&self) -> Vec<(String, String, Vec<String>)> {
        let title_id: String = (self.store)
            .call(|c| Ok(c.query_row("SELECT id FROM title", [], |r| r.get(0))?))
            .await
            .unwrap();
        let input = json!({ "title_id": title_id, "held_or_wanted": true });
        let title = self.call("title_get", input).await;
        let files = title["media_files"].as_array().unwrap();
        (title["seasons"][0]["parts"].as_array().unwrap().iter())
            .map(|part| {
                let names = (files.iter())
                    .filter(|file| file["part_id"] == part["id"])
                    .map(|file| {
                        let path = file["path"].as_str().unwrap();
                        path.rsplit('/').next().unwrap().to_owned()
                    })
                    .collect();
                let label = format!("S01E{:02}", part["number"].as_u64().unwrap());
                (label, part["state"].as_str().unwrap().to_owned(), names)
            })
            .collect()
    }
}

/// #2871, the Silo case: chosen for all six while HDR counted for nothing, the pack is judged
/// again under a Profile preferring HDR. Still taken for E03 and E05, its Job lets go of the
/// four HDR10+ episodes, which read available with their files.
///
/// Mutation: `shadow_waits` leaving `parts` `None` on a narrower judgment: the Job holds all
/// six.
#[tokio::test(start_paused = true)]
async fn a_choice_judged_again_lets_go_of_the_episodes_it_no_longer_betters() {
    let h = Harness::new(false, SILO).await;
    let start = now();
    h.run(start).await;
    h.run(start + MINUTE).await;
    let (_, labels) = h.chose_pack().await.expect("the pack is chosen");
    assert_eq!(labels.len(), 6, "{labels:?}");

    h.save.send_replace(profile(true));
    h.run(start + 10 * MINUTE).await;
    let (job, labels) = h.chose_pack().await.expect("still chosen");
    assert_eq!(labels, ["S01E03", "S01E05"], "{job}");
    assert_eq!(pack_step(&job)["outcome"], "accepted");
    for (label, state, names) in h.episodes().await {
        let held = format!("Reed.Hollow.{label}.mkv");
        assert_eq!(
            (state, names),
            ("available".to_owned(), vec![held]),
            "{label}"
        );
    }

    h.run(start + 20 * MINUTE).await;
    let (_, labels) = h.chose_pack().await.unwrap();
    assert_eq!(labels, ["S01E03", "S01E05"], "judged again, unchanged");
    assert_eq!(h.shadowed().await, [PACK], "chosen once");
}

/// #2871 in Active: the same pack, fetched and complete with all six episodes, places E03 and
/// E05 and leaves the HDR10+ files of the other four in place.
///
/// Mutation: Decide taking every Part the pack names (`parts: Some(job.part_ids)`): the Job
/// holds all six and the pack is refused at Place, placing none.
#[tokio::test(start_paused = true)]
async fn a_pack_places_only_the_episodes_it_betters_and_keeps_the_rest() {
    let h = Harness::active(true, SILO).await;
    let start = now();
    h.run(start).await;
    h.run(start + MINUTE).await;
    let added: Vec<String> = h.client.added().into_iter().map(|r| r.name).collect();
    assert_eq!(added, [PACK]);
    let files = (1..=6)
        .map(|number| DownloadFile {
            path: PathBuf::from(format!("/downloads/{PACK}/Reed.Hollow.S01E{number:02}.mkv")),
            bytes: 9 * GB,
        })
        .collect();
    h.client.complete(&ClientDownloadId::new("fake-1"), files);
    h.run(start + 2 * MINUTE).await;

    let placed: Vec<String> = (h.placer.destinations().iter())
        .map(|placed| placed.as_path().display().to_string())
        .collect();
    assert_eq!(placed.len(), 2, "{placed:#?}");
    for (label, state, names) in h.episodes().await {
        assert_eq!(state, "available", "{label}");
        if ["S01E03", "S01E05"].contains(&label.as_str()) {
            assert!(
                placed.iter().any(|path| path.contains(&label)),
                "{label}: {placed:#?}"
            );
            assert_eq!(names.len(), 1, "{label}: {names:?}");
            assert_ne!(names, [format!("Reed.Hollow.{label}.mkv")], "{label}");
        } else {
            assert_eq!(names, [format!("Reed.Hollow.{label}.mkv")], "{label}");
        }
    }
}

/// #2873, the Silo case in Active: fetched for all six while HDR counted for nothing, the pack
/// completes under a Profile preferring HDR. Its SDR files better the 1080p E03 and E05 and no
/// HDR10+ file: it places those two, and its Job refuses the four, each with a step saying
/// why, their HDR10+ files kept.
#[tokio::test(start_paused = true)]
async fn a_pack_no_better_for_some_held_episodes_places_the_rest_and_refuses_them() {
    let h = Harness::active(false, SILO).await;
    let start = now();
    h.run(start).await;
    h.run(start + MINUTE).await;
    let (_, labels) = h.chose_pack().await.expect("the pack is fetched");
    assert_eq!(labels.len(), 6, "{labels:?}");

    h.save.send_replace(profile(true));
    let files = (1..=6)
        .map(|number| DownloadFile {
            path: PathBuf::from(format!("/downloads/{PACK}/Reed.Hollow.S01E{number:02}.mkv")),
            bytes: 9 * GB,
        })
        .collect();
    h.client.complete(&ClientDownloadId::new("fake-1"), files);
    h.run(start + 2 * MINUTE).await;

    let placed: Vec<String> = (h.placer.destinations().iter())
        .map(|placed| placed.as_path().display().to_string())
        .collect();
    assert_eq!(placed.len(), 2, "{placed:#?}");
    let (job, labels) = (h.jobs().await.into_iter())
        .find(|(job, _)| job["job"]["release_name"] == PACK)
        .unwrap();
    assert_eq!(labels, ["S01E03", "S01E05"], "{job}");
    // Never taken again for the four (2.6).
    let refusals = job["refusals"].as_array().unwrap();
    assert_eq!(refusals.len(), 1, "{job}");
    let rejected: Vec<&str> = (job["steps"].as_array().unwrap().iter())
        .filter(|step| step["step"] == "verify" && step["outcome"] == "rejected")
        .map(|step| step["reason"].as_str().unwrap())
        .collect();
    assert_eq!(rejected.len(), 4, "{job}");
    for (label, reason) in ["S01E01", "S01E02", "S01E04", "S01E06"]
        .iter()
        .zip(&rejected)
    {
        assert!(reason.starts_with(&format!("{label}: ")), "{reason}");
        assert!(reason.contains("score_short"), "{reason}");
    }
    for (label, state, names) in h.episodes().await {
        assert_eq!(state, "available", "{label}");
        if ["S01E03", "S01E05"].contains(&label.as_str()) {
            assert!(
                placed.iter().any(|path| path.contains(&label)),
                "{label}: {placed:#?}"
            );
            assert_ne!(names, [format!("Reed.Hollow.{label}.mkv")], "{label}");
        } else {
            assert_eq!(names, [format!("Reed.Hollow.{label}.mkv")], "{label}");
        }
    }
}
