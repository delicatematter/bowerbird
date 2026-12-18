//! BEHAVIORS.md 4.3 and 2.3 (#2650): inside one Level a Release marked upscaled ranks after
//! every Release that is not, below the capture line and above HDR. It keeps its Level and
//! its size judgment, so it is taken when it is all its Level has. It never betters a held
//! file of its Level that is not upscaled, and a held upscaled file is not replaced for its
//! mark alone.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

mod common;

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::{MediaPathId, PartId, TitleId, UserId};
use bowerbird_core::plugin::Parser as _;
use bowerbird_core::{CallContext, Caller, LibraryPath, PartState, Release, Revision};
use bowerbird_engine::{Engine, Plugins};
use bowerbird_library::media_file::{self, Header, NewMediaFile};
use bowerbird_parser::FilmParser;
use bowerbird_rules::Profiles;
use bowerbird_wants::want;
use common::{World, now};
use serde_json::{Value, json};

/// The trial's Release: 33.9 GB, 20.4 GB/h over the film's 100 minutes.
const UPSCALED: &str =
    "Hot Tub Time Machine 2010 EXTENDED 2160p UPSCALED BluRay DV HDR10 x265 DTS-HD MA 5 1-RANSOM";
const UPSCALED_BYTES: u64 = 33_943_573_028;
/// 8.1 GB/h.
const HD: &str = "Hot.Tub.Time.Machine.2010.UNRATED.1080p.BluRay.x264-GRP";
/// 4.2 GB/h, no HDR: below the upscaled one on every line after the upscaled line.
const UHD: &str = "Hot.Tub.Time.Machine.2010.2160p.WEB-DL.DDP5.1.H.265-GRP";

/// `4k-web`, chosen at once.
fn profiles() -> Profiles {
    common::profiles(json!({"4k-web": {
        "levels": [
            { "resolution": "2160p", "min": "4GB/h", "max": "45GB/h", "target": "10GB/h",
              "prefer_hdr": true },
            { "resolution": "1080p", "min": "1GB/h", "max": "10GB/h", "target": "3GB/h" },
        ],
        "choose_after": "0s",
    }}))
}

fn release(name: &str, bytes: u64) -> Release {
    Release {
        bytes: Some(bytes),
        seeders: Some(50),
        published_at: Some(bowerbird_core::date::timestamp(now())),
        ..common::release_from("t", name)
    }
}

fn context() -> CallContext {
    CallContext {
        caller: Caller::User(UserId::generate()),
    }
}

struct Harness {
    world: World,
    engine: Engine,
    title_id: TitleId,
    part_id: PartId,
}

impl Harness {
    /// Hot Tub Time Machine, 100 minutes, out and missing, with the Tracker finding `found`.
    async fn finding(found: Vec<Release>) -> Self {
        let world = World::new();
        let plugins = Plugins {
            indexers: common::indexers(vec![("t", FakeFeed::finding(found))]),
            profiles: profiles(),
            ..world.plugins()
        };
        let engine = world.engine(world.settings(), plugins);
        let (want, part_id) = world
            .matched_film(
                "Hot Tub Time Machine",
                2010,
                "4k-web",
                PartState::Missing,
                Some(100),
            )
            .await;
        let id = part_id.clone();
        world
            .store
            .call(move |c| {
                c.execute(
                    "UPDATE part SET body = json_set(body, '$.release_dates.digital', '2010-06-29')
                     WHERE id = ?1",
                    [&id],
                )?;
                Ok(())
            })
            .await
            .unwrap();
        Self {
            world,
            engine,
            title_id: want.title.id,
            part_id,
        }
    }

    /// A file placed from `grabbed`, recorded as placing records one: its quality as the
    /// parser reads the grab's name.
    async fn place(&self, grabbed: &Release) {
        let (release, part_id) = (grabbed.clone(), self.part_id.clone());
        self.world
            .store
            .call(move |c| {
                want::set_part_state(c, &part_id, PartState::Available)?;
                let file = NewMediaFile {
                    part_id,
                    media_path_id: MediaPathId::new("films"),
                    path: LibraryPath::new(
                        "Hot Tub Time Machine (2010)/Hot Tub Time Machine (2010).mkv",
                    ),
                    bytes: release.bytes.unwrap(),
                    quality: FilmParser.parse_release(&release).quality,
                    revision: Revision::default(),
                    unchecked: None,
                    judged_bytes: None,
                    header: Header::default(),
                    tracks: None,
                    piece: None,
                };
                media_file::record_placed(c, &file, &release)?;
                Ok(())
            })
            .await
            .unwrap();
    }

    async fn call(&self, operation: &str, input: Value) -> Value {
        let mut registry = self.world.registry_with(&profiles(), &self.engine);
        bowerbird_rules::register(
            &mut registry,
            &profiles(),
            bowerbird_wants::testing::default_languages(),
            want::title_of(self.world.store.clone()),
            self.engine.decide_of(),
        )
        .unwrap();
        (registry.call(context(), operation, input).await)
            .unwrap_or_else(|error| panic!("{operation}: {}", error.message))
    }

    /// The pick list's best rows.
    async fn best(&self) -> Vec<String> {
        let list = self
            .call("release_list", json!({ "title_id": self.title_id }))
            .await;
        (list["releases"].as_array().unwrap().iter())
            .filter(|row| row["best"] == true)
            .map(|row| row["name"].as_str().unwrap().to_owned())
            .collect()
    }

    /// `release_explain` on the Title, first row first.
    async fn explain(&self, releases: &[&Release]) -> Value {
        let releases: Vec<Value> = (releases.iter())
            .map(|r| json!({ "name": r.name, "bytes": r.bytes }))
            .collect();
        self.call(
            "release_explain",
            json!({ "profile_id": "4k-web", "title_id": self.title_id, "releases": releases }),
        )
        .await
    }

    /// One search: what it sent to the client, its Chosen step's `decided_by`, and its
    /// judged steps' first comparisons by Release name.
    async fn search(&self) -> (Vec<String>, Value, Vec<(String, Value)>) {
        let jobs = self
            .engine
            .search_title(self.title_id.clone())
            .await
            .unwrap();
        self.engine.tick_at(now()).await.unwrap();
        let output = self.world.job_output(&self.engine, &jobs[0]).await;
        let steps = output["steps"].as_array().unwrap();
        let decided_by = (steps.iter())
            .find(|step| step["detail"]["name"] == "chosen")
            .map_or(Value::Null, |step| step["detail"]["decided_by"].clone());
        let compared = (steps.iter())
            .filter(|step| step["detail"]["name"] == "judged")
            .map(|step| {
                let name = step["release_name"].as_str().unwrap().to_owned();
                (name, step["detail"]["compared"][0].clone())
            })
            .collect();
        let taken = (self.world.client.added().into_iter())
            .map(|r| r.name)
            .collect();
        (taken, decided_by, compared)
    }

    /// Against the held file, the comparison the search, the pick list and
    /// `release_explain` each serve for `offered`, and what the search took.
    async fn held_against(&self, offered: &Release) -> (Vec<(&'static str, Value)>, Vec<String>) {
        let list = self
            .call("release_list", json!({ "title_id": self.title_id }))
            .await;
        let listed = (list["releases"].as_array().unwrap().iter())
            .find(|row| row["name"] == offered.name.as_str())
            .unwrap_or_else(|| panic!("not listed: {list:#}"))["compared"][0]
            .clone();
        let explained = self.explain(&[offered]).await["releases"][0]["upgrade"].clone();
        let (taken, _, compared) = self.search().await;
        let step = (compared.into_iter())
            .find(|(name, _)| *name == offered.name)
            .map(|(_, compared)| compared)
            .unwrap_or_else(|| panic!("{} not judged", offered.name));
        let served = vec![
            ("the Job's step", step),
            ("the pick list", listed),
            ("release_explain", explained),
        ];
        (served, taken)
    }
}

/// The trial's case, nothing held: with only the upscaled 4K and a 1080p Release out, the
/// upscaled one keeps its Level and is taken, in the search, the pick list and
/// `release_explain`.
///
/// Mutation: the upscaled rung moved above the Level rung: the 1080p one is taken.
#[tokio::test]
async fn hot_tub_time_machine_takes_the_upscaled_4k_when_no_other_4k_is_out() {
    let (upscaled, hd) = (
        release(UPSCALED, UPSCALED_BYTES),
        release(HD, 13_500_000_000),
    );
    let h = Harness::finding(vec![upscaled.clone(), hd.clone()]).await;
    assert_eq!(h.best().await, [UPSCALED]);
    let explained = h.explain(&[&hd, &upscaled]).await;
    assert_eq!(explained["releases"][0]["name"], UPSCALED, "{explained:#}");
    let (taken, decided_by, _) = h.search().await;
    assert_eq!((taken, decided_by), (vec![UPSCALED.into()], json!("level")));
}

/// The trial's case with a 4K Release that is not upscaled also out: that one is taken,
/// though it has no HDR and is farther from the target, decided by the upscaled line.
///
/// Mutation: the upscaled rung removed from `Rank`: the upscaled Release is taken on `hdr`.
#[tokio::test]
async fn hot_tub_time_machine_takes_the_4k_that_is_not_upscaled_over_the_upscaled_one() {
    let found = [
        release(UPSCALED, UPSCALED_BYTES),
        release(HD, 13_500_000_000),
        release(UHD, 7_000_000_000),
    ];
    let h = Harness::finding(found.to_vec()).await;
    assert_eq!(h.best().await, [UHD]);
    let explained = h.explain(&found.iter().collect::<Vec<_>>()).await;
    let first = &explained["releases"][0];
    assert_eq!(first["name"], UHD, "{explained:#}");
    assert!(
        first["why"].as_str().unwrap().ends_with(", not upscaled"),
        "{first:#}"
    );
    let (taken, decided_by, _) = h.search().await;
    assert_eq!((taken, decided_by), (vec![UHD.into()], json!("upscaled")));
}

/// A 1080p file held, the upscaled 4K a Level up in every
/// reader, and taken.
#[tokio::test]
async fn a_held_1080p_file_is_replaced_by_the_upscaled_4k() {
    let upscaled = release(UPSCALED, UPSCALED_BYTES);
    let h = Harness::finding(vec![upscaled.clone()]).await;
    h.place(&release(HD, 13_500_000_000)).await;
    let (served, taken) = h.held_against(&upscaled).await;
    for (reader, compared) in &served {
        assert_eq!(compared["reason"], "level_up", "{reader}: {compared:#}");
    }
    assert_eq!(taken, [UPSCALED]);
}

/// A held 4K file from a Release that is not upscaled, off target, against the upscaled
/// Release on target with HDR: never better, in every reader, and the source row shows the
/// mark.
///
/// Mutation: the upscaled branch removed from `CompiledProfile::upgrade`: every reader
/// serves `hdr_gain`.
#[tokio::test]
async fn an_upscaled_release_never_betters_a_held_4k_file_that_is_not_upscaled() {
    // 10.2 GB/h: on target.
    let upscaled = release(UPSCALED, 17_000_000_000);
    let h = Harness::finding(vec![upscaled.clone()]).await;
    h.place(&release(UHD, 7_000_000_000)).await;
    let (served, taken) = h.held_against(&upscaled).await;
    for (reader, compared) in &served {
        assert_eq!(compared["reason"], "upscaled", "{reader}: {compared:#}");
        assert_eq!(compared["better"], false, "{reader}: {compared:#}");
        assert_eq!(compared["decided"], "source", "{reader}: {compared:#}");
        assert_eq!(
            (
                &compared["held"]["upscaled"],
                &compared["release"]["upscaled"]
            ),
            (&Value::Null, &json!(true)),
            "{reader}: {compared:#}"
        );
    }
    assert!(taken.is_empty(), "{taken:?}");
}

/// A file held from the upscaled Release at 20.4 GB/h, off target, against a 4K Release
/// that is not upscaled at 19 GB/h with the same HDR: nearer by 1.4, within the band of 2, so
/// kept, as a held capture is (#2214).
///
/// Mutation: the upscaled branch of `upgrade` read both ways: every reader serves
/// `upscaled`.
#[tokio::test]
async fn a_held_upscaled_file_is_not_replaced_for_its_mark_alone() {
    let web = release(
        "Hot.Tub.Time.Machine.2010.2160p.WEB-DL.DDP5.1.DV.HDR10.H.265-GRP",
        31_666_666_667,
    );
    let h = Harness::finding(vec![web.clone()]).await;
    h.place(&release(UPSCALED, UPSCALED_BYTES)).await;
    let (served, taken) = h.held_against(&web).await;
    for (reader, compared) in &served {
        assert_eq!(
            compared["reason"], "nearer_within_band",
            "{reader}: {compared:#}"
        );
        assert_eq!(compared["held"]["upscaled"], true, "{reader}: {compared:#}");
    }
    assert!(taken.is_empty(), "{taken:?}");
}
