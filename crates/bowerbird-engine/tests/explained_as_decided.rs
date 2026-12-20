//! #2544: `release_explain` given a Title serves what Decide makes of a Release, as the Job's
//! step and the pick list do: Decide's refusals on top of the comparison, the Title's stored
//! running time and the held file's Tracker.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

mod common;

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::{MediaPathId, PartId, TitleId, UserId};
use bowerbird_core::{CallContext, Caller, LibraryPath, PartState, Release, Revision};
use bowerbird_engine::{Engine, Plugins};
use bowerbird_library::media_file::{self, NewMediaFile};
use bowerbird_rules::Profiles;
use bowerbird_wants::want;
use common::World;
use serde_json::{Value, json};

const GB: u64 = 1_000_000_000;
const HD: &str = r#"{"source":"web_dl","resolution":"1080p"}"#;

struct Case {
    world: World,
    engine: Engine,
    profiles: Profiles,
    offered: Release,
}

impl Case {
    /// A Tracker that finds `name`, of `bytes`, under a Profile of 2160p over 1080p.
    fn new(name: &str, bytes: u64) -> Self {
        let world = World::new();
        let offered = Release {
            bytes: Some(bytes),
            ..common::release_from("fake", name)
        };
        let tracker = FakeFeed::finding(vec![offered.clone()]);
        let profiles = common::profiles(json!({"hd": {
            "levels": [{ "resolution": "2160p" }, { "resolution": "1080p" }],
            "choose_after": "0s",
        }}));
        let plugins = Plugins {
            indexers: common::indexers(vec![("fake", tracker)]),
            profiles: profiles.clone(),
            ..world.plugins()
        };
        let engine = world.engine(world.settings(), plugins);
        Self {
            world,
            engine,
            profiles,
            offered,
        }
    }

    /// Glass Orchard (2019), out, `running` minutes long, its film held as an adopted 1080p
    /// file of 8 GB.
    async fn film(&self, running: u32) -> (TitleId, PartId) {
        let (want, part_id) = (self.world)
            .matched_film(
                "Glass Orchard",
                2019,
                "hd",
                PartState::Missing,
                Some(running),
            )
            .await;
        let id = part_id.clone();
        self.store(move |c| {
            c.execute(
                "UPDATE part SET body = json_set(body, '$.release_dates.digital', '2019-06-01')
                 WHERE id = ?1",
                [&id],
            )?;
            want::set_part_state(c, &id, PartState::Available)?;
            let path = "Glass Orchard (2019)/Glass Orchard (2019).mkv";
            common::hold(c, &id, "films", path, 8 * GB, HD)?;
            Ok(())
        })
        .await;
        (want.title.id, part_id)
    }

    /// Copper Kettle season 1 of `count` hour-long episodes, all missing.
    async fn show(&self, count: u32) -> (TitleId, Vec<PartId>) {
        let episodes: Vec<(u32, u32)> = (1..=count).map(|number| (1, number)).collect();
        let want = (self.world)
            .matched_show("Copper Kettle", 2024, "hd", &episodes, Some(60))
            .await;
        let id = want.title.id.clone();
        let parts = self
            .store(move |c| Ok(want::parts(c, &id)?.into_iter().map(|p| p.id).collect()))
            .await;
        (want.title.id, parts)
    }

    /// `parts` held by one adopted 1080p file at `path`, 3 GB for each.
    async fn hold_episodes(&self, parts: &[PartId], path: &'static str) {
        let parts = parts.to_vec();
        self.store(move |c| {
            for part in &parts {
                want::set_part_state(c, part, PartState::Available)?;
                common::hold(c, part, "shows", path, 3 * GB * parts.len() as u64, HD)?;
            }
            Ok(())
        })
        .await;
    }

    async fn store<T: Send + 'static>(
        &self,
        call: impl FnOnce(&mut rusqlite::Connection) -> Result<T, bowerbird_store::StoreError>
        + Send
        + 'static,
    ) -> T {
        self.world.store.call(call).await.unwrap()
    }

    /// The comparison each reader serves once the Title's search decides: the Job's judged
    /// step, the pick list given `list_input`, and `release_explain` given the Title.
    async fn served(&self, title_id: &TitleId, list_input: Value) -> Served {
        let mut registry = self.world.registry_with(&self.profiles, &self.engine);
        bowerbird_rules::register(
            &mut registry,
            &self.profiles,
            (
                bowerbird_wants::testing::default_languages(),
                self.engine.place_unchecked_of(),
            ),
            want::title_of(self.world.store.clone()),
            self.engine.decide_of(),
        )
        .unwrap();
        let call = async |operation: &str, input: Value| {
            let context = CallContext {
                caller: Caller::User(UserId::generate()),
            };
            (registry.call(context, operation, input).await)
                .unwrap_or_else(|error| panic!("{operation}: {}", error.message))
        };
        let list = call("release_list", list_input).await;
        self.engine.tick_at(common::now()).await.unwrap();
        let jobs = call("job_list", json!({})).await;
        let name = self.offered.name.as_str();
        let mut step = None;
        for job in jobs["items"].as_array().unwrap() {
            let got = call("job_get", json!({"job_id": job["id"]})).await;
            step = step.or_else(|| {
                (got["steps"].as_array().unwrap().iter())
                    .find(|step| step["release_name"] == name && step["detail"]["name"] == "judged")
                    .cloned()
            });
        }
        let step = step.unwrap_or_else(|| panic!("{name} not judged: {jobs:#}"));
        let listed = (list["releases"].as_array().unwrap().iter())
            .find(|row| row["name"] == name)
            .unwrap_or_else(|| panic!("{name} not listed: {list:#}"))
            .clone();
        let explained = call(
            "release_explain",
            json!({
                "profile_id": "hd", "title_id": title_id,
                "releases": [{ "name": name, "bytes": self.offered.bytes }],
            }),
        )
        .await;
        Served {
            step: step["detail"]["compared"][0].clone(),
            listed: listed["compared"][0].clone(),
            explained: explained["releases"][0]["upgrade"].clone(),
        }
    }
}

/// The comparison each reader serves.
struct Served {
    step: Value,
    listed: Value,
    explained: Value,
}

impl Served {
    /// Every reader serves `reason` and the same comparison: `release_explain` names no
    /// Tracker for the Release, which no Tracker listed there.
    fn agree(&self, reason: &str) {
        let unlisted = |compared: &Value| {
            let mut compared = compared.clone();
            compared["release"]["tracker"] = Value::Null;
            compared
        };
        assert_eq!(self.step["reason"], reason, "{:#}", self.step);
        for (reader, compared) in [
            ("the pick list", &self.listed),
            ("release_explain", &self.explained),
        ] {
            assert_eq!(unlisted(compared), unlisted(&self.step), "{reader}");
        }
    }
}

/// A person picked the held film's Release: nothing betters it, in every reader.
///
/// Mutation: `explained` reading every file as not picked: `release_explain` reads
/// `level_up`.
#[tokio::test]
async fn a_picked_films_file_reads_picked_in_every_reader() {
    let case = Case::new("Glass.Orchard.2019.2160p.WEB-DL-GRP", 20 * GB);
    let (title_id, part_id) = case.film(120).await;
    case.engine.search_title(title_id.clone()).await.unwrap();
    // After the ask, which forgets picks.
    case.store(move |c| want::set_picked(c, &[part_id], true))
        .await;
    let served = case
        .served(&title_id, json!({ "title_id": title_id }))
        .await;
    served.agree("picked");
}

/// A Locked Title keeps its held episode: a double episode over it and a missing
/// one reads `locked` in every reader.
///
/// Mutation: `explained` reading the Title with `locked` off: `release_explain`
/// reads `level_up`.
#[tokio::test]
async fn a_locked_titles_held_episode_reads_locked_in_every_reader() {
    let case = Case::new("Copper.Kettle.S01E01E02.2160p.WEB-DL-GRP", 20 * GB);
    let (title_id, parts) = case.show(2).await;
    let path = "Copper Kettle/Season 01/Copper Kettle - S01E02.mkv";
    case.hold_episodes(&parts[1..], path).await;
    let id = title_id.clone();
    case.store(move |c| want::set_locked_in(c, &id, true)).await;
    // Searches E01 alone: E02's file wants nothing better.
    case.engine.search_title(title_id.clone()).await.unwrap();
    let list = json!({ "title_id": title_id, "season": 1 });
    case.served(&title_id, list).await.agree("locked");
}

/// One file holds E02 and E03: a double episode of E01 and E02 would leave E03 without it,
/// so it reads `file_shared` in every reader.
///
/// Mutation: `explained` judging with an empty `sharing`: `release_explain` reads
/// `level_up`.
#[tokio::test]
async fn a_file_shared_with_an_episode_the_release_leaves_reads_file_shared_in_every_reader() {
    let case = Case::new("Copper.Kettle.S01E01E02.2160p.WEB-DL-GRP", 20 * GB);
    let (title_id, parts) = case.show(3).await;
    let path = "Copper Kettle/Season 01/Copper Kettle - S01E02-E03.mkv";
    case.hold_episodes(&parts[1..], path).await;
    case.engine.search_title(title_id.clone()).await.unwrap();
    let list = json!({ "title_id": title_id, "season": 1 });
    case.served(&title_id, list).await.agree("file_shared");
}

/// A film of 90 minutes: the Release is measured over the stored running time, not an
/// assumed 2 hours, in every reader.
///
/// Mutation: `explained` reading no stored running time: `release_explain` reads 9 GB/h.
#[tokio::test]
async fn a_release_is_measured_over_the_films_stored_running_time_in_every_reader() {
    let case = Case::new("Glass.Orchard.2019.2160p.WEB-DL-GRP", 18 * GB);
    let (title_id, _) = case.film(90).await;
    case.engine.search_title(title_id.clone()).await.unwrap();
    let served = case
        .served(&title_id, json!({ "title_id": title_id }))
        .await;
    served.agree("level_up");
    assert_eq!(served.explained["release"]["bytes_per_hour"], 12 * GB);
}

/// A film placed from a Tracker's Release: every reader names that Tracker on the held side
/// and says whether it is preferred.
///
/// Mutation: `Offered::trackers` leaving the held Tracker out: the `tracker` check fails.
#[tokio::test]
async fn a_placed_files_tracker_is_on_the_held_side_in_every_reader() {
    let case = Case::new("Glass.Orchard.2019.2160p.WEB-DL-GRP", 20 * GB);
    let (want, part_id) = (case.world)
        .matched_film("Glass Orchard", 2019, "hd", PartState::Missing, Some(120))
        .await;
    let id = part_id.clone();
    case.store(move |c| {
        c.execute(
            "UPDATE part SET body = json_set(body, '$.release_dates.digital', '2019-06-01')
             WHERE id = ?1",
            [&id],
        )?;
        want::set_part_state(c, &id, PartState::Available)?;
        let placed = NewMediaFile {
            part_id: id.clone(),
            media_path_id: MediaPathId::new("films"),
            path: LibraryPath::new("Glass Orchard (2019)/Glass Orchard (2019).mkv"),
            bytes: 8 * GB,
            quality: serde_json::from_str(HD)?,
            revision: Revision::default(),
            unchecked: None,
            judged_bytes: None,
            header: Default::default(),
            tracks: None,
            piece: None,
        };
        let release = common::release_from("fake", "Glass.Orchard.2019.1080p.WEB-DL-OLD");
        media_file::record_placed(c, &placed, &release)?;
        Ok(())
    })
    .await;
    let title_id = want.title.id;
    case.engine.search_title(title_id.clone()).await.unwrap();
    let served = case
        .served(&title_id, json!({ "title_id": title_id }))
        .await;
    served.agree("level_up");
    let held = &served.explained["held"];
    assert_eq!(held["tracker"], "fake");
    assert_eq!(
        held["preferred"],
        Value::Null,
        "written by no reader since #2657"
    );
}
