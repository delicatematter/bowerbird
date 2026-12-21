//! Choosing among Releases as docs/architecture/choosing.md says, by its examples: each
//! through the Feed and through a search, on a clock the tests move.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

mod common;

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use bowerbird_core::fake::{FakeFeed, PAGE};
use bowerbird_core::id::{IndexerId, PartId, ProfileId, ReleaseId, TitleId};
use bowerbird_core::plugin::{
    ClientDownloadId, Color, Container, ContainerReader, DownloadFigures, DownloadFile,
    DownloadState, FeedPage, FetchedLink, IndexerProtocol, PageToken, Picture, ReadFailure,
    SearchQuery,
};
use bowerbird_core::{
    ErrorKind, Kind, OperationError, Release, Span, Title, Want, WantDetail, WantState, date,
};
use bowerbird_engine::{Engine, EngineSettings, Indexers, Plugins};
use bowerbird_library::media_file;
use bowerbird_wants::want;
use common::{WEEK, World, now};
use futures::FutureExt as _;
use futures::future::BoxFuture;
use serde_json::{Value, json};
use tokio::sync::Notify;

const MINUTE: i64 = 60;
const HOUR: i64 = 3600;
const GB: u64 = 1_000_000_000;

/// choosing.md's Level: a two-hour film meets it at 20 to 60 GB, on target at 32 to 48.
fn uhd() -> Value {
    json!({"resolution": "2160p", "min": "10GB/h", "max": "30GB/h",
           "target": "20GB/h"})
}

/// A Profile at the default tolerance.
fn profile(levels: Value) -> Value {
    json!({"levels": levels})
}

/// `Dune.S01E01.2160p.BluRay-{group}` of `gb` GB, published at `at`.
fn offer(group: &str, resolution: &str, gb: u64, at: i64) -> Release {
    offer_bytes(group, resolution, gb * GB, at)
}

fn offer_bytes(group: &str, resolution: &str, bytes: u64, at: i64) -> Release {
    Release {
        bytes: Some(bytes),
        published_at: Some(date::timestamp(at)),
        ..common::release_from(
            "tracker",
            &format!("Dune.S01E01.{resolution}.BluRay.x265-{group}"),
        )
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Way {
    /// Releases arrive by the Feed alone.
    Feed,
    /// Releases are found by searching for the Title.
    Search,
}

struct Harness {
    world: World,
    /// Its Feed is everything published so far, and every search finds all of it.
    tracker: Arc<FakeFeed>,
    /// The tracker alone unless a test sets others, then [`Harness::restart`]s.
    indexers: Arc<Indexers>,
    /// Profiles by id; Dune has `p`.
    profiles: Value,
    wait_for_better: Span,
    engine: Engine,
    title_id: TitleId,
    way: Way,
}

impl std::ops::Deref for Harness {
    type Target = World;

    fn deref(&self) -> &World {
        &self.world
    }
}

impl Harness {
    /// Searches for one episode; a season search, which another rule may add, is not one.
    fn episode_searches(&self) -> usize {
        (self.tracker.queries().iter())
            .filter(|query| query.number.is_some())
            .count()
    }

    async fn new(way: Way, profile: Value) -> Self {
        Self::with_profiles(way, json!({ "p": profile })).await
    }

    async fn with_profiles(way: Way, profiles: Value) -> Self {
        let world = World::new();
        let tracker = FakeFeed::new(true);
        let indexers = common::indexers(vec![("tracker", tracker.clone())]);
        let wait_for_better = Span::hours(1);
        let engine = engine(&world, &indexers, &profiles, wait_for_better);
        // One two-hour episode of a running show, so its Want stays open once it is held:
        // only an open Want chases a better copy within a Level.
        let want = world
            .matched_show("Dune", 2021, "p", &[(1, 1)], Some(120))
            .await;
        Self {
            world,
            tracker,
            indexers,
            profiles,
            wait_for_better,
            engine,
            title_id: want.title.id,
            way,
        }
    }

    /// `scoring.wait_for_better` saved as `0s`, with a restart.
    fn at_once(mut self) -> Self {
        self.wait_for_better = Span::from_seconds(0);
        self.restart();
        self
    }

    /// A fresh Engine over the same store: a restart.
    fn restart(&mut self) {
        self.engine = engine(
            &self.world,
            &self.indexers,
            &self.profiles,
            self.wait_for_better,
        );
    }

    /// From here every placed video is read as Dune: checked, not only sized.
    fn read_containers(&mut self) {
        self.read_containers_as(Reads::DUNE);
    }

    /// From here every placed video is read as `reads`.
    fn read_containers_as(&mut self, reads: Reads) {
        self.engine = engine_with(
            &self.world,
            &self.indexers,
            &self.profiles,
            self.wait_for_better,
            Arc::new(reads),
        );
    }

    /// The episode's file on disk: `gb` GB of `resolution`.
    async fn hold(&self, resolution: &str, gb: u64) {
        self.hold_bytes(resolution, gb * GB).await;
    }

    async fn hold_bytes(&self, resolution: &str, bytes: u64) {
        let quality = json!({"source": "blu_ray", "resolution": resolution});
        self.hold_quality(quality, bytes).await;
    }

    /// The episode's file on disk, `gb` GB of 2160p web: `hdr` as its record holds it, and
    /// `read` when a scan has read its headers, which gave its picture and stated its color.
    async fn hold_2160p(&self, gb: u64, hdr: Option<&str>, read: bool) {
        let quality = json!({"source": "web_dl", "resolution": "2160p", "hdr": hdr});
        self.hold_quality(quality, gb * GB).await;
        if read {
            self.headers_read(true).await;
        }
    }

    /// A scan read the held file's headers: they gave its picture, and stated its color
    /// when `stated`.
    async fn headers_read(&self, stated: bool) {
        self.store
            .call(move |c| {
                c.execute(
                    "UPDATE media_file SET body = json_set(body,
                         '$.headers_read', json_object('version', '0.1.0', 'color_stated', json(?1)),
                         '$.width', 3840, '$.height', 1600)",
                    [stated.to_string()],
                )?;
                Ok(())
            })
            .await
            .unwrap();
    }

    /// A scan tried the held file's headers and the read failed: no Header.
    async fn read_failed(&self) {
        self.store
            .call(|c| {
                c.execute(
                    "UPDATE media_file SET body = json_set(body, '$.read_failed', json('true'))",
                    [],
                )?;
                Ok(())
            })
            .await
            .unwrap();
    }

    async fn hold_quality(&self, quality: Value, bytes: u64) {
        let quality = quality.to_string();
        // On disk too, or the Guard takes the empty Media path for a drive not mounted.
        let film = self.path("films/Dune (2021)/Dune (2021).mkv");
        std::fs::create_dir_all(film.parent().unwrap()).unwrap();
        std::fs::write(&film, b"").unwrap();
        self.store
            .call(move |c| {
                c.execute(
                    "UPDATE part SET body = json_set(body, '$.state', 'available')",
                    [],
                )?;
                let part: PartId = c.query_row("SELECT id FROM part", [], |row| row.get(0))?;
                let held = media_file::live(c, &part)?;
                let path = "Dune (2021)/Dune (2021).mkv";
                let id = common::hold(c, &part, "films", path, bytes, &quality)?;
                for old in held.iter().filter(|old| old.id != id) {
                    media_file::replace(c, &old.id, &id)?;
                }
                Ok(())
            })
            .await
            .unwrap();
    }

    /// Releases published at `now`, then the worker at `now`: a Feed poll or a search,
    /// and every Job as far as it goes.
    async fn at(&self, now: i64, releases: Vec<Release>) {
        let new = !releases.is_empty();
        self.tracker.publish(releases);
        self.tracker.find(self.tracker.feed.lock().unwrap().clone());
        match self.way {
            Way::Feed => {
                self.engine.follow(now).await;
            }
            Way::Search if new => {
                // A Part already in a Job is not searched again; that is no failure here.
                let _ = self.engine.search_title(self.title_id.clone()).await;
            }
            Way::Search => {}
        }
        self.tick(now).await;
    }

    async fn tick(&self, now: i64) {
        self.engine.tick_at(now).await.unwrap();
        self.engine.tick_at(now).await.unwrap();
    }

    /// The names sent to the download client, in order.
    fn taken(&self) -> Vec<String> {
        self.client
            .added()
            .into_iter()
            .map(|release| release.name)
            .collect()
    }

    /// Places the last download, `gb` GB.
    async fn place(&self, now: i64, gb: u64) {
        self.complete(now, gb).await;
        assert_eq!(self.jobs("succeeded").await, 1, "placed");
    }

    /// Completes the last download, `gb` GB, then the worker at `now`.
    async fn complete(&self, now: i64, gb: u64) {
        self.finish(gb);
        self.tick(now).await;
    }

    /// The client finishes the last download, `gb` GB.
    fn finish(&self, gb: u64) {
        self.placer.report(gb * GB);
        let n = self.client.added().len();
        self.client.complete(
            &ClientDownloadId::new(format!("fake-{n}")),
            vec![DownloadFile {
                path: PathBuf::from("/downloads/Dune/dune.mkv"),
                bytes: gb * GB,
            }],
        );
    }

    async fn jobs(&self, state: &str) -> i64 {
        let state = state.to_owned();
        self.store
            .call(move |c| {
                Ok(c.query_row(
                    "SELECT count(*) FROM job WHERE json_extract(body, '$.state') = ?1",
                    [state],
                    |r| r.get(0),
                )?)
            })
            .await
            .unwrap()
    }

    /// Places the last download: a `gb` GB film beside a `sample` GB sample.
    async fn place_with_sample(&self, now: i64, gb: u64, sample: u64) {
        self.placer.report(gb * GB);
        let n = self.client.added().len();
        self.client.complete(
            &ClientDownloadId::new(format!("fake-{n}")),
            vec![
                DownloadFile {
                    path: PathBuf::from("/downloads/Dune/dune.mkv"),
                    bytes: gb * GB,
                },
                DownloadFile {
                    path: PathBuf::from("/downloads/Dune/sample.mkv"),
                    bytes: sample * GB,
                },
            ],
        );
        self.tick(now).await;
    }

    /// The episode's file as `title_get` judges it: its `level` and `wants_better`.
    async fn judged(&self) -> (Value, Value) {
        let got = self
            .call(
                "title_get",
                json!({ "title_id": self.title_id, "seasons": [1] }),
            )
            .await
            .unwrap();
        let file = &got["media_files"][0];
        (file["level"].clone(), file["wants_better"].clone())
    }

    /// The episode's file as `title_get` serves its HDR: `quality.hdr` and `hdr_unread`.
    async fn served_hdr(&self) -> (Value, Value) {
        let got = self
            .call(
                "title_get",
                json!({ "title_id": self.title_id, "seasons": [1] }),
            )
            .await
            .unwrap();
        let file = &got["media_files"][0];
        (file["quality"]["hdr"].clone(), file["hdr_unread"].clone())
    }

    /// When the choosing Job chooses, Unix seconds.
    async fn choose_at(&self) -> Option<i64> {
        self.store
            .call(|c| {
                Ok(c.query_row(
                    "SELECT max(unixepoch(json_extract(body, '$.choose_at'))) FROM job
                     WHERE json_extract(body, '$.state') = 'running'",
                    [],
                    |r| r.get(0),
                )?)
            })
            .await
            .unwrap()
    }

    async fn collected(&self) -> i64 {
        self.store
            .call(|c| Ok(c.query_row("SELECT count(*) FROM collected_release", [], |r| r.get(0))?))
            .await
            .unwrap()
    }

    /// `want_set` to `profile_id`, as the Want page does; the Want it answers.
    async fn set_profile(&self, profile_id: &str) -> Want {
        let want_id: String = self
            .store
            .call(|c| {
                Ok(c.query_row(
                    "SELECT json_extract(payload, '$.want.id') FROM event
                     WHERE name = 'want_added'",
                    [],
                    |r| r.get(0),
                )?)
            })
            .await
            .unwrap();
        let mut registry = bowerbird_core::Registry::default();
        bowerbird_engine::register(&mut registry, &self.engine, &self.store).unwrap();
        let context = bowerbird_core::CallContext {
            caller: bowerbird_core::Caller::User(bowerbird_core::id::UserId::generate()),
        };
        let input = json!({ "want_id": want_id, "profile_id": profile_id });
        let output = registry.call(context, "want_set", input).await.unwrap();
        serde_json::from_value(output["want"].clone()).unwrap()
    }

    /// An operation, as a page calls it.
    async fn call(
        &self,
        name: &str,
        input: Value,
    ) -> Result<Value, bowerbird_core::OperationError> {
        let caller = bowerbird_core::Caller::User(bowerbird_core::id::UserId::generate());
        self.call_as(caller, name, input).await
    }

    /// An operation, as `caller` calls it.
    async fn call_as(
        &self,
        caller: bowerbird_core::Caller,
        name: &str,
        input: Value,
    ) -> Result<Value, bowerbird_core::OperationError> {
        let mut registry = bowerbird_core::Registry::default();
        bowerbird_engine::register(&mut registry, &self.engine, &self.store).unwrap();
        bowerbird_wants::register(
            &mut registry,
            &self.store,
            &self.bus,
            &common::profiles(self.profiles.clone()),
            self.library_config.config(),
            &self.engine.served(),
            &bowerbird_engine::tracker_order_of(self.indexers.clone()),
            &bowerbird_wants::testing::default_languages(),
            &self.engine.ask_again_of(),
            &self.engine.match_at_of(),
            &self.engine.search_at_of(),
            &bowerbird_library::media_file::adopt_kept_of(self.library_config.clone()),
            &self.engine.pick_of(),
            &bowerbird_wants::testing::no_remove_refused(),
        )
        .unwrap();
        let context = bowerbird_core::CallContext { caller };
        registry.call(context, name, input).await
    }

    /// `title_set` to `profile_id`, as the Title page does; its answer.
    async fn set_title_profile(&self, profile_id: &str) -> Value {
        let input = json!({ "title_id": self.title_id, "profile_id": profile_id });
        self.call("title_set", input).await.unwrap()
    }

    /// How many `name` Events are logged.
    async fn events(&self, name: &'static str) -> i64 {
        self.store
            .call(move |c| {
                Ok(
                    c.query_row("SELECT count(*) FROM event WHERE name = ?1", [name], |r| {
                        r.get(0)
                    })?,
                )
            })
            .await
            .unwrap()
    }

    /// What the last `title_changed`, or `want_changed` of a Title with a Want, says the
    /// change did.
    async fn last_title_change(&self) -> Option<String> {
        self.store
            .call(|c| {
                Ok(c.query_row(
                    "SELECT json_extract(payload, '$.change') FROM event
                     WHERE name IN ('title_changed', 'want_changed') ORDER BY seq DESC LIMIT 1",
                    [],
                    |r| r.get(0),
                )?)
            })
            .await
            .unwrap()
    }

    /// Dune held as `gb` GB of 720p, its Want open: the show may return.
    async fn held_720p(&self, gb: u64) {
        self.hold("720p", gb).await;
        self.tick(now()).await;
        assert_eq!(self.want_state().await, Some(WantState::MayReturn), "open");
    }

    /// Dune held as `gb` GB of 720p, its Want done: its Scope takes no new episodes.
    async fn done_720p(&self, gb: u64) {
        self.hold("720p", gb).await;
        self.fulfill().await;
    }

    /// The Want done: its Scope takes no new episodes.
    async fn fulfill(&self) {
        let title_id = self.title_id.clone();
        self.store
            .call(move |c| {
                c.execute(
                    "UPDATE want SET body = json_set(body, '$.future', json('false'))",
                    [],
                )?;
                want::fulfill(c, &title_id)?;
                Ok(())
            })
            .await
            .unwrap();
        assert_eq!(self.want_state().await, Some(WantState::Available), "done");
    }

    /// `locked` is refused while the Title has a Want.
    async fn cancel_want(&self) {
        let title_id = self.title_id.clone();
        let want = self.store.call(move |c| want::of_title(c, &title_id));
        let id = want.await.unwrap().unwrap().id;
        self.call("want_cancel", json!({ "want_id": id }))
            .await
            .unwrap();
    }

    async fn want_state(&self) -> Option<WantState> {
        let title_id = self.title_id.clone();
        let want = self
            .store
            .call(move |c| want::of_title(c, &title_id))
            .await
            .unwrap();
        want.map(|want| want.state)
    }

    /// What the last `want_changed` says the change did.
    async fn last_change(&self) -> String {
        self.store
            .call(|c| {
                Ok(c.query_row(
                    "SELECT json_extract(payload, '$.change') FROM event
                     WHERE name = 'want_changed' ORDER BY seq DESC LIMIT 1",
                    [],
                    |r| r.get(0),
                )?)
            })
            .await
            .unwrap()
    }

    /// The Want as its page shows it.
    async fn want(&self) -> WantDetail {
        let title_id = self.title_id.clone();
        let order_of = bowerbird_engine::tracker_order_of(self.indexers.clone());
        let profiles = common::profiles(self.profiles.clone());
        self.store
            .call(move |c| {
                let mut want = WantDetail::from(want::of_title(c, &title_id)?.unwrap());
                let languages = [bowerbird_core::Language::Original.into()];
                let wants = std::slice::from_mut(&mut want);
                want::with_choosing(c, &profiles, &order_of, &languages, wants)?;
                Ok(want)
            })
            .await
            .unwrap()
    }

    /// The Want's `searched_at`, as `want_get` gives it.
    async fn searched_at(&self) -> Option<String> {
        let mut want = self.want().await;
        self.store
            .call(move |c| {
                want::with_searched_at(c, &mut want)?;
                Ok(want.searched_at)
            })
            .await
            .unwrap()
    }
}

fn engine(
    world: &World,
    indexers: &Arc<Indexers>,
    profiles: &Value,
    wait_for_better: Span,
) -> Engine {
    engine_with(
        world,
        indexers,
        profiles,
        wait_for_better,
        world.plugins().container_reader,
    )
}

fn engine_with(
    world: &World,
    indexers: &Arc<Indexers>,
    profiles: &Value,
    wait_for_better: Span,
    container_reader: Arc<dyn ContainerReader>,
) -> Engine {
    let plugins = Plugins {
        indexers: indexers.clone(),
        profiles: common::profiles(profiles.clone()),
        container_reader,
        ..world.plugins()
    };
    let settings = EngineSettings {
        start_spacing_seconds: 0,
        ..world.settings()
    };
    let library = world.library_config.clone();
    world.engine_waiting(wait_for_better, world.mode, settings, plugins, library)
}

/// Every container runs `hours` with a `width` by `height` picture, its headers saying
/// `color`.
#[derive(Clone, Copy)]
struct Reads {
    hours: u64,
    width: u32,
    height: u32,
    color: Option<Color>,
}

impl Reads {
    /// A two-hour 2160p film.
    const DUNE: Self = Self {
        hours: 2,
        width: 3840,
        height: 1600,
        color: None,
    };
}

impl ContainerReader for Reads {
    fn read<'a>(
        &'a self,
        _: &'a std::path::Path,
    ) -> BoxFuture<'a, Result<Option<Container>, ReadFailure>> {
        let container = Container {
            duration: Some(Duration::from_secs(self.hours * HOUR as u64)),
            picture: Some(Picture {
                width: self.width,
                height: self.height,
            }),
            color: self.color,
            ..Container::default()
        };
        futures::future::ready(Ok(Some(container))).boxed()
    }
}

/// One example: what is held, the Releases by when they appear (seconds from the start),
/// and the group that is taken, if any. Run each way, the clock moving past every
/// Release's choosing.
async fn example(
    levels: Value,
    held: Option<(&str, u64)>,
    offers: &[(&str, &str, u64, i64)],
    taken: Option<&str>,
) {
    for way in [Way::Feed, Way::Search] {
        let h = Harness::new(way, profile(levels.clone())).await;
        if let Some((resolution, gb)) = held {
            h.hold(resolution, gb).await;
        }
        let start = now();
        let mut times: Vec<i64> = offers
            .iter()
            .flat_map(|&(.., at)| [at, at + 30 * MINUTE, at + HOUR + MINUTE, at + 2 * HOUR])
            .collect();
        times.sort_unstable();
        times.dedup();
        for at in times {
            let releases = offers
                .iter()
                .filter(|offered| offered.3 == at)
                .map(|&(group, resolution, gb, _)| offer(group, resolution, gb, start + at))
                .collect();
            h.at(start + at, releases).await;
        }
        let want: Vec<String> = taken
            .map(|group| {
                let (_, resolution, ..) = offers.iter().find(|o| o.0 == group).unwrap();
                format!("Dune.S01E01.{resolution}.BluRay.x265-{group}")
            })
            .into_iter()
            .collect();
        assert_eq!(h.taken(), want, "{way:?}: {offers:?}");
        assert_eq!(h.collected().await, 0, "{way:?}: nothing left collected");
    }
}

#[tokio::test]
async fn neither_on_target_at_the_same_distance_the_larger_wins() {
    example(
        json!([uhd()]),
        None,
        &[("A", "2160p", 30, 0), ("B", "2160p", 50, 0)],
        Some("B"),
    )
    .await;
}

#[tokio::test]
async fn on_target_beats_closer_to_nothing() {
    example(
        json!([uhd()]),
        None,
        &[("A", "2160p", 32, 0), ("B", "2160p", 50, 0)],
        Some("A"),
    )
    .await;
}

#[tokio::test]
async fn over_the_max_is_never_taken_however_long_the_wait() {
    example(
        json!([uhd()]),
        None,
        &[("A", "2160p", 120, 0), ("B", "2160p", 120, WEEK)],
        None,
    )
    .await;
}

#[tokio::test]
async fn over_the_max_then_one_that_meets_it_a_week_later() {
    example(
        json!([uhd()]),
        None,
        &[("A", "2160p", 120, 0), ("B", "2160p", 26, WEEK)],
        Some("B"),
    )
    .await;
}

/// A file on target, 900, against one nearer it, 950: 50 more, short of the upgrade threshold
/// (#2756).
#[tokio::test]
async fn a_file_on_target_is_kept_against_a_copy_scoring_50_more() {
    example(
        json!([uhd()]),
        Some(("2160p", 42)),
        &[("A", "2160p", 41, 0)],
        None,
    )
    .await;
}

#[tokio::test]
async fn a_file_off_target_is_replaced_by_one_on_target() {
    example(
        json!([uhd()]),
        Some(("2160p", 26)),
        &[("A", "2160p", 39, 0)],
        Some("A"),
    )
    .await;
}

/// #2657: off target, 500 betters 100 by more than the upgrade threshold.
#[tokio::test]
async fn nearer_the_target_by_the_margin_replaces_a_file_off_target() {
    example(
        json!([uhd()]),
        Some(("2160p", 22)),
        &[("A", "2160p", 30, 0)],
        Some("A"),
    )
    .await;
}

/// #2657: a 23 GB copy, 150, does not replace a 22 GB file, 100: 50 more, short of the
/// upgrade threshold of 100 (#2756).
///
/// Mutation: `Scoring::UPGRADE_THRESHOLD` 50: A replaces it.
#[tokio::test]
async fn a_copy_a_gigabyte_larger_replaces_nothing() {
    example(
        json!([uhd()]),
        Some(("2160p", 22)),
        &[("A", "2160p", 23, 0)],
        None,
    )
    .await;
}

#[tokio::test]
async fn a_higher_level_replaces_a_lower_once_choosing_time_passed() {
    let levels = json!([uhd(), {"resolution": "1080p", "min": "2.5GB/h",
                                "max": "10GB/h", "target": "5GB/h"}]);
    example(
        levels,
        Some(("1080p", 10)),
        &[("A", "2160p", 30, 0)],
        Some("A"),
    )
    .await;
}

/// `uhd` without its target: 20 to 60 GB for a two-hour film, the largest wins (#1005).
fn uhd_plain() -> Value {
    json!({"resolution": "2160p", "min": "10GB/h", "max": "30GB/h"})
}

#[tokio::test]
async fn without_a_target_the_largest_in_range_is_taken() {
    example(
        json!([uhd_plain()]),
        None,
        &[
            ("A", "2160p", 55, 0),
            ("B", "2160p", 26, 0),
            ("C", "2160p", 39, 0),
            ("D", "2160p", 61, 0),
        ],
        Some("A"),
    )
    .await;
}

/// No target: a larger copy scores no more, so it replaces nothing (#2756).
#[tokio::test]
async fn without_a_target_a_larger_copy_scoring_no_more_replaces_nothing() {
    example(
        json!([uhd_plain()]),
        Some(("2160p", 26)),
        &[("A", "2160p", 55, 0)],
        None,
    )
    .await;
}

/// #2106's Level: 1080p of 1.8 to 10 GB/h, with `target` when given. At a target of 5GB/h
/// and the default tolerance the band is 4 to 6 GB/h, 1 GB/h wide.
fn band_level(target: Option<&str>) -> Value {
    let mut level = json!({"resolution": "1080p", "min": "1.8GB/h", "max": "10GB/h"});
    if let Some(target) = target {
        level["target"] = json!(target);
    }
    json!([level])
}

/// The held episode's Want, for [`band_example`].
#[derive(Clone, Copy, Debug)]
enum Held {
    Open,
    Locked,
    Done,
    DoneLocked,
}

/// #2106: `held` and `offered` in tenths of a GB/h of the two-hour episode, and whether the
/// offer replaces the file; through the Feed and a search.
async fn band_example(target: Option<&str>, held: u64, offered: u64, kind: Held, replaced: bool) {
    let bytes = |tenths: u64| tenths * 2 * GB / 10;
    for way in [Way::Feed, Way::Search] {
        let h = Harness::new(way, profile(band_level(target))).await;
        h.hold_bytes("1080p", bytes(held)).await;
        match kind {
            Held::Open => {}
            Held::Locked => {
                let never = json!({ "title_id": h.title_id, "locked": true });
                h.call("title_set", never).await.unwrap();
            }
            Held::Done => h.fulfill().await,
            Held::DoneLocked => {
                let never = json!({ "title_id": h.title_id, "locked": true });
                h.call("title_set", never).await.unwrap();
                h.fulfill().await;
            }
        }
        let start = now();
        let release = offer_bytes("A", "1080p", bytes(offered), start);
        h.at(start, vec![release]).await;
        h.at(start + HOUR + MINUTE, vec![]).await;
        let taken: &[&str] = if replaced {
            &["Dune.S01E01.1080p.BluRay.x265-A"]
        } else {
            &[]
        };
        assert_eq!(h.taken(), taken, "{way:?} {kind:?}: {held} -> {offered}");
    }
}

#[tokio::test]
async fn a_file_inside_the_band_is_kept() {
    band_example(Some("5GB/h"), 53, 50, Held::Open, false).await;
}

#[tokio::test]
async fn a_release_nearer_the_target_by_more_than_the_band_replaces_the_file() {
    band_example(Some("5GB/h"), 20, 35, Held::Open, true).await;
}

#[tokio::test]
async fn a_release_nearer_by_less_than_the_band_replaces_nothing() {
    band_example(Some("5GB/h"), 30, 33, Held::Open, false).await;
}

#[tokio::test]
async fn a_file_above_the_band_is_replaced_by_a_smaller_one_nearer_the_target() {
    band_example(Some("5GB/h"), 90, 60, Held::Open, true).await;
}

#[tokio::test]
async fn without_a_target_a_larger_copy_scoring_the_same_is_kept() {
    band_example(None, 30, 80, Held::Open, false).await;
}

#[tokio::test]
async fn a_locked_titles_file_is_kept_though_a_release_is_a_band_nearer() {
    band_example(Some("5GB/h"), 20, 35, Held::Locked, false).await;
}

/// #2757: the smaller copy that replaces an open Want's file over its target.
#[tokio::test]
async fn a_locked_titles_file_is_kept_though_a_smaller_copy_is_on_target() {
    band_example(Some("5GB/h"), 90, 60, Held::Locked, false).await;
}

/// #2757: a higher Level replaces the file, unless the Title is Locked.
/// Mutation: `set_title_in` not storing Locked: the Locked run takes A too. Decide, the
/// wanting-better read and `kept_as_is!` each refuse it, so dropping one alone fails nothing.
#[tokio::test]
async fn a_locked_titles_file_is_kept_though_a_release_is_a_higher_level() {
    let hd = json!({"resolution": "1080p", "min": "2.5GB/h", "max": "10GB/h", "target": "5GB/h"});
    for locked in [false, true] {
        let h = Harness::new(Way::Feed, profile(json!([uhd(), hd]))).await;
        h.hold("1080p", 10).await;
        if locked {
            let set = json!({ "title_id": h.title_id, "locked": true });
            h.call("title_set", set).await.unwrap();
        }
        let start = now();
        h.at(start, vec![offer("A", "2160p", 30, start)]).await;
        h.at(start + HOUR + MINUTE, vec![]).await;
        let taken: &[&str] = if locked {
            &[]
        } else {
            &["Dune.S01E01.2160p.BluRay.x265-A"]
        };
        assert_eq!(h.taken(), taken, "locked {locked}");
    }
}

/// #2142: a done Want's file off target is not truly done: a Release a band nearer replaces
/// it, from the Feed and from a search, as for an open Want.
#[tokio::test]
async fn a_done_wants_file_off_target_is_replaced_from_a_feed_or_a_search() {
    band_example(Some("5GB/h"), 20, 35, Held::Done, true).await;
}

/// #2142: a done Want's file on target wants nothing better, so nothing is searched or
/// taken for it.
#[tokio::test]
async fn a_done_wants_file_on_target_is_kept() {
    band_example(Some("5GB/h"), 50, 54, Held::Done, false).await;
}

/// #2142: Locked still means no swap of any kind.
#[tokio::test]
async fn a_locked_done_titles_file_off_target_is_kept() {
    band_example(Some("5GB/h"), 20, 35, Held::DoneLocked, false).await;
}

/// A held Title collecting a same-Level upgrade whose Profile loses its target: the Job
/// ends with nothing taken, and the file reads Top.
#[tokio::test]
async fn a_target_cleared_while_collecting_an_upgrade_takes_nothing() {
    let profiles = json!({
        "p": profile(json!([uhd()])),
        "q": profile(json!([uhd_plain()])),
    });
    let h = Harness::with_profiles(Way::Feed, profiles).await;
    h.hold("2160p", 26).await;
    h.tick(now()).await;
    assert_eq!(h.judged().await, (json!(1), json!(true)), "off target");
    let start = now();
    h.at(start, vec![offer("A", "2160p", 39, start)]).await;
    assert_eq!(h.choose_at().await, Some(start + HOUR), "collecting");

    h.set_title_profile("q").await;
    h.tick(start + HOUR).await;
    assert_eq!(h.taken(), Vec::<String>::new());
    assert_eq!(h.jobs("running").await, 0);
    assert_eq!(
        h.last_title_change().await.as_deref(),
        Some("profile p → q · nothing collected fits"),
        "ends as any upgrade that finds nothing better"
    );
    let got = h
        .call(
            "title_get",
            json!({ "title_id": h.title_id, "seasons": [1] }),
        )
        .await
        .unwrap();
    assert_eq!(got["seasons"][0]["parts"][0]["state"], "available");
    assert_eq!(got["media_files"][0]["bytes"], json!(26 * GB), "kept");
    assert_eq!(h.judged().await, (json!(1), json!(false)), "Top");
}

/// A Feed's find for an open Want waits: nothing is chosen before `wait_for_better`, what
/// arrives meanwhile is weighed too, and the choice is counted from the first better Release.
#[tokio::test]
async fn it_collects_until_the_wait_ends_from_the_first_better_release() {
    let h = Harness::new(Way::Feed, profile(json!([uhd()]))).await;
    let start = now();
    h.at(start, vec![offer("A", "2160p", 30, start)]).await;
    assert_eq!(h.taken(), Vec::<String>::new());
    assert_eq!(h.choose_at().await, Some(start + HOUR));
    let later = start + 30 * MINUTE;
    h.at(later, vec![offer("B", "2160p", 40, later)]).await;
    assert_eq!(h.taken(), Vec::<String>::new());
    assert_eq!(h.choose_at().await, Some(start + HOUR), "not moved later");
    let want = h.want().await;
    let [choosing] = want.choosing.as_slice() else {
        panic!("{:?}", want.choosing);
    };
    assert_eq!(choosing.choose_at, date::timestamp(start + HOUR));
    assert_eq!(
        (choosing.releases, choosing.best.as_str(), choosing.level),
        (2, "Dune.S01E01.2160p.BluRay.x265-B", 1),
        "what the Want page shows"
    );
    h.at(start + HOUR - 1, Vec::new()).await;
    assert_eq!(h.taken(), Vec::<String>::new());
    h.at(start + HOUR, Vec::new()).await;
    assert_eq!(h.taken(), ["Dune.S01E01.2160p.BluRay.x265-B"]);
    assert_eq!(h.collected().await, 0);
}

#[tokio::test]
async fn no_wait_chooses_at_once() {
    for way in [Way::Feed, Way::Search] {
        let h = Harness::new(way, profile(json!([uhd()]))).await.at_once();
        let start = now();
        h.at(start, vec![offer("A", "2160p", 30, start)]).await;
        assert_eq!(h.taken(), ["Dune.S01E01.2160p.BluRay.x265-A"], "{way:?}");
    }
}

/// #1908: a pick takes the Part of a Job still choosing, which ends Taken over. `job_list`
/// names who picked, and the reason names no Job id.
/// Mutations: `take_from` writing no detail (no `taken_over`); `taken_over` naming no picker
/// (`by` null); the reason as before ("job job_… takes").
#[tokio::test]
async fn a_pick_takes_over_a_choosing_job_and_names_who_picked() {
    let h = Harness::new(Way::Feed, profile(json!([uhd()]))).await;
    let start = now();
    h.at(start, vec![offer("A", "2160p", 30, start)]).await;
    assert_eq!(h.choose_at().await, Some(start + HOUR), "choosing");
    let title_id = h.title_id.clone();
    let want_id = (h.store)
        .call(move |c| Ok(want::of_title(c, &title_id)?.unwrap().id))
        .await
        .unwrap();
    let ada = h.person("Ada").await;
    let picked = "Dune.S01E01.2160p.BluRay.x265-A";
    let input = json!({ "want_id": want_id, "release_name": picked });
    h.call_as(ada, "want_search", input).await.unwrap();

    let jobs = h.call("job_list", json!({})).await.unwrap();
    let items = jobs["items"].as_array().unwrap();
    let canceled: Vec<&Value> = (items.iter())
        .filter(|job| job["state"] == "canceled")
        .collect();
    let [taken] = canceled.as_slice() else {
        panic!("{jobs:#}");
    };
    let pick = items.iter().find(|job| job["picked"] == true).unwrap();
    assert_eq!(
        taken["taken_over"],
        json!({ "job_id": pick["id"], "picked": true, "by": { "name": "Ada", "removed": false } }),
        "{taken:#}"
    );
    let last = &taken["last_step"];
    assert_eq!(
        (&last["reason"], &last["release_name"]),
        (&json!("a pick takes S01E01"), &json!(picked)),
        "{last:#}"
    );
}

/// Adding a Want is the sign it is wanted now: the search on adding takes a Release
/// published a minute ago at once, with no wait (#1386).
#[tokio::test]
async fn a_want_added_takes_a_release_published_a_minute_ago_at_once() {
    let h = Harness::new(Way::Search, profile(json!([uhd()]))).await;
    let start = now();
    h.tracker
        .find(vec![offer("A", "2160p", 30, start - MINUTE)]);
    h.engine.pace_at(start).await;
    h.tick(start).await;
    assert_eq!(h.tracker.searches(), 1, "the search on adding");
    assert_eq!(h.taken(), ["Dune.S01E01.2160p.BluRay.x265-A"]);
    assert_eq!(h.collected().await, 0);
}

/// A search by hand ends a Feed's wait: it chooses at once among what was collected and what
/// it found (#1386).
#[tokio::test]
async fn a_search_by_hand_during_a_wait_chooses_at_once() {
    let h = Harness::new(Way::Feed, profile(json!([uhd()]))).await;
    let start = now();
    h.at(start, vec![offer("A", "2160p", 30, start)]).await;
    assert_eq!(h.choose_at().await, Some(start + HOUR), "the Feed's wait");
    h.tracker.find(vec![offer("B", "2160p", 40, start)]);

    let later = start + MINUTE;
    let answer = h
        .call("want_search", json!({ "title_id": h.title_id }))
        .await
        .unwrap();
    assert_eq!(answer["jobs"].as_array().map(Vec::len), Some(1), "{answer}");
    h.tick(later).await;
    assert_eq!(h.tracker.searches(), 1, "it searched");
    assert_eq!(h.taken(), ["Dune.S01E01.2160p.BluRay.x265-B"]);
    assert_eq!(h.collected().await, 0);
}

/// #1669: the search a person asks for during a Feed's wait finds a worse Release. The
/// Feed's Release is still judged with it, and taken at once.
#[tokio::test]
async fn a_search_by_hand_that_finds_worse_takes_the_feeds_release_at_once() {
    let h = Harness::new(Way::Feed, profile(json!([uhd()]))).await;
    let start = now();
    h.at(start, vec![offer("A", "2160p", 30, start)]).await;
    h.tracker.find(vec![offer("B", "2160p", 20, start)]);
    h.call("want_search", json!({ "title_id": h.title_id }))
        .await
        .unwrap();
    h.tick(start + MINUTE).await;
    assert_eq!(h.tracker.searches(), 1, "it searched");
    assert_eq!(h.taken(), ["Dune.S01E01.2160p.BluRay.x265-A"]);
}

/// The schedule never ends a Feed's wait: the backlog search and the missing search skip a Part a
/// choosing Job holds (#1386).
#[tokio::test]
async fn a_scheduled_search_during_a_wait_leaves_it() {
    let h = Harness::new(Way::Feed, profile(json!([uhd()]))).await;
    let start = now();
    h.at(start, vec![offer("A", "2160p", 30, start)]).await;
    h.tracker.find(vec![offer("B", "2160p", 40, start)]);
    for at in (start..start + HOUR).step_by(5 * 60) {
        h.engine.pace_at(at).await;
        h.tick(at).await;
    }
    assert_eq!(h.taken(), Vec::<String>::new(), "still waiting");
    assert_eq!(h.choose_at().await, Some(start + HOUR));
    h.tick(start + HOUR).await;
    assert_eq!(h.taken(), ["Dune.S01E01.2160p.BluRay.x265-A"]);
}

#[tokio::test]
async fn a_restart_while_collecting_chooses_on_time() {
    let mut h = Harness::new(Way::Feed, profile(json!([uhd()]))).await;
    let start = now();
    h.at(start, vec![offer("A", "2160p", 30, start)]).await;
    assert_eq!(h.collected().await, 1);
    h.restart();
    h.at(start + HOUR, Vec::new()).await;
    assert_eq!(h.taken(), ["Dune.S01E01.2160p.BluRay.x265-A"]);
}

/// choosing.md's two Levels of one resolution: a web release while it is all there is,
/// then the remux, which the first Level takes, weeks later.
#[tokio::test]
async fn two_levels_of_one_resolution_take_web_then_the_remux() {
    let levels = json!([
        {"resolution": "2160p", "min": "20GB/h", "max": "45GB/h",
         "target": "30GB/h"},
        {"resolution": "2160p", "min": "6GB/h", "max": "15GB/h",
         "target": "9GB/h"},
    ]);
    for way in [Way::Feed, Way::Search] {
        let h = Harness::new(way, profile(levels.clone())).await;
        let start = now();
        h.at(start, vec![offer("WEB", "2160p", 18, start)]).await;
        h.at(start + HOUR, Vec::new()).await;
        assert_eq!(h.taken(), ["Dune.S01E01.2160p.BluRay.x265-WEB"], "{way:?}");
        h.place(start + HOUR, 18).await;
        let weeks = start + 3 * WEEK;
        h.at(weeks, vec![offer("REMUX", "2160p", 60, weeks)]).await;
        if way == Way::Feed {
            assert_eq!(h.taken().len(), 1, "collecting");
        }
        h.at(weeks + HOUR, Vec::new()).await;
        assert_eq!(
            h.taken(),
            [
                "Dune.S01E01.2160p.BluRay.x265-WEB",
                "Dune.S01E01.2160p.BluRay.x265-REMUX"
            ],
            "{way:?}"
        );
    }
}

/// Whether `title_get` reads the film held at `tenths` of a GB/h over its two hours as on
/// target under one Level of 2160p, 4 to 45 GB/h, target `target` GB/h.
async fn held_on_target(tolerance: Option<&str>, target: u64, tenths: u64) -> bool {
    let level = json!({"resolution": "2160p", "min": "4GB/h", "max": "45GB/h",
                       "target": format!("{target}GB/h")});
    let mut profile = profile(json!([level]));
    if let Some(tolerance) = tolerance {
        profile["tolerance"] = json!(tolerance);
    }
    let h = Harness::new(Way::Search, profile).await;
    h.hold_bytes("2160p", tenths * 2 * GB / 10).await;
    let (level, wants_better) = h.judged().await;
    assert_eq!(level, json!(1), "{tenths}");
    // At the top Level, only an off-target file wants better.
    wants_better == false
}

/// 32 GB is 16 GB/h, exactly 20 % under the 20 GB/h target.
#[tokio::test]
async fn the_edge_of_the_tolerance_is_on_target() {
    assert!(held_on_target(None, 20, 160).await);
    assert!(held_on_target(None, 20, 240).await);
}

/// #2378: the default tolerance is 20%, so a 9 GB/h target is on target from 7.2 to 10.8.
#[tokio::test]
async fn by_default_a_file_within_20_percent_of_the_target_is_on_target() {
    for tenths in [73, 90, 107] {
        assert!(held_on_target(None, 9, tenths).await, "{tenths}");
    }
}

#[tokio::test]
async fn by_default_a_file_past_20_percent_of_the_target_is_off_target() {
    for tenths in [71, 109] {
        assert!(!held_on_target(None, 9, tenths).await, "{tenths}");
    }
}

/// #2378: a Profile that states its own tolerance keeps it: at 10% a 9 GB/h target is on
/// target from 8.1 to 9.9.
#[tokio::test]
async fn a_profile_stating_10_percent_judges_as_before() {
    for (tenths, on_target) in [(73, false), (82, true), (98, true), (107, false)] {
        let got = held_on_target(Some("10%"), 9, tenths).await;
        assert_eq!(got, on_target, "{tenths}");
    }
}

/// `uhd` with its target at 15 GB/h: a 30 GB film is on target.
fn lean() -> Value {
    profile(
        json!([{"resolution": "2160p", "min": "10GB/h", "max": "30GB/h",
                "target": "15GB/h"}]),
    )
}

/// A Profile change ends a Feed's wait: it judges what was collected under its own Levels
/// and takes the best at once (#370, #1386).
#[tokio::test]
async fn a_profile_change_while_choosing_takes_the_best_at_once() {
    let profiles = json!({ "p": profile(json!([uhd()])), "q": lean() });
    let h = Harness::with_profiles(Way::Feed, profiles).await;
    let start = now();
    h.at(start, vec![offer("A", "2160p", 30, start)]).await;
    assert_eq!(h.choose_at().await, Some(start + HOUR));

    let want = h.set_profile("q").await;
    assert_eq!(want.title.profile_id, Some(ProfileId::new("q")));
    assert_eq!(
        h.last_change().await,
        "profile p → q · taking Dune.S01E01.2160p.BluRay.x265-A"
    );
    h.tick(start).await;
    assert_eq!(h.taken(), ["Dune.S01E01.2160p.BluRay.x265-A"]);
}

/// A Profile change before the Feed's Job first judges its Release takes the best at once
/// (#1670).
#[tokio::test]
async fn a_profile_change_before_the_feeds_job_judges_takes_the_best_at_once() {
    let profiles = json!({ "p": profile(json!([uhd()])), "q": lean() });
    let h = Harness::with_profiles(Way::Feed, profiles).await;
    let start = now();
    h.tracker.publish(vec![offer("A", "2160p", 30, start)]);
    h.engine.follow(start).await;
    assert_eq!(h.jobs("running").await, 1, "the Feed's Job, not yet judged");
    h.set_profile("q").await;
    assert_eq!(
        h.last_change().await,
        "profile p → q · taking Dune.S01E01.2160p.BluRay.x265-A"
    );
    h.tick(start).await;
    assert_eq!(h.taken(), ["Dune.S01E01.2160p.BluRay.x265-A"]);
}

/// The Feed's Job not yet judged judges all it was offered under the new Profile: `q`'s
/// target takes A, where `p`'s would have taken B.
#[tokio::test]
async fn a_profile_change_before_the_feeds_job_judges_ranks_by_the_new_profile() {
    let profiles = json!({ "p": profile(json!([uhd()])), "q": lean() });
    let h = Harness::with_profiles(Way::Feed, profiles).await;
    let start = now();
    h.tracker.publish(vec![
        offer("A", "2160p", 30, start),
        offer("B", "2160p", 40, start),
    ]);
    h.engine.follow(start).await;
    h.set_profile("q").await;
    h.tick(start).await;
    assert_eq!(h.taken(), ["Dune.S01E01.2160p.BluRay.x265-A"]);
}

/// A new Profile that refuses what the Feed offered takes nothing, then or later.
#[tokio::test]
async fn a_profile_change_before_the_feeds_job_judges_takes_nothing_the_new_profile_refuses() {
    let hd = json!([{"resolution": "1080p", "min": "1GB/h", "max": "10GB/h"}]);
    let profiles = json!({ "p": profile(json!([uhd()])), "hd": profile(hd) });
    let h = Harness::with_profiles(Way::Feed, profiles).await;
    let start = now();
    h.tracker.publish(vec![offer("A", "2160p", 40, start)]);
    h.engine.follow(start).await;
    h.set_profile("hd").await;
    h.tick(start).await;
    h.tick(start + 2 * HOUR).await;
    assert!(h.taken().is_empty());
}

/// A choosing Job's Part reads `choosing` in `want_get` and `title_get`, as its Want
/// counts it (#827).
#[tokio::test]
async fn a_choosing_part_reads_choosing_as_its_want_counts_it() {
    let h = Harness::new(Way::Feed, profile(json!([uhd()]))).await;
    let start = now();
    h.at(start, vec![offer("A", "2160p", 30, start)]).await;
    let want_id = h.want().await.want.id;
    let got = h
        .call("want_get", json!({ "want_id": want_id }))
        .await
        .unwrap();
    assert_eq!(got["want"]["state"], "choosing");
    assert_eq!(got["want"]["progress"]["choosing"], 1);
    let part = &got["seasons"][0]["parts"][0];
    assert_eq!(
        (&part["state"], &part["choosing"]),
        (&json!("searching"), &json!(true))
    );
    let title = h
        .call(
            "title_get",
            json!({ "title_id": h.title_id, "seasons": [1] }),
        )
        .await
        .unwrap();
    assert_eq!(title["seasons"][0]["parts"][0]["choosing"], true);
}

/// A new Profile that takes a collected Release at once answers `queued` with the Job that
/// took it, before the worker sends it to the client (#827).
#[tokio::test]
async fn a_profile_change_that_takes_a_release_answers_queued_with_its_job() {
    let profiles = json!({ "p": profile(json!([uhd()])), "q": profile(json!([uhd()])) });
    let h = Harness::with_profiles(Way::Feed, profiles).await;
    let start = now();
    h.at(start, vec![offer("A", "2160p", 30, start)]).await;
    let want_id = h.want().await.want.id;

    let answer = h
        .call("want_set", json!({ "want_id": want_id, "profile_id": "q" }))
        .await
        .unwrap();
    assert_eq!(
        answer["change"],
        "profile p → q · taking Dune.S01E01.2160p.BluRay.x265-A"
    );
    assert_eq!(answer["want"]["state"], "queued");
    assert_eq!(answer["want"]["progress"]["queued"], 1);
    let [job] = answer["jobs"].as_array().unwrap().as_slice() else {
        panic!("{}", answer["jobs"]);
    };
    assert_eq!(
        (&job["stage"], &job["release_name"]),
        (&json!("fetch"), &json!("Dune.S01E01.2160p.BluRay.x265-A"))
    );
    let got = h
        .call("want_get", json!({ "want_id": want_id }))
        .await
        .unwrap();
    assert_eq!(got["seasons"][0]["parts"][0]["queued"], true);

    h.tick(start).await;
    assert_eq!(h.taken(), ["Dune.S01E01.2160p.BluRay.x265-A"]);
}

/// Judging what was collected, under a new Profile or at `choose_at`, asks no Indexer, so
/// the Want's last search stays the Feed's (#527).
#[tokio::test]
async fn judging_what_was_collected_is_not_a_search() {
    let profiles = json!({ "p": profile(json!([uhd()])), "q": lean() });
    for new_profile in [false, true] {
        let h = Harness::with_profiles(Way::Feed, profiles.clone()).await;
        let start = now();
        h.at(start, vec![offer("A", "2160p", 30, start)]).await;
        let searched = Some(date::timestamp(start));
        assert_eq!(h.searched_at().await, searched);
        if new_profile {
            h.set_profile("q").await;
        }
        h.tick(start + HOUR).await;
        assert_eq!(h.taken(), ["Dune.S01E01.2160p.BluRay.x265-A"]);
        assert_eq!(h.searched_at().await, searched, "new Profile {new_profile}");
        assert_eq!(h.tracker.searches(), 0);
    }
}

/// A missing episode is searched again at once under the new Profile, which takes what the
/// old one turned down.
#[tokio::test]
async fn a_profile_change_while_missing_searches_at_once() {
    let hd = json!([{"resolution": "1080p", "min": "2.5GB/h", "max": "10GB/h",
                     "target": "5GB/h"}]);
    let profiles = json!({ "p": profile(json!([uhd()])), "q": profile(hd) });
    let h = Harness::with_profiles(Way::Search, profiles).await;
    let start = now();
    h.at(start, vec![offer("A", "1080p", 10, start - WEEK)])
        .await;
    assert_eq!(h.taken(), Vec::<String>::new(), "p takes no 1080p");
    assert_eq!(h.jobs("failed").await, 1);

    h.set_profile("q").await;
    assert_eq!(h.jobs("running").await, 1, "searching now");
    assert_eq!(h.last_change().await, "profile p → q · searching 1 missing");
    h.tick(start).await;
    assert_eq!(h.taken(), ["Dune.S01E01.1080p.BluRay.x265-A"]);
}

/// A Profile picked on the Want's page just after its episode is placed goes to the Title.
#[tokio::test]
async fn a_profile_picked_just_after_placing_goes_to_the_title() {
    let profiles = json!({ "p": profile(json!([uhd()])), "q": lean() });
    let h = Harness::with_profiles(Way::Search, profiles)
        .await
        .at_once();
    let start = now();
    h.at(start, vec![offer("A", "2160p", 30, start)]).await;
    h.place(start, 30).await;
    assert_eq!(h.want_state().await, Some(WantState::MayReturn));

    let want = h.set_profile("q").await;
    assert_eq!(want.title.profile_id, Some(ProfileId::new("q")));
    let title_id = h.title_id.clone();
    let title = h
        .store
        .call(move |c| want::title(c, &title_id))
        .await
        .unwrap();
    assert_eq!(title.profile_id, Some(ProfileId::new("q")));
}

/// Without a target the larger beats more seeders, and the Want page's best is the Release
/// the Job takes (#527, #1005).
#[tokio::test]
async fn the_want_page_ranks_collected_releases_as_the_job_does() {
    for way in [Way::Feed, Way::Search] {
        let h = Harness::new(way, profile(json!([{"resolution": "any"}]))).await;
        let start = now();
        let large = offer("A", "2160p", 40, start);
        let mut seeded = offer("B", "1080p", 10, start);
        seeded.seeders = Some(150);
        h.at(start, vec![large, seeded]).await;
        if way == Way::Feed {
            let [choosing] = h.want().await.choosing.try_into().unwrap();
            assert_eq!(choosing.best, "Dune.S01E01.2160p.BluRay.x265-A");
            h.tick(start + HOUR).await;
        }
        assert_eq!(h.taken(), ["Dune.S01E01.2160p.BluRay.x265-A"], "{way:?}");
    }
}

/// Tied on every rung above score, `want_get`'s best is the Release from the Tracker with
/// more points: the one the Job takes (#707). Both Trackers bring theirs in one Feed pass or
/// one search, for a missing episode and for an upgrade (#726).
#[tokio::test]
async fn the_want_page_ranks_by_tracker_points_as_the_job_does() {
    let levels = json!([uhd(), {"resolution": "1080p", "min": "2.5GB/h",
                                "max": "10GB/h", "target": "5GB/h"}]);
    for (way, upgrade) in [
        (Way::Feed, false),
        (Way::Search, false),
        (Way::Feed, true),
        (Way::Search, true),
    ] {
        let mut h = Harness::new(way, profile(levels.clone())).await;
        if upgrade {
            h.hold("1080p", 10).await;
        }
        let first = Arc::new(FakeFeed {
            has_feed: true,
            show_points: 1,
            ..FakeFeed::default()
        });
        h.indexers = common::indexers(vec![
            ("tracker", h.tracker.clone()),
            ("first", first.clone()),
        ]);
        h.restart();
        let start = now();
        let other = offer("B", "2160p", 40, start);
        let mut preferred = offer("A", "2160p", 40, start);
        preferred.indexer_id = IndexerId::new("first");
        preferred.id = ReleaseId::of(&preferred.indexer_id, &preferred.name);
        assert!(
            preferred.id > other.id,
            "the last rung alone picks the other"
        );
        first.find(vec![preferred.clone()]);
        first.publish([preferred.clone()]);
        h.at(start, vec![other]).await;

        let case = format!("{way:?}, upgrade {upgrade}");
        if way == Way::Feed {
            assert_eq!(h.collected().await, 2, "{case}");
            let want_id = h.want().await.want.id;
            let got = h
                .call("want_get", json!({ "want_id": want_id }))
                .await
                .unwrap();
            let choosing = &got["want"]["choosing"][0];
            assert_eq!(choosing["releases"], 2, "{case}");
            assert_eq!(choosing["best"], json!(preferred.name), "{case}");
            h.tick(start + HOUR).await;
        }
        assert_eq!(h.taken(), [preferred.name.clone()], "{case}");
    }
}

/// One name from two Trackers, one with more seeders and the other more points,
/// is two Releases to the Job: a rival both beat on its own is the Want page's best, as it
/// is the Job's (#731).
#[tokio::test]
async fn the_want_page_ranks_each_indexers_copy_as_the_job_does() {
    for way in [Way::Feed, Way::Search] {
        let mut h = Harness::new(way, profile(json!([uhd()]))).await;
        let indexer = || {
            Arc::new(FakeFeed {
                has_feed: true,
                show_points: 1,
                ..FakeFeed::default()
            })
        };
        let (first, second) = (indexer(), indexer());
        h.indexers = common::indexers(vec![
            ("tracker", h.tracker.clone()),
            ("first", first.clone()),
            ("second", second.clone()),
        ]);
        h.restart();
        let start = now();
        let from = |indexer: &str, group: &str, seeders: u32| {
            let mut release = offer(group, "2160p", 40, start);
            release.indexer_id = IndexerId::new(indexer);
            release.id = ReleaseId::of(&release.indexer_id, &release.name);
            release.seeders = Some(seeders);
            release
        };
        let seeded = from("tracker", "A", 150);
        let ranked = from("first", "A", 5);
        let rival = from("second", "B", 150);
        first.find(vec![ranked.clone()]);
        second.find(vec![rival.clone()]);
        first.publish([ranked]);
        second.publish([rival.clone()]);
        h.at(start, vec![seeded]).await;

        if way == Way::Feed {
            let [choosing] = h.want().await.choosing.try_into().unwrap();
            assert_eq!(choosing.releases, 2);
            assert_eq!(choosing.best, rival.name);
            h.tick(start + HOUR).await;
        }
        assert_eq!(h.taken(), std::slice::from_ref(&rival.name), "{way:?}");
    }
}

/// Decide choosing at once, the Job choosing what it collected and the Want page's order
/// agree where a PROPER and then seeders break the tie (#678).
#[tokio::test]
async fn decide_the_job_and_the_want_page_rank_alike() {
    let named = |group: &str, proper: bool, seeders: u32| {
        let mut release = offer(group, "1080p", 10, now());
        if proper {
            release.name = release.name.replace("BluRay", "PROPER.BluRay");
            release.id = ReleaseId::of(&release.indexer_id, &release.name);
        }
        release.seeders = Some(seeders);
        release
    };
    let few = named("F", false, 5);
    let many = named("M", false, 150);
    let proper = named("P", true, 5);
    let order = [&proper.name, &many.name, &few.name];
    let releases = vec![few.clone(), many.clone(), proper.clone()];
    let h = Harness::new(Way::Feed, profile(json!([{"resolution": "any"}]))).await;
    let start = now();
    h.at(start, releases.clone()).await;
    let [choosing] = h.want().await.choosing.try_into().unwrap();
    let shown: Vec<&String> = choosing.collected.iter().map(|r| &r.name).collect();
    assert_eq!(shown, order, "the Want page");
    h.tick(start + HOUR).await;
    assert_eq!(h.taken(), std::slice::from_ref(&proper.name), "the Job");
    for way in [Way::Feed, Way::Search] {
        let h = Harness::new(way, profile(json!([{"resolution": "any"}])))
            .await
            .at_once();
        h.at(now(), releases.clone()).await;
        assert_eq!(
            h.taken(),
            std::slice::from_ref(&proper.name),
            "Decide, {way:?}"
        );
        let h = Harness::new(way, profile(json!([{"resolution": "any"}])))
            .await
            .at_once();
        h.at(now(), vec![few.clone(), many.clone()]).await;
        assert_eq!(
            h.taken(),
            std::slice::from_ref(&many.name),
            "Decide on seeders, {way:?}"
        );
    }
}

/// Past 100 collected for a Part, what is kept is what the Job ranks best: the last to
/// appear stays when it has more seeders (#384).
#[tokio::test]
async fn keeping_the_best_hundred_keeps_the_release_the_job_would_take() {
    let h = Harness::new(Way::Feed, profile(json!([{"resolution": "any"}]))).await;
    let start = now();
    let mut offers: Vec<Release> = (0..100)
        .map(|n| offer(&format!("G{n}"), "1080p", 10, start))
        .collect();
    let mut seeded = offer("S", "1080p", 10, start + 10);
    seeded.seeders = Some(150);
    offers.push(seeded);
    // A Feed's first poll reads one page.
    for (at, page) in (start..).zip(offers.chunks(PAGE)) {
        h.at(at, page.to_vec()).await;
    }
    assert_eq!(h.collected().await, 100);
    h.tick(start + HOUR).await;
    assert_eq!(h.taken(), ["Dune.S01E01.1080p.BluRay.x265-S"]);
}

/// For a held 720p episode: `p` is met by it, `q` prefers 1080p, `r` is met by it too.
fn held_profiles() -> Value {
    json!({
        "p": profile(json!([{"resolution": "720p"}])),
        "q": profile(json!([{"resolution": "1080p"}, {"resolution": "720p"}])),
        "r": profile(json!([{"resolution": "720p"}, {"resolution": "sd"}])),
    })
}

/// A held Title's new Profile that wants better searches at once, with no backlog search, through
/// the Indexer, where its Rate limit sits (#640, BEHAVIORS.md 2.8).
#[tokio::test]
async fn a_new_profile_wanting_better_searches_a_held_episode_at_once() {
    let h = Harness::with_profiles(Way::Search, held_profiles()).await;
    h.held_720p(4).await;
    let start = now();
    h.tracker.publish(vec![offer("A", "1080p", 8, start)]);
    h.tracker.find(h.tracker.feed.lock().unwrap().clone());

    h.set_title_profile("q").await;
    assert_eq!(h.jobs("running").await, 1, "searching now");
    assert_eq!(
        h.last_title_change().await.as_deref(),
        Some("profile p → q · searching 1 for better")
    );
    h.tick(start).await;
    assert_eq!(h.tracker.searches(), 1, "the Indexer was asked");
    assert_eq!(h.taken(), ["Dune.S01E01.1080p.BluRay.x265-A"], "at once");
}

/// `title_get` judges a held file as the backlog search does (#771), and `title_list`'s
/// `wants_better` lists the Titles it says so of (#795): at its Profile's top it wants nothing
/// better; under a Profile with a higher Level it does; without one, never.
#[tokio::test]
async fn title_get_says_whether_the_profile_wants_better_than_the_held_file() {
    let h = Harness::with_profiles(Way::Search, held_profiles()).await;
    h.held_720p(4).await;
    let judged = || async {
        let got = h
            .call(
                "title_get",
                json!({ "title_id": h.title_id, "seasons": [1] }),
            )
            .await
            .unwrap();
        let file = &got["media_files"][0];
        let listed = h
            .call("title_list", json!({ "wants_better": true }))
            .await
            .unwrap();
        assert_eq!(
            listed["total"] == 1,
            file["wants_better"] == true,
            "{listed}"
        );
        (file["level"].clone(), file["wants_better"].clone())
    };
    assert_eq!(
        judged().await,
        (json!(1), json!(false)),
        "p: 720p is its top"
    );
    h.set_title_profile("q").await;
    assert_eq!(judged().await, (json!(2), json!(true)), "q: 1080p above it");
    h.cancel_want().await;
    let never = json!({ "title_id": h.title_id, "locked": true });
    h.call("title_set", never).await.unwrap();
    assert_eq!(judged().await, (json!(2), json!(false)), "Locked");
}

/// #868: a held file that meets no Level says why, not only `level: null`.
#[tokio::test]
async fn title_get_says_why_a_file_meets_no_level() {
    let profiles = json!({
        "p": profile(json!([{"resolution": "720p"}])),
        "s": profile(json!([{"resolution": "1080p"}])),
    });
    let h = Harness::with_profiles(Way::Search, profiles).await;
    h.held_720p(4).await;
    let file = || async {
        let got = h
            .call(
                "title_get",
                json!({ "title_id": h.title_id, "seasons": [1] }),
            )
            .await
            .unwrap();
        let file = &got["media_files"][0];
        (file["level"].clone(), file["unmet"].clone())
    };
    assert_eq!(file().await, (json!(1), Value::Null), "p: met");
    h.set_title_profile("s").await;
    assert_eq!(file().await, (Value::Null, json!("no Level for 720p")));
}

/// The Title page reads a held episode's upgrade from `title_get` (#664): searching, then
/// downloading with its progress and Release, while the Part stays `available`; placed,
/// only the new file.
#[tokio::test]
async fn title_get_serves_a_held_episodes_running_upgrade() {
    let h = Harness::with_profiles(Way::Search, held_profiles()).await;
    h.held_720p(4).await;
    let start = now();
    h.tracker.publish(vec![offer("A", "1080p", 8, start)]);
    h.tracker.find(h.tracker.feed.lock().unwrap().clone());
    let get = || async {
        h.call(
            "title_get",
            json!({ "title_id": h.title_id, "seasons": [1] }),
        )
        .await
        .unwrap()
    };
    assert_eq!(get().await["jobs"], json!([]));
    assert_eq!(get().await["upgrading"], false);

    h.set_title_profile("q").await;
    let searching = get().await;
    let jobs = searching["jobs"].as_array().unwrap();
    assert_eq!(jobs.len(), 1);
    assert_eq!(jobs[0]["want_id"], searching["want"]["id"]);
    assert_eq!(jobs[0]["stage"], "search");
    assert_eq!(searching["want"]["state"], "may_return");
    assert_eq!(
        searching["upgrading"], true,
        "the Library card says Upgrading"
    );
    let plan = json!({ "title_id": h.title_id, "plan": true });
    let planned = h.call("want_search", plan.clone()).await.unwrap();
    assert_eq!(
        planned["part_ids"],
        json!([]),
        "no Search now while it runs"
    );

    h.tick(start).await;
    let figures = DownloadFigures {
        bytes: Some(8 * GB),
        ..DownloadFigures::default()
    };
    h.client.set_status(
        &ClientDownloadId::new("fake-1"),
        DownloadState::Downloading,
        0.5,
        figures,
    );
    h.tick(start).await;
    let fetching = get().await;
    let job = &fetching["jobs"][0];
    assert_eq!(job["stage"], "fetch");
    assert_eq!(job["release_name"], "Dune.S01E01.1080p.BluRay.x265-A");
    assert_eq!(job["download"]["progress"], json!(0.5));
    assert_eq!(fetching["downloads"][0]["progress"], json!(0.5));
    assert_eq!(fetching["seasons"][0]["parts"][0]["state"], "available");
    assert_eq!(fetching["media_files"].as_array().map(Vec::len), Some(1));

    h.place(start, 8).await;
    let placed = get().await;
    assert_eq!(placed["jobs"], json!([]));
    assert_eq!(placed["upgrading"], false);
    assert_eq!(
        placed["downloads"],
        json!([]),
        "the progress went with the Job"
    );
    let files = placed["media_files"].as_array().unwrap();
    assert_eq!(files.len(), 1);
    assert_eq!(files[0]["bytes"], json!(8 * GB));
}

/// What an upgrade is choosing among is judged again under the next Profile, as a Want's
/// is, and the best is taken at once.
#[tokio::test]
async fn a_held_titles_collecting_upgrade_is_judged_again_under_a_new_profile() {
    let mut profiles = held_profiles();
    profiles["now"] = profile(json!([{"resolution": "1080p"}, {"resolution": "720p"}]));
    let h = Harness::with_profiles(Way::Feed, profiles).await;
    h.held_720p(4).await;
    let start = now();
    h.set_title_profile("q").await;
    h.tick(start).await;
    assert_eq!(h.jobs("failed").await, 1, "its search found nothing");
    h.at(start, vec![offer("A", "1080p", 8, start)]).await;
    assert_eq!(h.choose_at().await, Some(start + HOUR), "the Feed's wait");

    h.set_title_profile("now").await;
    assert_eq!(
        h.last_title_change().await.as_deref(),
        Some("profile q → now · taking Dune.S01E01.1080p.BluRay.x265-A"),
        "the Job taken is not also downloading, unchanged"
    );
    h.tick(start).await;
    assert_eq!(h.taken(), ["Dune.S01E01.1080p.BluRay.x265-A"]);
    assert_eq!(h.episode_searches(), 1, "judged, not searched again");
}

#[tokio::test]
async fn a_new_profile_met_by_the_held_file_searches_nothing() {
    let h = Harness::with_profiles(Way::Search, held_profiles()).await;
    h.held_720p(4).await;
    h.set_title_profile("r").await;
    h.tick(now()).await;
    assert_eq!(h.jobs("running").await, 0);
    assert_eq!(h.tracker.searches(), 0);
    assert_eq!(
        h.last_title_change().await.as_deref(),
        Some("profile p → r · nothing to do")
    );
}

/// A done Want's held file a new Profile puts below its top Level is searched at once, and
/// what the search finds is taken with no wait (#1365, #1386).
#[tokio::test]
async fn a_new_profile_wanting_a_higher_level_searches_a_done_wants_file_at_once() {
    let h = Harness::with_profiles(Way::Search, held_profiles()).await;
    h.done_720p(4).await;
    let start = now();
    h.tracker.find(vec![offer("A", "1080p", 8, start)]);

    let answer = h.set_title_profile("q").await;
    assert_eq!(answer["change"], "profile p → q · searching 1 for better");
    assert_eq!(answer["jobs"].as_array().map(Vec::len), Some(1));
    h.tick(start).await;
    assert_eq!(h.tracker.searches(), 1);
    assert_eq!(h.taken(), ["Dune.S01E01.1080p.BluRay.x265-A"]);
}

/// #1489: a Feed brings a higher Level while the search a new Profile started waits to run.
/// The Tracker's search does not find it yet. The search Job keeps it, through a restart,
/// and takes it.
#[tokio::test]
async fn a_feed_release_waits_for_the_search_job_that_holds_its_part() {
    let mut h = Harness::with_profiles(Way::Feed, held_profiles()).await;
    h.done_720p(4).await;
    let start = now();
    h.set_title_profile("q").await;
    assert_eq!(h.jobs("running").await, 1, "the search waits to run");

    h.tracker.publish(vec![offer("A", "1080p", 8, start)]);
    h.engine.follow(start).await;
    assert_eq!(h.jobs("running").await, 1, "no second Job");
    h.restart();
    h.tick(start).await;
    assert_eq!(h.episode_searches(), 1, "the Job still searched");
    assert_eq!(h.taken(), ["Dune.S01E01.1080p.BluRay.x265-A"]);
}

/// #1489: the search Job judges the Feed's Release with what its search finds, and takes
/// the best of both at once.
#[tokio::test]
async fn a_search_job_judges_a_feed_release_with_what_it_finds() {
    let h = Harness::with_profiles(Way::Feed, held_profiles()).await;
    h.done_720p(4).await;
    let start = now();
    h.tracker.find(vec![offer("B", "1080p", 6, start)]);
    h.set_title_profile("q").await;

    h.tracker.publish(vec![offer("A", "1080p", 8, start)]);
    h.engine.follow(start).await;
    h.tick(start).await;
    assert_eq!(h.tracker.searches(), 1, "searched, not only the Feed's");
    assert_eq!(h.taken(), ["Dune.S01E01.1080p.BluRay.x265-A"], "the larger");
}

/// #1669: a Feed brings a better Release and its Job has not judged it yet. A search asked
/// now ends the wait. The Tracker's search does not list the Release yet. The search Job
/// still judges the Feed's Release and takes it.
#[tokio::test]
async fn a_search_asked_before_a_feeds_job_judges_keeps_the_feeds_release() {
    let h = Harness::with_profiles(Way::Feed, held_profiles()).await;
    h.done_720p(4).await;
    h.set_title_profile("q").await;
    let start = now();
    h.tick(start).await;
    assert_eq!(
        h.jobs("running").await,
        0,
        "the new Profile's search found nothing"
    );
    let later = start + MINUTE;
    h.tracker.publish(vec![offer("A", "1080p", 8, later)]);
    h.engine.follow(later).await;
    assert_eq!(h.jobs("running").await, 1, "the Feed's Job, not yet judged");
    let answer = h
        .call("want_search", json!({ "title_id": h.title_id }))
        .await
        .unwrap();
    assert_eq!(answer["jobs"].as_array().map(Vec::len), Some(1), "{answer}");
    for at in [later, later + HOUR, later + 2 * HOUR] {
        h.tick(at).await;
    }
    assert_eq!(h.taken(), ["Dune.S01E01.1080p.BluRay.x265-A"]);
}

/// Asking again for a done Want reopens it, and that searches at once for its held file its
/// Profile wants better (#1365).
#[tokio::test]
async fn reopening_a_done_want_searches_its_file_at_once() {
    let h = Harness::with_profiles(Way::Search, held_profiles()).await;
    h.done_720p(4).await;
    let start = now();
    h.set_title_profile("q").await;
    h.tick(start).await;
    assert_eq!(
        h.jobs("failed").await,
        1,
        "the new Profile's search found nothing"
    );
    h.tracker.find(vec![offer("A", "1080p", 8, start)]);
    let before = h.episode_searches();

    let ask = json!({"kind": "show", "name": "Dune", "year": 2021, "scope": {"future": true}});
    let answer = h.call("want_add", ask).await.unwrap();
    assert_eq!(answer["existed"], true);
    let change = answer["change"].as_str().unwrap();
    assert!(change.ends_with("searching 1 for better"), "{change}");
    assert_ne!(h.want_state().await, Some(WantState::Available), "reopened");
    h.tick(start).await;
    assert_eq!(h.episode_searches(), before + 1, "the reopened episode");
    assert_eq!(h.taken(), ["Dune.S01E01.1080p.BluRay.x265-A"]);
}

/// Every `title_changed` says what changed, so its Activity row is never a bare "Updated".
#[tokio::test]
async fn title_set_without_a_new_profile_says_what_changed() {
    let h = Harness::with_profiles(Way::Search, held_profiles()).await;
    h.held_720p(4).await;
    h.cancel_want().await;
    let set = |input: Value| async {
        let mut input = input;
        input["title_id"] = json!(h.title_id);
        h.call("title_set", input).await.unwrap();
        h.last_title_change().await
    };
    assert_eq!(
        set(json!({ "locked": true })).await.as_deref(),
        Some("locked on")
    );
    let logged = h.events("title_changed").await;
    set(json!({ "locked": true })).await;
    assert_eq!(
        h.events("title_changed").await,
        logged,
        "nothing changed, nothing logged"
    );
}

/// With an open Want, `title_set` is `want_set`.
#[tokio::test]
async fn title_set_on_a_wanted_title_is_want_set() {
    let hd = json!([{"resolution": "1080p", "min": "2.5GB/h", "max": "10GB/h",
                     "target": "5GB/h"}]);
    let profiles = json!({ "p": profile(json!([uhd()])), "q": profile(hd) });
    let h = Harness::with_profiles(Way::Search, profiles).await;
    let start = now();
    h.at(start, vec![offer("A", "1080p", 10, start - WEEK)])
        .await;
    assert_eq!(h.jobs("failed").await, 1);

    let answer = h.set_title_profile("q").await;
    assert_eq!(h.jobs("running").await, 1, "searching now");
    assert_eq!(h.last_change().await, "profile p → q · searching 1 missing");
    assert_eq!(answer["change"], "profile p → q · searching 1 missing");
    assert_eq!(answer["jobs"].as_array().map(Vec::len), Some(1));
    assert_eq!(answer["not_searched"], Value::Null);
    h.tick(start).await;
    assert_eq!(h.taken(), ["Dune.S01E01.1080p.BluRay.x265-A"]);
}

/// No Indexer, no Job (#584): neither a new Profile nor `want_search` for a Title starts one.
#[tokio::test]
async fn without_an_indexer_nothing_is_searched_for_better() {
    let mut h = Harness::with_profiles(Way::Search, held_profiles()).await;
    h.held_720p(4).await;
    h.indexers = h.world.plugins().indexers;
    h.restart();
    let answer = h.set_title_profile("q").await;
    assert_eq!(
        h.last_title_change().await.as_deref(),
        Some("profile p → q · not searched: no Tracker")
    );
    assert_eq!(answer["change"], "profile p → q · not searched: no Tracker");
    assert_eq!(answer["not_searched"], "no_tracker");
    assert_eq!(answer["jobs"], json!([]));
    let refused = h
        .call("want_search", json!({ "title_id": h.title_id }))
        .await
        .unwrap();
    assert_eq!(refused["not_searched"], "no_tracker", "{refused}");
    h.tick(now()).await;
    assert_eq!(h.jobs("running").await + h.jobs("failed").await, 0);
}

/// The Title page's Search now: offered while the plan names a Part, which it no longer
/// does once a Job holds it.
#[tokio::test]
async fn want_search_for_a_title_searches_a_held_episode_its_profile_wants_better_than() {
    let levels = json!([{"resolution": "1080p"}, {"resolution": "720p"}]);
    let h = Harness::new(Way::Search, profile(levels)).await;
    h.held_720p(4).await;
    let plan = json!({ "title_id": h.title_id, "plan": true });
    let part_ids = h.call("want_search", plan.clone()).await.unwrap()["part_ids"].clone();
    assert_eq!(part_ids.as_array().map(Vec::len), Some(1));
    assert_eq!(h.jobs("running").await, 0, "a plan starts nothing");

    let searched = h
        .call("want_search", json!({ "title_id": h.title_id }))
        .await
        .unwrap();
    assert_eq!(searched["part_ids"], part_ids);
    assert_eq!(h.jobs("running").await, 1);
    let again = h.call("want_search", plan).await.unwrap();
    assert_eq!(again["part_ids"], json!([]), "a running Job holds it");
}

/// The tracker, but once armed its next search waits for `open`: the worker has read the
/// Job and its Title and not yet written what it judged. With `judging`, its next `points`
/// waits instead, blocking its thread: a Feed poll has read its Targets and not yet written.
struct Paused {
    tracker: Arc<FakeFeed>,
    judging: bool,
    armed: AtomicBool,
    entered: Notify,
    open: Notify,
}

impl Paused {
    /// `h`'s Engine with the tracker paused, unarmed.
    fn install(h: &mut Harness, judging: bool) -> Arc<Self> {
        let paused = Arc::new(Self {
            tracker: h.tracker.clone(),
            judging,
            armed: AtomicBool::new(false),
            entered: Notify::new(),
            open: Notify::new(),
        });
        h.indexers = common::indexers(vec![("tracker", paused.clone())]);
        h.restart();
        paused
    }

    fn arm(&self) {
        self.armed.store(true, Ordering::SeqCst);
    }

    fn pauses(&self, judging: bool) -> bool {
        self.judging == judging && self.armed.swap(false, Ordering::SeqCst)
    }
}

impl IndexerProtocol for Paused {
    fn search<'a>(
        &'a self,
        query: &'a SearchQuery,
    ) -> BoxFuture<'a, Result<Vec<Release>, OperationError>> {
        async move {
            if self.pauses(false) {
                self.entered.notify_one();
                self.open.notified().await;
            }
            self.tracker.search(query).await
        }
        .boxed()
    }

    fn has_feed(&self) -> bool {
        self.tracker.has_feed()
    }

    fn used_for(&self, title: &Title) -> bool {
        self.tracker.used_for(title)
    }

    fn points(&self, kind: Kind) -> i64 {
        if self.pauses(true) {
            self.entered.notify_one();
            futures::executor::block_on(self.open.notified());
        }
        self.tracker.points(kind)
    }

    fn fetch_link<'a>(
        &'a self,
        release: &'a Release,
    ) -> BoxFuture<'a, Result<FetchedLink, OperationError>> {
        self.tracker.fetch_link(release)
    }

    fn feed_page<'a>(
        &'a self,
        next: Option<&'a PageToken>,
    ) -> BoxFuture<'a, Result<FeedPage, OperationError>> {
        self.tracker.feed_page(next)
    }
}

/// A Profile change that commits while the worker searches under the old one: its choice
/// is judged again under the new Profile, not sent to the download client (#397).
#[tokio::test]
async fn a_profile_changed_mid_search_is_judged_again_before_anything_is_taken() {
    let hd = json!([{"resolution": "1080p"}]);
    let profiles = json!({ "p": profile(hd), "q": profile(json!([uhd()])) });
    let mut h = Harness::with_profiles(Way::Search, profiles)
        .await
        .at_once();
    let paused = Paused::install(&mut h, false);
    let start = now();
    h.tracker.find(vec![offer("A", "1080p", 10, start - WEEK)]);
    h.engine.search_title(h.title_id.clone()).await.unwrap();
    paused.arm();

    let engine = h.engine.clone();
    let worker = tokio::spawn(async move { engine.tick_at(start).await });
    paused.entered.notified().await;
    h.set_title_profile("q").await;
    paused.open.notify_one();
    worker.await.unwrap().unwrap();

    assert_eq!(h.taken(), Vec::<String>::new(), "q refuses the 1080p");
    assert_eq!(h.jobs("failed").await, 1, "judged again under q");
    assert_eq!(h.tracker.searches(), 2, "searched again");
}

/// A Profile change that commits while a Feed poll judges under the old one takes what was
/// collected at once; the poll's write finds the Job chosen, and its Release reaches it
/// only as a spare (#674, #1386).
/// `Paused` blocks the poll's worker thread, so the Profile change needs the second one:
/// with one worker this test hangs.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_profile_changed_mid_feed_poll_takes_what_was_collected() {
    let profiles = json!({ "p": profile(json!([uhd()])), "q": profile(json!([uhd()])) });
    let mut h = Harness::with_profiles(Way::Feed, profiles).await;
    let paused = Paused::install(&mut h, true);
    let start = now();
    h.at(start, vec![offer("A", "2160p", 30, start)]).await;
    assert_eq!(
        h.choose_at().await,
        Some(start + HOUR),
        "collecting under p"
    );

    let later = start + 10 * MINUTE;
    h.tracker.publish(vec![offer("B", "2160p", 40, later)]);
    paused.arm();
    let engine = h.engine.clone();
    let poll = tokio::spawn(async move { engine.follow(later).await });
    paused.entered.notified().await;
    h.set_title_profile("q").await;
    paused.open.notify_one();
    poll.await.unwrap();

    assert_eq!(h.collected().await, 0, "nothing left choosing");
    h.tick(later).await;
    assert_eq!(h.taken(), ["Dune.S01E01.2160p.BluRay.x265-A"]);
}

/// #873: a 21 GB Release meets `uhd` (10.5 GB/h); its 19 GB film, a 2 GB sample left out,
/// is measured as the Release was, so it holds the Level that took it. An on-target Release
/// still replaces it, and the upgrade's `release_placed` names the file it replaced (#874).
#[tokio::test]
async fn a_file_placed_without_its_sample_holds_the_level_that_took_it() {
    let mut h = Harness::new(Way::Search, profile(json!([uhd()]))).await;
    h.read_containers();
    let start = now();
    h.at(start, vec![offer("A", "2160p", 21, start)]).await;
    h.at(start + HOUR, Vec::new()).await;
    h.place_with_sample(start + HOUR, 19, 2).await;
    assert_eq!(h.jobs("succeeded").await, 1, "placed");
    assert_eq!(h.judged().await, (json!(1), json!(true)), "off target");
    let got = h
        .call(
            "title_get",
            json!({ "title_id": h.title_id, "seasons": [1] }),
        )
        .await
        .unwrap();
    let old = got["media_files"][0]["path"].clone();

    let later = start + WEEK;
    h.at(later, vec![offer("B", "2160p", 40, later)]).await;
    h.at(later + HOUR, Vec::new()).await;
    assert_eq!(
        h.taken(),
        [
            "Dune.S01E01.2160p.BluRay.x265-A",
            "Dune.S01E01.2160p.BluRay.x265-B"
        ]
    );
    h.place_with_sample(later + HOUR, 38, 2).await;
    assert_eq!(h.jobs("succeeded").await, 2, "the upgrade placed");
    assert_eq!(h.judged().await, (json!(1), json!(false)), "on target");
    let replaced: String = h
        .store
        .call(|c| {
            Ok(c.query_row(
                "SELECT json_extract(payload, '$.replaced') FROM event
                 WHERE name = 'release_placed' ORDER BY seq DESC LIMIT 1",
                [],
                |r| r.get(0),
            )?)
        })
        .await
        .unwrap();
    let replaced: Value = serde_json::from_str(&replaced).unwrap();
    let replaced = &replaced.as_array().unwrap()[0];
    assert_eq!(replaced["bytes"], json!(19 * GB));
    assert_eq!(replaced["quality"]["resolution"], "2160p");
    assert_eq!(replaced["path"], old);
}

/// #1210: a Release that says 1080p, 4 GB/h over the episode's two hours, is a 2160p file
/// running four, 2 GB/h. It is held as Verify measured it, at the 2160p Level, so the
/// Want wants nothing better; measured over two hours it would be over 2160p's max, meet
/// no Level, and every like Release would replace it.
#[tokio::test(start_paused = true)]
async fn a_file_is_held_at_the_level_it_measured_not_the_one_claimed() {
    let levels = json!([{"resolution": "2160p", "max": "3GB/h"},
                        {"resolution": "1080p", "max": "6GB/h"}]);
    let mut h = Harness::new(Way::Feed, profile(levels)).await.at_once();
    h.read_containers_as(Reads {
        hours: 4,
        ..Reads::DUNE
    });
    let start = now();
    h.at(start, vec![offer("A", "1080p", 8, start)]).await;
    h.place(start + HOUR, 8).await;
    assert_eq!(h.judged().await, (json!(1), json!(false)));

    let later = start + WEEK;
    h.at(later, vec![offer("B", "1080p", 8, later)]).await;
    h.at(later + HOUR, Vec::new()).await;
    assert_eq!(h.taken(), ["Dune.S01E01.1080p.BluRay.x265-A"]);
}

/// #1210: a Release that says 2160p holds a 1080p file. Placed, it would meet the 1080p
/// Level, an open Want would want better, and the next Release saying 2160p would replace
/// it with another 1080p file, again and again. Each such Release is refused for the Part
/// once, and never taken again.
#[tokio::test(start_paused = true)]
async fn a_file_below_the_level_its_release_claimed_is_refused_and_never_taken_again() {
    let levels = json!([{"resolution": "2160p"}, {"resolution": "1080p"}]);
    let mut h = Harness::new(Way::Feed, profile(levels)).await.at_once();
    h.read_containers_as(Reads {
        width: 1920,
        height: 800,
        ..Reads::DUNE
    });
    let start = now();
    h.at(start, vec![offer("A", "2160p", 20, start)]).await;
    h.complete(start + HOUR, 20).await;
    let later = start + WEEK;
    h.at(later, vec![offer("A", "2160p", 20, later)]).await;
    h.at(later, vec![offer("B", "2160p", 20, later)]).await;
    h.complete(later + HOUR, 20).await;
    let latest = later + WEEK;
    h.at(latest, vec![offer("A", "2160p", 20, latest)]).await;
    h.at(latest, vec![offer("B", "2160p", 20, latest)]).await;
    h.at(latest + HOUR, Vec::new()).await;

    assert_eq!(
        h.taken(),
        [
            "Dune.S01E01.2160p.BluRay.x265-A",
            "Dune.S01E01.2160p.BluRay.x265-B"
        ]
    );
    assert_eq!(h.jobs("succeeded").await, 0, "nothing placed");
    let refused: Vec<(String, Option<String>)> = h
        .store
        .call(|c| {
            let mut statement = c.prepare(
                "SELECT json_extract(body, '$.reason'), json_extract(body, '$.compared')
                 FROM refusal ORDER BY id",
            )?;
            let reasons = statement.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
            Ok(reasons.collect::<Result<_, _>>()?)
        })
        .await
        .unwrap();
    assert_eq!(refused.len(), 2, "{refused:?}");
    assert!(
        refused[0]
            .0
            .contains(bowerbird_core::RefusalCause::BelowClaim.as_str()),
        "{refused:?}"
    );
    // #2923: the claimed Level decided, which neither file shows, so no table opens.
    // Mutation: `file_compared` answering for `below_claim`.
    assert_eq!(refused[0].1, None, "{refused:?}");
}

/// #1210: a 40 GB Release is on target over the two hours the 30 GB file held runs, so it
/// is taken to replace it; its own file runs three hours, 13.3 GB/h, no better than the
/// 15 GB/h held. Placed, the next like Release would replace it in turn. It is refused.
#[tokio::test(start_paused = true)]
async fn a_replacement_that_measures_no_better_than_the_file_held_is_refused() {
    let mut h = Harness::new(Way::Feed, profile(json!([uhd()])))
        .await
        .at_once();
    h.read_containers();
    let start = now();
    h.at(start, vec![offer("A", "2160p", 30, start)]).await;
    h.place(start + HOUR, 30).await;
    assert_eq!(h.judged().await, (json!(1), json!(true)), "off target");

    h.read_containers_as(Reads {
        hours: 3,
        ..Reads::DUNE
    });
    let later = start + WEEK;
    h.at(later, vec![offer("B", "2160p", 40, later)]).await;
    h.complete(later + HOUR, 40).await;
    assert_eq!(h.jobs("succeeded").await, 1, "only A placed");
    let reason: String = h
        .store
        .call(|c| {
            Ok(c.query_row(
                "SELECT json_extract(body, '$.reason') FROM refusal",
                [],
                |r| r.get(0),
            )?)
        })
        .await
        .unwrap();
    assert!(reason.contains("score_short · "), "{reason}");
}

/// #1210: the 45 GB file held runs three hours, 15 GB/h, off target. A 40 GB Release is
/// on target over the metadata's two hours, but 13.3 GB/h over the three the file held
/// runs, no better. It is never taken.
#[tokio::test(start_paused = true)]
async fn a_replacement_is_judged_over_the_running_time_of_the_file_held() {
    let mut h = Harness::new(Way::Feed, profile(json!([uhd()])))
        .await
        .at_once();
    h.read_containers_as(Reads {
        hours: 3,
        ..Reads::DUNE
    });
    let start = now();
    h.at(start, vec![offer("A", "2160p", 45, start)]).await;
    h.place(start + HOUR, 45).await;
    assert_eq!(h.judged().await, (json!(1), json!(true)), "off target");

    let later = start + WEEK;
    h.at(later, vec![offer("B", "2160p", 40, later)]).await;
    h.at(later + HOUR, Vec::new()).await;
    assert_eq!(h.taken(), ["Dune.S01E01.2160p.BluRay.x265-A"]);
}

/// An unread video is held to its own size: the same 19 GB film is 9.5 GB/h, under `uhd`.
#[tokio::test]
async fn an_unread_file_is_held_to_its_own_size() {
    let h = Harness::new(Way::Search, profile(json!([uhd()]))).await;
    let start = now();
    h.at(start, vec![offer("A", "2160p", 21, start)]).await;
    h.at(start + HOUR, Vec::new()).await;
    h.place_with_sample(start + HOUR, 19, 2).await;
    assert_eq!(h.jobs("succeeded").await, 0, "refused");
}

/// A 33 GB Release is on target (16.5 GB/h); its 31 GB film alone would not be. Measured as
/// the Release was, the Profile wants nothing better, so the same size is not fetched again.
#[tokio::test]
async fn a_file_placed_on_target_is_not_fetched_again() {
    let h = Harness::new(Way::Search, profile(json!([uhd()]))).await;
    let start = now();
    h.at(start, vec![offer("A", "2160p", 33, start)]).await;
    h.at(start + HOUR, Vec::new()).await;
    h.place_with_sample(start + HOUR, 31, 2).await;
    assert_eq!(h.judged().await, (json!(1), json!(false)));
    let later = start + WEEK;
    h.at(later, vec![offer("B", "2160p", 33, later)]).await;
    h.at(later + HOUR, Vec::new()).await;
    assert_eq!(h.taken(), ["Dune.S01E01.2160p.BluRay.x265-A"]);
}

/// An adopted file is measured by its own size: 19 GB is under `uhd`, so it meets no Level
/// and an open Want wants better.
#[tokio::test]
async fn an_adopted_file_outside_every_level_meets_none() {
    let h = Harness::new(Way::Search, profile(json!([uhd()]))).await;
    h.hold("2160p", 19).await;
    assert_eq!(h.judged().await, (Value::Null, json!(true)));
}

/// A Feed's Release in a later pass, while the Job a Feed started waits for the worker,
/// joins that Job's judgment: before the worker reads the Job, and after it has read what
/// was offered but before it writes what it judged (#847).
// `Paused` blocks the worker's thread, so the poll needs the second one.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_later_feed_pass_reaches_the_job_a_feed_started() {
    for mid_judgment in [false, true] {
        let mut h = Harness::new(Way::Feed, profile(json!([uhd()])))
            .await
            .at_once();
        let paused = Paused::install(&mut h, true);
        let start = now();
        // 15 GB/h, off target; the later one is on it.
        let first = offer("A", "2160p", 30, start - WEEK);
        let better = offer("B", "2160p", 40, start - WEEK);
        h.tracker.publish(vec![first]);
        h.engine.follow(start).await;
        assert_eq!(h.jobs("running").await, 1, "started, not yet judged");

        let later = start + 10 * MINUTE;
        h.tracker.publish(vec![better.clone()]);
        if mid_judgment {
            paused.arm();
            let engine = h.engine.clone();
            let worker = tokio::spawn(async move { engine.tick_at(later).await });
            paused.entered.notified().await;
            h.engine.follow(later).await;
            paused.open.notify_one();
            worker.await.unwrap().unwrap();
        } else {
            h.engine.follow(later).await;
        }
        h.tick(later).await;
        assert_eq!(
            h.taken(),
            std::slice::from_ref(&better.name),
            "mid judgment {mid_judgment}"
        );
    }
}

/// #893: an upgrade to a higher Level lands at a new path, then one on target within it at
/// the same path, taking over its row. Each earlier Job reads Replaced, and History and
/// Activity name the file each upgrade replaced as it was.
#[tokio::test]
async fn an_upgrade_at_a_new_path_and_at_the_same_path_both_read_replaced() {
    let levels = json!([uhd(), {"resolution": "1080p", "min": "2.5GB/h",
                                "max": "10GB/h", "target": "5GB/h"}]);
    let h = Harness::new(Way::Search, profile(levels)).await;
    let mut at = now();
    for (group, resolution, gb) in [("A", "1080p", 8), ("B", "2160p", 26), ("C", "2160p", 39)] {
        h.at(at, vec![offer(group, resolution, gb, at)]).await;
        h.at(at + HOUR, Vec::new()).await;
        h.complete(at + HOUR, gb).await;
        at += WEEK;
    }
    assert_eq!(h.jobs("succeeded").await, 3, "{:?}", h.taken());

    let listed = h
        .call("job_list", json!({ "title_id": h.title_id }))
        .await
        .unwrap();
    let jobs = listed["items"].as_array().unwrap();
    let rows: Vec<_> = jobs
        .iter()
        .map(|job| {
            let replaced: Vec<_> = job["replaced"]
                .as_array()
                .unwrap()
                .iter()
                .map(|file| (file["quality"]["resolution"].clone(), file["bytes"].clone()))
                .collect();
            (job["release_name"].clone(), job["placed"].clone(), replaced)
        })
        .collect();
    assert_eq!(
        rows,
        [
            (
                json!("Dune.S01E01.2160p.BluRay.x265-C"),
                json!("held"),
                vec![(json!("2160p"), json!(26 * GB))]
            ),
            (
                json!("Dune.S01E01.2160p.BluRay.x265-B"),
                json!("replaced"),
                vec![(json!("1080p"), json!(8 * GB))]
            ),
            (
                json!("Dune.S01E01.1080p.BluRay.x265-A"),
                json!("replaced"),
                Vec::new()
            ),
        ],
        "{listed:#}"
    );
    let got = h
        .call(
            "title_get",
            json!({ "title_id": h.title_id, "seasons": [1] }),
        )
        .await
        .unwrap();
    let live = &got["media_files"][0]["path"];
    assert_eq!(&jobs[0]["replaced"][0]["path"], live, "C at B's path");
    assert_ne!(&jobs[1]["replaced"][0]["path"], live, "B at a new path");

    let activity: Vec<Value> = h
        .store
        .call(|c| {
            let mut statement = c.prepare(
                "SELECT json_extract(payload, '$.replaced') FROM event
                 WHERE name = 'release_placed' ORDER BY seq DESC",
            )?;
            let rows = statement.query_map([], |r| r.get::<_, String>(0))?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        })
        .await
        .unwrap()
        .into_iter()
        .map(|replaced| serde_json::from_str(&replaced).unwrap())
        .collect();
    let history: Vec<Value> = jobs.iter().map(|job| job["replaced"].clone()).collect();
    assert_eq!(activity, history, "Activity names what History does");
}

/// A Release refused after a collected choice sends its Job back to search afresh, not to
/// choose again from what it collected and has since forgotten.
#[tokio::test]
async fn a_refusal_after_collecting_searches_afresh_and_takes_the_next() {
    for way in [Way::Feed, Way::Search] {
        let h = Harness::new(way, profile(json!([uhd()]))).await;
        let start = now();
        let (best, next) = (
            offer("A", "2160p", 40, start),
            offer("B", "2160p", 30, start),
        );
        let unreadable = OperationError::new(ErrorKind::InvalidInput, "cannot read the torrent");
        let best_name = best.name.clone();
        h.client.fail_adds_of(&best_name, unreadable);
        h.at(start, vec![best, next.clone()]).await;
        h.tick(start + HOUR + MINUTE).await;
        h.tick(start + HOUR + 2 * MINUTE).await;
        assert_eq!(h.taken(), [best_name.as_str(), &next.name], "{way:?}");
    }
}

/// The search on adding takes the 1080p at once; the 2160p lands in the Feed minutes later,
/// while the 1080p downloads. Once the 1080p is placed, the Feed's 2160p is a better copy of
/// what is held, and the Want is open.
#[tokio::test]
async fn a_feeds_better_release_during_a_download_is_taken_after_placing() {
    let levels = json!([uhd(), {"resolution": "1080p", "min": "2.5GB/h",
                                "max": "10GB/h", "target": "5GB/h"}]);
    let h = Harness::new(Way::Feed, profile(levels)).await;
    let start = now();
    h.tracker.find(vec![offer("A", "1080p", 10, start - HOUR)]);
    h.engine.pace_at(start).await;
    h.tick(start).await;
    assert_eq!(
        h.taken(),
        ["Dune.S01E01.1080p.BluRay.x265-A"],
        "the search on adding"
    );

    // The 2160p lands in the Feed while the 1080p downloads.
    let later = start + 10 * MINUTE;
    h.tracker.publish(vec![offer("B", "2160p", 40, later)]);
    h.engine.follow(later).await;
    h.tick(later).await;

    h.place(later + MINUTE, 10).await;
    for at in [later + HOUR, later + 2 * HOUR, later + 3 * HOUR] {
        h.engine.follow(at).await;
        h.tick(at).await;
    }
    assert_eq!(
        h.taken(),
        [
            "Dune.S01E01.1080p.BluRay.x265-A",
            "Dune.S01E01.2160p.BluRay.x265-B"
        ],
        "the Feed's 2160p, once the 1080p is held"
    );
}

/// 2160p, then a 1080p on target at 10 GB.
fn two_levels() -> Value {
    json!([uhd(), {"resolution": "1080p", "min": "2.5GB/h", "max": "10GB/h",
                   "target": "5GB/h"}])
}

/// The search on adding takes `A`'s 1080p at once; `group`'s `resolution` of `gb` GB lands
/// in the Feed while it downloads. Answers when it landed.
async fn kept_while_downloading(h: &Harness, group: &str, resolution: &str, gb: u64) -> i64 {
    let start = now();
    h.tracker.find(vec![offer("A", "1080p", 10, start - HOUR)]);
    h.engine.pace_at(start).await;
    h.tick(start).await;
    let later = start + 10 * MINUTE;
    h.tracker.publish(vec![offer(group, resolution, gb, later)]);
    h.engine.follow(later).await;
    h.tick(later).await;
    later
}

/// Where a restart falls, from the download to the next Decide.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Cut {
    Downloading,
    /// The Job placed and ended; what it kept is not yet judged.
    Placed,
    /// Judged: a Feed's Job waits to choose.
    Judged,
}

/// #1469: the Feed's 2160p a downloading Job kept is taken wherever a restart falls between
/// the download and the next Decide.
#[tokio::test]
async fn a_restart_between_placing_and_the_next_decide_keeps_the_feeds_better_release() {
    for cut in [Cut::Downloading, Cut::Placed, Cut::Judged] {
        let mut h = Harness::new(Way::Feed, profile(two_levels())).await;
        let later = kept_while_downloading(&h, "B", "2160p", 40).await;
        if cut == Cut::Downloading {
            h.restart();
        }
        h.finish(10);
        // One round places; the next judges what the Job kept.
        h.engine.tick_at(later + MINUTE).await.unwrap();
        assert_eq!(h.jobs("succeeded").await, 1, "{cut:?}: placed");
        if cut == Cut::Placed {
            h.restart();
        }
        h.engine.tick_at(later + MINUTE).await.unwrap();
        assert_eq!(h.jobs("running").await, 1, "{cut:?}: a Feed's Job waits");
        if cut == Cut::Judged {
            h.restart();
        }
        for at in [later + HOUR, later + 2 * HOUR] {
            h.tick(at).await;
        }
        assert_eq!(
            h.taken(),
            [
                "Dune.S01E01.1080p.BluRay.x265-A",
                "Dune.S01E01.2160p.BluRay.x265-B"
            ],
            "{cut:?}"
        );
    }
}

/// #1469: a kept Release no better than the placed file starts nothing, before or after a
/// restart.
#[tokio::test]
async fn a_placed_jobs_alternative_no_better_than_its_file_starts_nothing() {
    let mut h = Harness::new(Way::Feed, profile(two_levels())).await;
    let later = kept_while_downloading(&h, "C", "1080p", 10).await;
    h.place(later + MINUTE, 10).await;
    h.restart();
    for at in [later + HOUR, later + 2 * HOUR] {
        h.tick(at).await;
    }
    assert_eq!(h.taken(), ["Dune.S01E01.1080p.BluRay.x265-A"]);
    assert_eq!(h.jobs("running").await, 0, "no Job for it");
}

/// #1448: a Feed's better Release that lands while the Job places is kept too, and taken
/// once the file is held.
#[tokio::test]
async fn a_feeds_better_release_while_placing_is_taken_after_placing() {
    let h = Harness::new(Way::Feed, profile(two_levels())).await;
    let start = now();
    h.tracker.find(vec![offer("A", "1080p", 10, start - HOUR)]);
    h.engine.pace_at(start).await;
    h.tick(start).await;
    h.finish(10);
    // The worker's round places apart and leaves the Job at Process meanwhile.
    let later = start + 10 * MINUTE;
    h.engine.round_at(later).await.unwrap();
    h.tracker.publish(vec![offer("B", "2160p", 40, later)]);
    h.engine.follow(later).await;
    h.tick(later + MINUTE).await;
    assert_eq!(h.jobs("succeeded").await, 1, "placed");
    for at in [later + HOUR, later + 2 * HOUR] {
        h.tick(at).await;
    }
    assert_eq!(
        h.taken(),
        [
            "Dune.S01E01.1080p.BluRay.x265-A",
            "Dune.S01E01.2160p.BluRay.x265-B"
        ]
    );
}

/// #1668: a search that found many acceptable Releases fills the Job's alternatives. A
/// Feed's better Release during the download is still kept and taken after placing.
#[tokio::test]
async fn a_feeds_better_release_is_kept_beside_a_full_list_of_alternatives() {
    let h = Harness::new(Way::Feed, profile(two_levels())).await;
    let start = now();
    let mut found = vec![offer("A", "1080p", 10, start - HOUR)];
    for n in 0..25 {
        found.push(offer(&format!("G{n}"), "1080p", 6, start - HOUR));
    }
    h.tracker.find(found);
    h.engine.pace_at(start).await;
    h.tick(start).await;
    assert_eq!(h.taken(), ["Dune.S01E01.1080p.BluRay.x265-A"]);
    let later = start + 10 * MINUTE;
    h.tracker.publish(vec![offer("B", "2160p", 40, later)]);
    h.engine.follow(later).await;
    h.tick(later).await;
    h.place(later + MINUTE, 10).await;
    for at in [later + HOUR, later + 2 * HOUR, later + 3 * HOUR] {
        h.tick(at).await;
    }
    assert_eq!(
        h.taken(),
        [
            "Dune.S01E01.1080p.BluRay.x265-A",
            "Dune.S01E01.2160p.BluRay.x265-B"
        ],
        "the Feed's 2160p, once the 1080p is held"
    );
}

/// #2252's Level: 4K of 4 to 45 GB/h near 9, HDR preferred when `prefer_hdr`. A two-hour
/// film is on target at 16.2 to 19.8 GB.
fn hdr_level(prefer_hdr: bool) -> Value {
    json!([{"resolution": "2160p", "min": "4GB/h", "max": "45GB/h", "target": "9GB/h",
            "prefer_hdr": prefer_hdr}])
}

/// `Dune.S01E01.2160p.WEB-DL[.HDR10].x265-{group}` of `gb` GB, published at `at`.
fn web(group: &str, hdr: bool, gb: u64, at: i64) -> Release {
    let hdr = if hdr { ".HDR10" } else { "" };
    Release {
        bytes: Some(gb * GB),
        published_at: Some(date::timestamp(at)),
        ..common::release_from(
            "tracker",
            &format!("Dune.S01E01.2160p.WEB-DL{hdr}.x265-{group}"),
        )
    }
}

/// The name [`web`] gives.
fn web_name(group: &str, hdr: bool) -> String {
    web(group, hdr, 1, 0).name
}

/// What is held (GB, HDR, read), whether the Want is done, what is offered (group, HDR,
/// GB), and the group taken; through the Feed and a search, the clock past choosing.
async fn hdr_example(
    prefer_hdr: bool,
    held: Option<(u64, Option<&str>, bool)>,
    done: bool,
    offers: &[(&str, bool, u64)],
    taken: Option<&str>,
) {
    hdr_ways(prefer_hdr, held, done, offers, [taken, taken]).await;
}

/// [`hdr_example`] with the group taken through the Feed, then through a search.
async fn hdr_ways(
    prefer_hdr: bool,
    held: Option<(u64, Option<&str>, bool)>,
    done: bool,
    offers: &[(&str, bool, u64)],
    taken_by_way: [Option<&str>; 2],
) {
    for (way, taken) in [Way::Feed, Way::Search].into_iter().zip(taken_by_way) {
        let h = Harness::new(way, profile(hdr_level(prefer_hdr))).await;
        if let Some((gb, hdr, read)) = held {
            h.hold_2160p(gb, hdr, read).await;
        }
        if done {
            h.fulfill().await;
        }
        let start = now();
        let releases = (offers.iter())
            .map(|&(group, hdr, gb)| web(group, hdr, gb, start))
            .collect();
        h.at(start, releases).await;
        h.at(start + HOUR + MINUTE, vec![]).await;
        let want: Vec<String> = taken
            .map(|group| web_name(group, offers.iter().any(|o| o.0 == group && o.1)))
            .into_iter()
            .collect();
        assert_eq!(h.taken(), want, "{way:?}: {held:?} {offers:?}");
    }
}

/// #2252: in a Level that prefers HDR, an HDR copy a little off target, 1130, ranks before
/// an SDR one on target, 1000.
///
/// Mutation: `hdr` read as 0: B, on target, is taken.
#[tokio::test]
async fn an_hdr_release_off_target_ranks_before_an_sdr_one_on_target() {
    let offers = [("A", true, 23), ("B", false, 18)];
    hdr_example(true, None, false, &offers, Some("A")).await;
}

/// #2252: with the option off, HDR decides nothing: the copy on target is taken.
///
/// Mutation: `Fit::hdr_preferred` set without reading `prefer_hdr`: A is taken.
#[tokio::test]
async fn a_level_with_prefer_hdr_off_ranks_as_before() {
    let offers = [("A", true, 23), ("B", false, 18)];
    hdr_example(false, None, false, &offers, Some("B")).await;
}

/// #2252: HDR is preferred, not required: an SDR copy is taken when it is all there is.
///
/// Mutation: an SDR Release refused at a Level that prefers HDR: nothing is taken.
#[tokio::test]
async fn an_sdr_release_is_taken_when_nothing_else_is_listed() {
    hdr_example(true, None, false, &[("B", false, 30)], Some("B")).await;
}

/// #2252: a held HDR file off target, 1033, is not replaced by an SDR copy on target, 1000:
/// short of the upgrade threshold.
///
/// Mutation: `hdr` read as 0: B replaces it.
#[tokio::test]
async fn an_sdr_release_never_replaces_held_hdr() {
    let held = Some((30, Some("hdr10"), true));
    hdr_example(true, held, false, &[("B", false, 18)], None).await;
}

/// #2756: points make no file look for better, so a done Want's SDR file on target, 1000,
/// is not searched for HDR. A Feed judges every held file: its HDR copy, 1186, replaces it.
///
/// Mutation: `wants_better_when_done` counting a file without HDR at a Level that prefers
/// it: the search takes A. A Feed judging only files that want better: the Feed takes none.
#[tokio::test]
async fn a_done_wants_sdr_file_on_target_is_not_searched_for_hdr_but_a_feeds_copy_replaces_it() {
    let held = Some((18, None, true));
    hdr_ways(true, held, true, &[("A", true, 19)], [Some("A"), None]).await;
}

/// #2792: the one `title.search` after an adoption or a tuning save asks for what no search
/// looks for: the HDR copy on target, 1200, replaces the done Want's SDR file on target, 1000,
/// by the score rule, as the Feed's does above.
///
/// Mutation: `search_once` taking only a file that wants better: nothing is searched or taken.
#[tokio::test]
async fn a_title_search_takes_a_copy_scoring_the_minimum_increase_more() {
    let h = Harness::new(Way::Search, profile(hdr_level(true))).await;
    h.hold_2160p(18, None, true).await;
    h.fulfill().await;
    let start = now();
    h.tracker.publish(vec![web("A", true, 19, start)]);
    h.tracker.find(h.tracker.feed.lock().unwrap().clone());

    let queued = (h
        .engine
        .queue_searches(vec![h.title_id.clone()], bowerbird_engine::OWN))
    .await
    .unwrap();
    assert_eq!(queued, 1);
    let engine = h.engine.clone();
    let mut running = tokio::spawn(async move { engine.run_tasks().await });
    let ran = tokio::time::timeout(Duration::from_secs(30), async {
        loop {
            h.tick(start).await;
            if tokio::time::timeout(Duration::from_millis(100), &mut running)
                .await
                .is_ok()
            {
                return;
            }
        }
    });
    ran.await.expect("the Task ends once its search has");

    assert_eq!(h.tracker.searches(), 1);
    assert_eq!(h.taken(), [web_name("A", true)]);
}

/// #2657: a held file whose headers no scan has read is scored from its name, which states
/// no HDR: off target, 833, an SDR copy on target, 1000, replaces it, as once read as SDR.
///
/// Mutation: an unread file scored with `hdr`: 1033 keeps it.
#[tokio::test]
async fn held_hdr_unread_is_scored_from_its_name() {
    hdr_example(
        true,
        Some((30, None, false)),
        false,
        &[("B", false, 18)],
        Some("B"),
    )
    .await;
    hdr_example(
        true,
        Some((30, None, true)),
        false,
        &[("B", false, 18)],
        Some("B"),
    )
    .await;
}

/// #2252: a held file whose name states no HDR has three readings in `title_get`: not
/// known while its headers are unread or their read failed, SDR once a read states its
/// color.
///
/// Mutation: `hdr_unread` served as false: the unread file reads as SDR. `hdr_unread`
/// taking any read as stated: the failed read reads as SDR.
#[tokio::test]
async fn a_held_file_with_unread_headers_and_no_hdr_in_its_name_reads_not_known() {
    let h = Harness::new(Way::Feed, profile(hdr_level(true))).await;
    h.hold_2160p(18, None, false).await;
    assert_eq!(h.served_hdr().await, (Value::Null, json!(true)), "unread");
    h.read_failed().await;
    assert_eq!(
        h.served_hdr().await,
        (Value::Null, json!(true)),
        "read failed"
    );
    h.hold_2160p(18, None, true).await;
    assert_eq!(h.served_hdr().await, (Value::Null, json!(false)), "read");
    h.hold_2160p(18, Some("hdr10"), false).await;
    let hdr = (json!("hdr10"), json!(false));
    assert_eq!(h.served_hdr().await, hdr, "HDR by its name");
}

/// #2657: a held file whose headers could not be read is scored from its name: an SDR copy
/// on target, 1000, replaces it off target, 833.
#[tokio::test]
async fn a_held_file_whose_header_read_failed_is_scored_from_its_name() {
    for way in [Way::Feed, Way::Search] {
        let h = Harness::new(way, profile(hdr_level(true))).await;
        h.hold_2160p(30, None, false).await;
        h.read_failed().await;
        let start = now();
        h.at(start, vec![web("B", false, 18, start)]).await;
        h.at(start + HOUR + MINUTE, vec![]).await;
        assert_eq!(h.taken(), [web_name("B", false)], "{way:?}");
    }
}

/// #2408: a held file whose headers were read and state no color, named with no HDR word,
/// has HDR not known. #2756: it is scored from its name, 1000, so a Feed's HDR copy on
/// target, 1186, replaces it; a search never looks for one.
///
/// Mutation: `hdr_unread` taking any read as stated: `title_get` serves `hdr_unread` false.
#[tokio::test]
async fn under_prefer_hdr_a_feeds_hdr_copy_replaces_a_file_whose_headers_state_no_color_by_score() {
    for (way, taken) in [
        (Way::Feed, vec![web_name("A", true)]),
        (Way::Search, vec![]),
    ] {
        let h = Harness::new(way, profile(hdr_level(true))).await;
        h.hold_2160p(18, None, false).await;
        h.headers_read(false).await;
        assert_eq!(h.served_hdr().await, (Value::Null, json!(true)), "{way:?}");
        let start = now();
        h.at(start, vec![web("A", true, 19, start)]).await;
        h.at(start + HOUR + MINUTE, vec![]).await;
        assert_eq!(h.taken(), taken, "{way:?}");
    }
}

/// #2252: a done Want's SDR file on target is `available`, and the backlog search never searches
/// it for HDR.
///
/// Mutation: a file without HDR at a Level that prefers it counted in `off_target`: the Want
/// reads Off target and is searched.
#[tokio::test]
async fn held_sdr_on_target_reads_done_and_is_not_searched() {
    let h = Harness::new(Way::Feed, profile(hdr_level(true))).await;
    h.hold_2160p(18, None, true).await;
    h.fulfill().await;
    let start = now();
    for at in (0..24 * HOUR).step_by(15 * 60) {
        h.engine.pace_at(start + at).await;
        h.tick(start + at).await;
    }
    assert_eq!(h.tracker.searches(), 0);
    let word = h.want_word().await;
    assert_eq!(word, "available");
}

/// #2252: a done Want's HDR file off target, 1033, reads Off target and takes an HDR copy on
/// target, 1200, never the SDR one on it, 1000.
///
/// Mutation: `hdr` read as 0: B is taken.
#[tokio::test]
async fn held_hdr_off_target_reads_off_target_and_takes_an_hdr_copy_nearer() {
    let h = Harness::new(Way::Feed, profile(hdr_level(true))).await;
    let held = Some((30, Some("hdr10"), true));
    h.hold_2160p(30, Some("hdr10"), true).await;
    h.fulfill().await;
    assert_eq!(h.want_word().await, "off_target");
    hdr_example(true, held, true, &[("B", false, 18)], None).await;
    let offers = [("A", true, 18), ("B", false, 18)];
    hdr_example(true, held, true, &offers, Some("A")).await;
}

/// #2252 (2.6): a Release taken for its HDR, 700 over a held SDR file off target at 500,
/// whose file's headers say SDR measures 500, no better: the held file stays, and an ask
/// does not take it again.
///
/// Mutation: Verify keeping the claimed HDR: the SDR file is placed over the one held.
/// The refusal not read by `decide::judge`: the fake client fails it for adding A again and
/// again.
#[tokio::test(start_paused = true)]
async fn a_release_claiming_hdr_whose_file_has_none_leaves_a_held_file_it_does_not_better() {
    let mut h = Harness::new(Way::Feed, profile(hdr_level(true)))
        .await
        .at_once();
    h.hold_2160p(13, None, true).await;
    h.fulfill().await;
    h.read_containers_as(reads_sdr());
    let start = now();
    h.at(start, vec![web("A", true, 13, start)]).await;
    assert_eq!(h.taken(), [web_name("A", true)]);
    h.complete(start + HOUR, 13).await;
    assert_eq!(h.jobs("succeeded").await, 0, "not placed");
    let reason: String = h
        .store
        .call(|c| {
            Ok(c.query_row(
                "SELECT json_extract(body, '$.reason') FROM refusal",
                [],
                |r| r.get(0),
            )?)
        })
        .await
        .unwrap();
    assert!(reason.contains("score_short · "), "{reason}");
    let _ = h.engine.search_title(h.title_id.clone()).await;
    h.tick(start + 2 * HOUR).await;
    assert_eq!(h.taken(), [web_name("A", true)], "not taken again");
}

/// #2252: a held file on target whose HDR is not known yet wants nothing better, so no
/// search looks for an HDR copy. #2756: scored from its name, 1000, it is replaced by a
/// Feed's HDR copy on target, 1186.
///
/// Mutation: `wants_better` counting a file not known to have HDR at a Level that prefers
/// it: the search takes A.
#[tokio::test]
async fn held_unread_on_target_is_not_searched_for_hdr_but_a_feeds_copy_replaces_it() {
    let held = Some((18, None, false));
    hdr_ways(true, held, false, &[("A", true, 19)], [Some("A"), None]).await;
}

/// #2252: off target, an unread file is scored from its name, 833, and an HDR copy on
/// target, 1200, replaces it.
#[tokio::test]
async fn held_unread_off_target_takes_an_hdr_release_nearer_the_target() {
    let held = Some((30, None, false));
    hdr_example(true, held, false, &[("A", true, 18)], Some("A")).await;
}

/// #2756: an open Want's file read as SDR on target wants nothing better for HDR, so no
/// search looks for an HDR copy. A Feed's HDR copy, 1186, replaces it by score.
///
/// Mutation: `wants_better` counting a file without HDR at a Level that prefers it: the
/// search takes A. A Feed judging only files that want better: the Feed takes none.
#[tokio::test]
async fn an_open_wants_sdr_file_on_target_is_not_searched_for_hdr_but_a_feeds_copy_replaces_it() {
    let held = Some((18, None, true));
    hdr_ways(true, held, false, &[("A", true, 19)], [Some("A"), None]).await;
}

/// Container reads whose headers show no HDR.
fn reads_sdr() -> Reads {
    Reads {
        color: Some(Color {
            dolby_vision: false,
            hdr: None,
            silent: false,
        }),
        ..Reads::DUNE
    }
}

/// #2252 (2.6): a Release claiming HDR whose file has none is not refused for the
/// mismatch: with nothing held it is placed.
///
/// Mutation: Verify refusing a file whose HDR differs from its name: nothing is placed.
#[tokio::test(start_paused = true)]
async fn a_release_claiming_hdr_whose_file_has_none_is_placed_when_nothing_is_held() {
    let mut h = Harness::new(Way::Feed, profile(hdr_level(true)))
        .await
        .at_once();
    h.read_containers_as(reads_sdr());
    let start = now();
    h.at(start, vec![web("A", true, 18, start)]).await;
    assert_eq!(h.taken(), [web_name("A", true)]);
    h.complete(start + HOUR, 18).await;
    assert_eq!(h.jobs("succeeded").await, 1, "placed");
    assert_eq!(
        h.served_hdr().await,
        (Value::Null, json!(false)),
        "as measured"
    );
}

/// #2252 (2.6): the same Release against a held SDR file off target replaces it, being
/// nearer the target by more than the band as measured.
///
/// Mutation: Verify refusing a file whose HDR differs from its name: the held file stays.
#[tokio::test(start_paused = true)]
async fn a_release_claiming_hdr_whose_file_has_none_replaces_a_held_file_off_target() {
    let mut h = Harness::new(Way::Feed, profile(hdr_level(true)))
        .await
        .at_once();
    h.hold_2160p(30, None, true).await;
    h.fulfill().await;
    h.read_containers_as(reads_sdr());
    let start = now();
    h.at(start, vec![web("A", true, 18, start)]).await;
    assert_eq!(h.taken(), [web_name("A", true)]);
    h.complete(start + HOUR, 18).await;
    assert_eq!(h.jobs("succeeded").await, 1, "placed over the held file");
}

impl Harness {
    /// The Want's state as `want_get` serves it.
    async fn want_word(&self) -> Value {
        let title_id = self.title_id.clone();
        let want = self.store.call(move |c| want::of_title(c, &title_id));
        let id = want.await.unwrap().unwrap().id;
        let got = self
            .call("want_get", json!({ "want_id": id }))
            .await
            .unwrap();
        got["want"]["state"].clone()
    }
}
