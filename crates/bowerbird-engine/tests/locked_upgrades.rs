//! A show brought in from a Sonarr and set Locked: never upgraded, while its missing episodes
//! are still fetched under its Profile.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

use crate::common;

use std::ops::Deref;
use std::sync::{Arc, Mutex};

use bowerbird_compare::import::{
    EpisodeMonitoring, FoundFile, SeasonMonitoring, ShowMonitoring, SourceItem, import_item,
};
use bowerbird_core::fake::{FakeFeed, FakeMetadataSource};
use bowerbird_core::id::{MediaPathId, PartId, ProfileId, TitleId};
use bowerbird_core::plugin::{
    PartMetadata, ReleaseDates, ShowStatus, TitleMetadata, TrackerProtocol,
};
use bowerbird_core::{ExternalIds, Kind, LibraryPath, PartNumber};
use bowerbird_titles::want;
use common::{Answering, Rig, World, levels, now, unsized_release};
use futures::FutureExt as _;
use futures::future::BoxFuture;
use serde_json::{Value, json};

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
            status: Some(ShowStatus::Continuing),
            ids: ExternalIds {
                tvdb_id: Some(TVDB),
                ..ExternalIds::default()
            },
            parts: (1..=3).map(episode).collect(),
            ..TitleMetadata::new(Kind::Show, "Ember Cove", Some(2024))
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
            ended: false,
        }),
        files: Vec::new(),
        tags: Vec::new(),
        root_folder: None,
        folder: None,
        media_path_id: None,
        quality_profile: None,
    }
}

struct Harness {
    rig: Rig,
    tracker: Arc<FakeFeed>,
    /// Run by the next search before it answers, as a change committing while the worker
    /// searches.
    during: Arc<Mutex<Option<BoxFuture<'static, ()>>>>,
    held: Vec<u32>,
    /// False: Sonarr does not monitor the show, so it comes in Locked with no Profile
    /// and no Want.
    monitored: bool,
}

impl Deref for Harness {
    type Target = Rig;

    fn deref(&self) -> &Rig {
        &self.rig
    }
}

/// How a Job ends when no Part it holds is wanted any more.
fn ended() -> (String, Option<String>) {
    let why = "no part it holds is wanted any more";
    ("canceled".into(), Some(why.into()))
}

impl Harness {
    /// Episodes `held` on disk at 1080p, under a Profile that wants 2160p; every search finds
    /// `found`.
    fn new(held: &[u32], found: &[&str]) -> Self {
        let tracker = FakeFeed::finding(found.iter().map(|name| unsized_release(name)).collect());
        let during: Arc<Mutex<Option<BoxFuture<'static, ()>>>> = Arc::default();
        let (feed, first) = (tracker.clone(), during.clone());
        let answering = Answering::over(tracker.clone(), move |query| {
            let (feed, query) = (feed.clone(), query.clone());
            let first = first.lock().unwrap().take();
            async move {
                if let Some(first) = first {
                    first.await;
                }
                feed.search(&query).await
            }
            .boxed()
        });
        let uhd = json!({ "uhd": levels(&["2160p", "1080p"]) });
        let rig = Rig::with(World::new(), uhd, |plugins| {
            plugins.metadata_source = metadata();
            plugins.trackers = common::trackers(vec![("tracker", answering)]);
        });
        Self {
            rig,
            tracker,
            during,
            held: held.to_vec(),
            monitored: true,
        }
    }

    async fn import(&self) {
        let mut found = Vec::new();
        for &number in &self.held {
            let path = format!("Ember Cove/Season 1/Ember.Cove.S01E0{number}.1080p.WEB-DL-GRP.mkv");
            let on_disk = self.path("films").join(&path);
            std::fs::create_dir_all(on_disk.parent().unwrap()).unwrap();
            std::fs::write(&on_disk, b"video").unwrap();
            found.push(FoundFile {
                media_path_id: MediaPathId::new("films"),
                path: LibraryPath::new(path),
                bytes: 5,
                episodes: vec![PartNumber { season: 1, number }],
                read: Some(bowerbird_library::FileRead::unread()),
                imported_at: None,
                told: Default::default(),
                tracker: None,
            });
        }
        let mut item = sonarr_item(&self.held);
        item.monitored = self.monitored;
        self.store
            .call(move |connection| {
                let transaction = connection.transaction()?;
                let profile_id = ProfileId::new("uhd");
                let by = Some("local");
                let brought = import_item(&transaction, &item, &found, &[], &profile_id, by)?;
                transaction.commit()?;
                Ok(brought)
            })
            .await
            .unwrap();
    }

    async fn lock(&self) {
        let title_id = self.title_id().await;
        self.call(
            "title_update",
            json!({ "title_id": title_id, "locked": true }),
        )
        .await;
    }

    /// The engine at a round a minute for `hours` from `start`.
    async fn hours(&self, start: i64, hours: i64) {
        for at in (0..hours * HOUR).step_by(15 * 60) {
            self.pace(start + at).await;
        }
    }

    /// The episode numbers the Job that took `release` holds.
    async fn held_by(&self, release: &str) -> Vec<u32> {
        let release = release.to_owned();
        let mut held: Vec<u32> = self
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
        self.store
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

    async fn title_id(&self) -> TitleId {
        self.store
            .call(|c| {
                let ids = ExternalIds {
                    tvdb_id: Some(TVDB),
                    ..ExternalIds::default()
                };
                Ok(want::find(c, Kind::Show, "-", None, &ids)?.unwrap().id)
            })
            .await
            .unwrap()
    }

    /// What each changed Profile and each unlock in Activity says, oldest first.
    async fn changes(&self) -> Vec<String> {
        self.store
            .call(|c| {
                let mut statement = c.prepare(
                    "SELECT json_extract(payload, '$.change') FROM event
                     WHERE name IN ('title.profile_updated', 'title.unlocked')
                       AND json_extract(payload, '$.change') IS NOT NULL ORDER BY seq",
                )?;
                let rows = statement.query_map([], |r| r.get(0))?;
                Ok(rows.collect::<Result<Vec<_>, _>>()?)
            })
            .await
            .unwrap()
    }

    /// Matched first: a Want not matched is never searched.
    async fn title_search(&self) {
        self.engine.pace_at(now()).await;
        let title_id = self.title_id().await;
        self.call("title_search", json!({ "title_id": title_id }))
            .await;
    }

    /// `title_list_wanted`'s `progress.wants_better`, each file's `wants_better` in `title_read`, and
    /// how many Titles `title_list`'s `wants_better` lists.
    async fn wanting_better(&self) -> (Value, Vec<Value>, Value) {
        let listed = self.call("title_list_wanted", json!({})).await;
        let progress = listed["items"][0]["progress"]["wants_better"].clone();
        let title_id = self.title_id().await;
        let input = json!({ "title_id": title_id, "held_or_wanted": true });
        let got = self.call("title_read", input).await;
        let files = got["media_files"].as_array().unwrap();
        let flags = files.iter().map(|file| file["wants_better"].clone());
        let titles = self
            .call("title_list", json!({ "wants_better": true }))
            .await;
        (progress, flags.collect(), titles["total"].clone())
    }
}

/// Held files under a Profile that wants better want better only while the Title may be
/// upgraded. An upgrade Job still waiting for its search when its show is set Locked ends
/// without one, and neither the worker nor an ask starts another.
#[tokio::test(start_paused = true)]
async fn a_show_set_locked_wants_nothing_better_and_is_never_searched() {
    let h = Harness::new(&[1, 2, 3], &[SINGLE]);
    h.import().await;
    let upgraded = (json!(3), vec![json!(true); 3], json!(1));
    assert_eq!(h.wanting_better().await, upgraded, "not locked");
    h.title_search().await;
    assert_eq!(h.jobs().await.len(), 1, "an upgrade job waits to search");

    h.lock().await;
    let kept = (json!(0), vec![json!(false); 3], json!(0));
    assert_eq!(h.wanting_better().await, kept, "Locked");
    h.hours(now(), 1).await;
    assert_eq!(h.jobs().await, [ended()], "Locked: the waiting job");
    h.hours(now() + HOUR, 24).await;
    assert_eq!(h.jobs().await, [ended()], "Locked: the worker");
    h.title_search().await;
    assert_eq!(h.jobs().await, [ended()], "Locked: an ask");
    assert_eq!(h.tracker.searches(), 0, "never searched");
}

/// Set Locked before anything ran, a show held whole starts no Job.
#[tokio::test(start_paused = true)]
async fn a_locked_show_held_whole_is_never_searched() {
    let h = Harness::new(&[1, 2, 3], &[SINGLE]);
    h.import().await;
    h.lock().await;
    h.hours(now(), 24).await;
    assert_eq!(h.jobs().await, [], "the worker");
    h.title_search().await;
    assert_eq!(h.jobs().await, [], "an ask");
}

/// A show set Locked while its upgrade Job searches ends the Job as above, not as a
/// failed search judged against the Title it read before.
#[tokio::test(start_paused = true)]
async fn an_upgrade_searching_when_its_show_is_locked_ends() {
    let h = Harness::new(&[1, 2, 3], &[]);
    h.import().await;
    let (store, title_id) = (h.store.clone(), h.title_id().await);
    let locking = store.call(move |c| {
        let change = want::TitleChange {
            locked: Some(true),
            ..want::TitleChange::default()
        };
        want::set_title_in(c, &title_id, &change)
    });
    *h.during.lock().unwrap() = Some(async move { drop(locking.await.unwrap()) }.boxed());
    h.title_search().await;
    h.hours(now(), 1).await;
    assert_eq!(h.tracker.searches(), 1, "Locked mid-search");
    assert_eq!(h.jobs().await, [ended()]);
}

/// A Locked show takes a pack only for what is missing: episode 1 keeps its file.
#[tokio::test(start_paused = true)]
async fn a_pack_is_taken_for_every_episode_unless_the_show_is_locked() {
    for (locked, taken_for) in [(true, vec![2, 3]), (false, vec![1, 2, 3])] {
        let h = Harness::new(&[1], &[PACK]);
        h.import().await;
        if locked {
            h.lock().await;
        }
        h.title_search().await;
        h.hours(now(), 6).await;
        assert_eq!(h.taken(), [PACK], "locked: {locked}");
        assert_eq!(h.held_by(PACK).await, taken_for, "locked: {locked}");
    }
}

/// An upgrade running when its show is set Locked ends as any Job whose Parts are no longer
/// wanted, and lets go of its Download.
#[tokio::test(start_paused = true)]
async fn an_upgrade_running_when_its_show_is_locked_ends() {
    let h = Harness::new(&[1, 2, 3], &[SINGLE]);
    h.import().await;
    h.title_search().await;
    h.hours(now(), 6).await;
    assert_eq!(h.taken(), [SINGLE], "upgrading");
    assert_eq!(h.jobs().await[0].0, "running");

    h.lock().await;
    h.hours(now() + 6 * HOUR, 1).await;
    let jobs = h.jobs().await;
    assert_eq!(jobs[0], ended(), "{jobs:?}");
    assert!(jobs.iter().all(|(state, _)| state != "running"), "{jobs:?}");
    assert_eq!(h.client.removed().len(), 1, "its download let go");
}

/// Unlocking searches only for better files: not for the missing episode 3, which Locked never
/// kept from being searched for, nor for episode 1, which a person picked.
#[tokio::test(start_paused = true)]
async fn unlocking_a_show_searches_only_for_better_files_and_keeps_a_pick() {
    let h = Harness::new(&[1, 2], &[]);
    h.import().await;
    h.lock().await;
    let title_id = h.title_id().await;
    let id = title_id.clone();
    (h.store)
        .call(move |c| {
            let mut picked = want::parts(c, &id)?;
            picked.retain(|part| part.number == Some(1));
            let picked: Vec<PartId> = picked.into_iter().map(|part| part.id).collect();
            want::set_picked(c, &picked, true)
        })
        .await
        .unwrap();
    h.engine.pace_at(now()).await;

    let unlock = json!({ "title_id": title_id, "locked": false });
    h.call("title_update", unlock).await;
    let (searched, picked) = (h.store)
        .call(move |c| {
            let mut statement = c.prepare("SELECT part_id FROM job_part")?;
            let ids = statement.query_map([], |row| row.get::<_, PartId>(0))?;
            let ids = ids.collect::<Result<Vec<_>, _>>()?;
            let mut searched = Vec::new();
            for id in ids {
                searched.push(want::part(c, &id)?.number);
            }
            Ok((searched, want::picked(c, &title_id)?.len()))
        })
        .await
        .unwrap();
    assert_eq!(searched, [Some(2)]);
    assert_eq!(picked, 1, "the pick stays");
}

/// One `title_update` with a Profile and Locked off is an ask, as a new Profile is: it
/// searches a held show at once with one season search, whether it had that Profile and a Want
/// or neither.
/// Its answer says a search started and names the Want a Profile gave a Title with none;
/// `title_read` and Activity say so alike. Called again it changes and searches nothing.
#[tokio::test(start_paused = true)]
async fn upgrades_turned_on_with_a_profile_search_once_with_a_want_or_none() {
    for monitored in [true, false] {
        let mut h = Harness::new(&[1, 2, 3], &[]);
        h.monitored = monitored;
        h.import().await;
        if monitored {
            h.lock().await;
        }
        let case = if monitored {
            "with a want"
        } else {
            "with none"
        };
        // Matched, as on a live instance; Locked, nothing is searched.
        h.hours(now() - HOUR, 1).await;
        assert_eq!(h.tracker.searches(), 0, "{case}: Locked");

        let title_id = h.title_id().await;
        let on = json!({ "title_id": title_id, "profile_id": "uhd", "locked": false });
        let answer = h.call("title_update", on.clone()).await;
        let jobs = answer["jobs"].as_array().unwrap().len();
        assert_eq!(jobs, 1, "{case}, turned on: {answer:#}");
        assert!(
            answer["search"].is_object(),
            "{case}, turned on: {answer:#}"
        );
        let want_id = answer["jobs"][0]["want_id"].clone();
        let got = h.call("title_read", json!({ "want_id": want_id })).await;
        let attempt = &got["want"]["last_attempt"]["outcome"];
        assert_eq!(attempt, "searching", "{case}, turned on: {got:#}");
        let said = answer["change"].as_str().unwrap();
        let searched = said.replacen("locked off · ", "", 1);
        assert_eq!(h.changes().await, [searched], "{case}, turned on");

        h.pace(now()).await;
        let queries = h.tracker.queries();
        assert_eq!(queries.len(), 1, "{case}, at once: {queries:?}");
        let asked = (queries[0].season, queries[0].number);
        assert_eq!(asked, (Some(1), None), "{case}, at once");
        h.hours(now(), 1).await;
        let searches = h.tracker.searches();
        let got = h.call("title_read", json!({ "want_id": want_id })).await;
        // Every file is held, so no timer searches it.
        assert_eq!(got["want"]["search_at"], Value::Null, "{case}: {got:#}");

        let again = h.call("title_update", on).await;
        assert_eq!(again["jobs"], json!([]), "{case}, again: {again:#}");
        assert_eq!(again["search"], Value::Null, "{case}, again: {again:#}");
        assert_eq!(again["change"], Value::Null, "{case}, again: {again:#}");
        h.hours(now() + HOUR, 1).await;
        assert_eq!(
            h.tracker.searches(),
            searches,
            "{case}, again: nothing changed"
        );
    }
}
