//! A show brought in from a Sonarr whose quality profile has upgrades off (#1780): never
//! upgraded here, while its missing episodes are still fetched under the mapped Profile.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

mod common;

use std::sync::Arc;

use bowerbird_core::fake::{FakeFeed, FakeMetadataSource};
use bowerbird_core::id::{MediaPathId, PartId, ProfileId};
use bowerbird_core::plugin::{PartMetadata, ReleaseDates, ShowStatus, TitleMetadata};
use bowerbird_core::{
    CallContext, Caller, ExternalIds, Kind, LibraryPath, PartNumber, Registry, Release,
};
use bowerbird_engine::{Engine, Plugins};
use bowerbird_import::{
    EpisodeMonitoring, FoundFile, Mapped, SeasonMonitoring, ShowMonitoring, SourceItem, Upgrades,
    import_item,
};
use bowerbird_wants::want;
use common::{World, now};
use serde_json::json;

const TVDB: u64 = 900_037;
const HOUR: i64 = 3600;
const PACK: &str = "Ember.Cove.S01.2160p.WEB-DL-X";
const SINGLE: &str = "Ember.Cove.S01E01.2160p.WEB-DL-X";

/// Ember Cove, still running: season 1 of three episodes.
fn metadata() -> Arc<FakeMetadataSource> {
    let episode = |number| PartMetadata {
        season: Some(1),
        number: Some(number),
        release_dates: ReleaseDates {
            air: Some("2024-03-01".into()),
            ..ReleaseDates::default()
        },
        ..PartMetadata::default()
    };
    Arc::new(FakeMetadataSource {
        titles: vec![TitleMetadata {
            kind: Kind::Show,
            status: Some(ShowStatus::Continuing),
            name: "Ember Cove".into(),
            year: Some(2024),
            ids: ExternalIds {
                tvdb_id: Some(TVDB),
                ..ExternalIds::default()
            },
            parts: (1..=3).map(episode).collect(),
            poster: None,
            aliases: Vec::new(),
            original_name: None,
            overview: None,
            facts: Default::default(),
            orders: Vec::new(),
        }],
    })
}

/// As Sonarr lists it: every episode and new seasons monitored, those of `held` with a file.
fn sonarr_item(held: &[u32]) -> SourceItem {
    let episodes = (1..=3).map(|number| EpisodeMonitoring {
        number,
        monitored: true,
        has_file: held.contains(&number),
    });
    SourceItem {
        kind: Kind::Show,
        name: "Ember Cove".into(),
        year: Some(2024),
        ids: ExternalIds {
            tvdb_id: Some(TVDB),
            ..ExternalIds::default()
        },
        monitored: true,
        show: Some(ShowMonitoring {
            seasons: vec![SeasonMonitoring {
                number: 1,
                monitored: true,
                episodes: episodes.collect(),
            }],
            follow: true,
        }),
        files: Vec::new(),
        tags: Vec::new(),
        root_folder: None,
        media_path_id: None,
        quality_profile: None,
    }
}

struct Harness {
    world: World,
    engine: Engine,
    registry: Registry,
    held: Vec<u32>,
}

impl Harness {
    /// Episodes `held` on disk at 1080p, under a Profile that wants 2160p; every search finds
    /// `found`.
    fn new(held: &[u32], found: &[&str]) -> Self {
        let world = World::new();
        let found = found.iter().map(|name| Release {
            bytes: None,
            ..common::release_from("tracker", name)
        });
        let tracker = FakeFeed::finding(found.collect());
        let profiles = common::profiles(json!({
            "uhd": {
                "levels": [{ "resolution": "2160p" }, { "resolution": "1080p" }],
                "choose_after": "0s",
            },
        }));
        let plugins = Plugins {
            metadata_source: metadata(),
            indexers: common::indexers(vec![("tracker", tracker)]),
            profiles: profiles.clone(),
            ..world.plugins()
        };
        let engine = world.engine(world.settings(), plugins);
        let registry = world.registry_with(&profiles, &engine);
        Self {
            world,
            engine,
            registry,
            held: held.to_vec(),
        }
    }

    /// An Import run with the source's upgrades switch at `upgrades`.
    async fn import(&self, upgrades: Upgrades) {
        let mut found = Vec::new();
        for &number in &self.held {
            let path = format!("Ember Cove/Season 1/Ember.Cove.S01E0{number}.1080p.WEB-DL-GRP.mkv");
            let on_disk = self.world.path("films").join(&path);
            std::fs::create_dir_all(on_disk.parent().unwrap()).unwrap();
            std::fs::write(&on_disk, b"video").unwrap();
            found.push(FoundFile {
                media_path_id: MediaPathId::new("films"),
                path: LibraryPath::new(path),
                bytes: 5,
                episodes: vec![PartNumber { season: 1, number }],
            });
        }
        let item = sonarr_item(&self.held);
        self.world
            .store
            .call(move |connection| {
                let transaction = connection.transaction()?;
                let profile_id = ProfileId::new("uhd");
                let brought = import_item(
                    &transaction,
                    &item,
                    &found,
                    &[],
                    Mapped {
                        profile_id: &profile_id,
                        upgrades,
                    },
                    Some("local"),
                )?;
                transaction.commit()?;
                Ok(brought)
            })
            .await
            .unwrap();
    }

    /// The engine at the backlog search's spacing for `hours` from `start`.
    async fn run(&self, start: i64, hours: i64) {
        for at in (0..hours * HOUR).step_by(15 * 60) {
            self.engine.pace_at(start + at).await;
            self.engine.tick_at(start + at).await.unwrap();
        }
    }

    fn taken(&self) -> Vec<String> {
        let added = self.world.client.added().into_iter();
        added.map(|release| release.name).collect()
    }

    /// The episode numbers the Job that took `release` holds.
    async fn held_by(&self, release: &str) -> Vec<u32> {
        let release = release.to_owned();
        let mut held: Vec<u32> = self
            .world
            .store
            .call(move |c| {
                let mut statement = c.prepare(
                    "SELECT job_part.part_id FROM job_part JOIN job ON job.id = job_part.job_id
                     WHERE json_extract(job.body, '$.release.name') = ?1",
                )?;
                let rows = statement.query_map([release], |r| r.get::<_, PartId>(0))?;
                let mut numbers = Vec::new();
                for id in rows {
                    numbers.extend(want::part(c, &id?)?.number);
                }
                Ok(numbers)
            })
            .await
            .unwrap();
        held.sort_unstable();
        held
    }

    /// Each Job of the show by its state and its last step's reason.
    async fn jobs(&self) -> Vec<(String, Option<String>)> {
        self.world
            .store
            .call(|c| {
                let mut statement = c.prepare(
                    "SELECT json_extract(job.body, '$.state'),
                         (SELECT json_extract(step.body, '$.reason') FROM step_result step
                          WHERE step.job_id = job.id ORDER BY step.rowid DESC LIMIT 1)
                     FROM job ORDER BY job.rowid",
                )?;
                let rows = statement.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
                Ok(rows.collect::<Result<Vec<_>, _>>()?)
            })
            .await
            .unwrap()
    }

    async fn want_search(&self) {
        let title_id = self
            .world
            .store
            .call(|c| {
                let ids = ExternalIds {
                    tvdb_id: Some(TVDB),
                    ..ExternalIds::default()
                };
                Ok(want::find(c, Kind::Show, "-", None, &ids)?.unwrap().id)
            })
            .await
            .unwrap();
        let caller = Caller::User(bowerbird_core::id::UserId::generate());
        let context = CallContext { caller };
        let input = json!({ "title_id": title_id });
        self.registry
            .call(context, "want_search", input)
            .await
            .unwrap();
    }
}

/// Mutation: Decide's never-upgrade refusal dropped: the pack holds episode 1 too.
#[tokio::test(start_paused = true)]
async fn a_show_its_source_does_not_upgrade_takes_a_pack_only_for_what_is_missing() {
    let h = Harness::new(&[1], &[PACK]);
    h.import(Upgrades::Off).await;
    h.run(now(), 6).await;
    assert_eq!(h.taken(), [PACK]);
    assert_eq!(h.held_by(PACK).await, [2, 3], "episode 1 keeps its file");
}

#[tokio::test(start_paused = true)]
async fn the_same_show_its_source_upgrades_takes_the_pack_for_every_episode() {
    let h = Harness::new(&[1], &[PACK]);
    h.import(Upgrades::On).await;
    h.run(now(), 6).await;
    assert_eq!(h.taken(), [PACK]);
    assert_eq!(h.held_by(PACK).await, [1, 2, 3]);
}

/// Mutation: `want::available` without its never-upgrade filter: the backlog search starts a Job;
/// `looks_for_better` without it: `want_search` does.
#[tokio::test(start_paused = true)]
async fn a_held_show_its_source_does_not_upgrade_is_never_searched() {
    let h = Harness::new(&[1, 2, 3], &[SINGLE]);
    h.import(Upgrades::Off).await;
    h.run(now(), 24).await;
    assert_eq!(h.jobs().await, [], "the backlog search");
    h.want_search().await;
    assert_eq!(h.jobs().await, [], "an ask");
}

/// An upgrade running when the next Import finds upgrades off ends as any Job whose Parts are
/// no longer wanted, and lets go of its Download.
/// Mutation: `stop_reason` without its never-upgrade arm: the Job keeps running.
#[tokio::test(start_paused = true)]
async fn an_upgrade_running_when_the_source_turns_upgrades_off_ends() {
    let h = Harness::new(&[1, 2, 3], &[SINGLE]);
    h.import(Upgrades::On).await;
    h.run(now(), 6).await;
    assert_eq!(h.taken(), [SINGLE], "upgrading");
    assert_eq!(h.jobs().await[0].0, "running");

    h.import(Upgrades::Off).await;
    h.run(now() + 6 * HOUR, 1).await;
    let jobs = h.jobs().await;
    let ended = (
        "canceled".into(),
        Some("no Part it holds is wanted any more".into()),
    );
    assert_eq!(jobs[0], ended, "{jobs:?}");
    assert!(jobs.iter().all(|(state, _)| state != "running"), "{jobs:?}");
    assert_eq!(h.world.client.removed().len(), 1, "its Download let go");
}
