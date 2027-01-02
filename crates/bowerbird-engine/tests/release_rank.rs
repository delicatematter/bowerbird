//! `release_rank` ranks a Title's last stored search with Decide's own code, under
//! numbers and Profiles tried, and asks no Tracker. What it ranks under a tried number is what
//! it ranks once that number is saved.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

use crate::common;

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::{MediaFileId, ProfileId, TitleId};
use bowerbird_core::{Nudge, PartState, Profile, Release, Tag, TagOrigin};
use bowerbird_engine::{Engine, Job, Plugins, scoring_of};
use bowerbird_profiles::Profiles;
use bowerbird_titles::{tag, want};
use common::{Answering, GB, Saving, World, now};
use futures::FutureExt as _;
use serde_json::{Value, json};
use tokio::sync::{Notify, broadcast, watch};

/// 5 GB/h over two hours, on target: 1000 for the target, less 300 as a capture.
const CAPTURE: &str = "Glass.Orchard.2019.1080p.HDTV.x264-A";
/// 8 GB/h: 400 for the target.
const WEB: &str = "Glass.Orchard.2019.1080p.WEB-DL.x264-B";
/// 4 GB of 720p: the Profile has no 720p Level, so it meets none.
const SMALL: &str = "Glass.Orchard.2019.720p.HDTV.x264-C";

fn hd(target: &str) -> Value {
    json!({ "levels": [{ "resolution": "1080p", "min": "1GB/h", "max": "10GB/h",
                         "target": target }] })
}

fn saved(profile: Value) -> Arc<BTreeMap<ProfileId, Profile>> {
    Arc::new(serde_json::from_value(json!({ "hd": profile })).unwrap())
}

fn offer(name: &str, gb: u64) -> Release {
    offer_on("t", name, gb)
}

fn offer_on(tracker: &str, name: &str, gb: u64) -> Release {
    Release {
        bytes: Some(gb * GB),
        seeders: Some(50),
        published_at: Some(bowerbird_core::date::timestamp(now())),
        ..common::release_from(tracker, name)
    }
}

/// While `held`, a search of `t` waits for `open`.
#[derive(Default)]
struct Gate {
    held: AtomicBool,
    entered: Notify,
    open: Notify,
}

struct Harness {
    world: World,
    tracker: Arc<FakeFeed>,
    gate: Arc<Gate>,
    engine: Engine,
    saving: Saving,
    profiles: Profiles,
    save_profiles: watch::Sender<Arc<BTreeMap<ProfileId, Profile>>>,
    /// The English film Glass Orchard, two hours, missing and out.
    title_id: TitleId,
}

impl Harness {
    async fn new() -> Self {
        Self::with(Vec::new()).await
    }

    /// With `more` Trackers beside `t`.
    async fn with(more: Vec<(&'static str, Arc<FakeFeed>)>) -> Self {
        let world = World::new();
        let tracker = Arc::new(FakeFeed::default());
        tracker.find(vec![offer(CAPTURE, 10), offer(WEB, 16)]);
        let gate = Arc::new(Gate::default());
        let gated = {
            let (feed, gate) = (tracker.clone(), gate.clone());
            Answering::over(tracker.clone(), move |query| {
                use bowerbird_core::plugin::TrackerProtocol as _;
                let (feed, gate, query) = (feed.clone(), gate.clone(), query.clone());
                async move {
                    if gate.held.load(Ordering::SeqCst) {
                        gate.entered.notify_one();
                        gate.open.notified().await;
                    }
                    feed.search(&query).await
                }
                .boxed()
            })
        };
        let (save_profiles, config) = watch::channel(saved(hd("5GB/h")));
        let mut kept = None;
        let (engine, saving) = world.saving_engine_with(|settings| {
            let profiles = Profiles::new(config).with_scoring(scoring_of(settings.clone()));
            kept = Some(profiles.clone());
            let mut trackers = vec![("t", gated as _)];
            trackers.extend(more.into_iter().map(|(id, feed)| (id, feed as _)));
            Plugins {
                trackers: common::trackers(trackers),
                profiles,
                ..world.plugins()
            }
        });
        let (want, part_id) = world
            .matched_film("Glass Orchard", 2019, "hd", PartState::Missing, Some(120))
            .await;
        let title_id = want.title.id;
        let id = title_id.clone();
        world
            .store
            .call(move |c| {
                tag::set(c, &id, &Tag::new("english").unwrap(), TagOrigin::Added)?;
                c.execute(
                    "UPDATE part SET body = json_set(body, '$.release_dates.digital', '2019-06-01')
                     WHERE id = ?1",
                    [&part_id],
                )?;
                Ok(())
            })
            .await
            .unwrap();
        Self {
            profiles: kept.unwrap(),
            world,
            tracker,
            gate,
            engine,
            saving,
            save_profiles,
            title_id,
        }
    }

    async fn search(&self) -> Job {
        let jobs = self.engine.search_title(self.title_id.clone()).await;
        self.engine.tick_at(now()).await.unwrap();
        jobs.unwrap().remove(0)
    }

    /// `release_rank` of the Title with the fields of `input` too.
    async fn rank(&self, input: Value) -> Value {
        self.asked_of_title("release_rank", input).await
    }

    /// `operation` of the Title with the fields of `input` too.
    async fn asked_of_title(&self, operation: &str, mut input: Value) -> Value {
        input["title_id"] = json!(self.title_id);
        let registry = self.world.registry_with(&self.profiles, &self.engine);
        common::call(&registry, operation, input).await
    }

    /// Asks with `search`, waits for the Tuner search it started, if any, then ranks again.
    async fn rank_searched(&self) -> Value {
        let mut nudges = self.world.store.bus().subscribe_nudges();
        let ask = self.rank(json!({ "search": true })).await;
        if ask["searching"] == true {
            self.searched(&mut nudges).await;
        }
        self.rank(json!({})).await
    }

    /// Waits for the Title's Tuner search to end.
    async fn searched(&self, nudges: &mut broadcast::Receiver<Nudge>) {
        loop {
            if let Nudge::TunerSearch { title_id } = nudges.recv().await.unwrap()
                && title_id == self.title_id
            {
                return;
            }
        }
    }

    /// The film held as a 1080p web file of `bytes` that a scan found.
    async fn hold(&self, bytes: u64) -> MediaFileId {
        let id = self.title_id.clone();
        self.world
            .store
            .call(move |c| {
                let part_id = want::parts(c, &id)?.remove(0).id;
                want::set_part_state(c, &part_id, PartState::Available)?;
                let quality = r#"{"source": "web_dl", "resolution": "1080p", "three_d": false, "interlaced": false}"#;
                let path = format!("Glass Orchard (2019)/{HELD}");
                common::hold(c, &part_id, "films", &path, bytes, quality)
            })
            .await
            .unwrap()
    }

    /// Records `release` as the one the held `file` came from.
    async fn came_from(&self, file: &MediaFileId, release: Option<&'static str>) {
        let file = file.clone();
        self.world
            .store
            .call(move |c| {
                c.execute(
                    "UPDATE media_file SET body = json_set(body, '$.release_name', ?1)
                     WHERE id = ?2",
                    (release, &file),
                )?;
                Ok(())
            })
            .await
            .unwrap();
    }

    /// The stored Jobs, Wants and Parts, to see a search change none.
    async fn jobs_and_wants(&self) -> (i64, Vec<String>) {
        let read = |c: &mut rusqlite::Connection| {
            let mut statement =
                c.prepare("SELECT body FROM want UNION ALL SELECT body FROM part ORDER BY body")?;
            let rows = statement
                .query_map([], |row| row.get(0))?
                .collect::<Result<_, _>>()?;
            Ok(rows)
        };
        let rows = self.world.store.call(read).await.unwrap();
        (self.world.jobs_made().await, rows)
    }
}

const HELD: &str = "Glass Orchard (2019) WEBDL-1080p.mkv";

/// The order, the one taken, and each score, as a page shows them.
fn ranked(answer: &Value) -> Vec<(String, bool, Value)> {
    (answer["releases"].as_array().unwrap().iter())
        .map(|row| {
            let name = row["name"].as_str().unwrap().to_owned();
            (name, row["best"] == true, row["score"]["total"].clone())
        })
        .collect()
}

/// The rows of what is held.
fn held_rows(answer: &Value) -> Vec<&Value> {
    (answer["releases"].as_array().unwrap().iter())
        .filter(|row| row["held"] == true)
        .collect()
}

/// [`ranked`] under the saved numbers.
fn as_saved() -> [(String, bool, Value); 2] {
    [
        (CAPTURE.to_owned(), true, json!(800)),
        (WEB.to_owned(), false, json!(500)),
    ]
}

/// A Job's search counts as the Title's search, so a card's ask searches no more.
#[tokio::test]
async fn a_tried_number_or_profile_ranks_as_it_does_once_saved() {
    let h = Harness::new().await;
    h.search().await;
    let searches = h.tracker.searches();

    let now = h.rank(json!({ "search": true })).await;
    assert_eq!(ranked(&now), as_saved(), "nothing tried");
    assert_eq!(now["saved_best"], CAPTURE, "nothing tried");

    let points = json!({ "recorded_from_tv": -800 });
    let number = h.rank(json!({ "scoring": points })).await;
    assert_eq!(
        ranked(&number),
        [
            (WEB.to_owned(), true, json!(500)),
            (CAPTURE.to_owned(), false, json!(300))
        ],
        "a number tried"
    );
    assert_eq!(number["saved_best"], CAPTURE, "a number tried: not written");
    let profile = h.rank(json!({ "profiles": { "hd": hd("8GB/h") } })).await;
    let best = (WEB.to_owned(), true, json!(1100));
    assert_eq!(ranked(&profile)[0], best, "a profile tried");
    assert_eq!(
        profile["saved_best"], CAPTURE,
        "a profile tried: not written"
    );

    h.saving.save("scoring.recorded_from_tv", json!(-800));
    let saved_number = h.rank(json!({})).await;
    assert_eq!(ranked(&saved_number), ranked(&number), "the number saved");
    assert_eq!(saved_number["saved_best"], WEB, "the number saved");

    h.saving.save("scoring.recorded_from_tv", json!(-300));
    let back = h.rank(json!({})).await;
    assert_eq!(ranked(&back), as_saved(), "the number saved back");
    h.save_profiles.send(saved(hd("8GB/h"))).unwrap();
    let saved_profile = h.rank(json!({})).await;
    assert_eq!(
        ranked(&saved_profile),
        ranked(&profile),
        "the profile saved"
    );
    assert_eq!(saved_profile["saved_best"], WEB, "the profile saved");
    assert_eq!(h.tracker.searches(), searches, "no tracker is asked");
}

/// Two Trackers list the same name. A Tracker number that moves the pick to the other
/// Tracker's copy changes the pick though its name stays.
#[tokio::test]
async fn a_pick_moved_to_the_same_name_on_another_tracker_differs() {
    let other = Arc::new(FakeFeed::default());
    other.find(vec![offer_on("u", CAPTURE, 10), offer_on("u", WEB, 16)]);
    let h = Harness::with(vec![("u", other)]).await;
    h.search().await;
    let pick = |answer: &Value| {
        let rows = answer["releases"].as_array().unwrap();
        let best = rows.iter().find(|row| row["best"] == true).unwrap();
        (best["name"].clone(), best["tracker_id"].clone())
    };

    let now = h.rank(json!({})).await;
    assert_eq!(now["differs"], false);
    let (name, saved_on) = pick(&now);
    assert_eq!(name, CAPTURE);
    let moved_to = if saved_on == "t" { "u" } else { "t" };

    let to = |tracker: &str| json!({ "trackers": { tracker: { "film_points": 50 } } });
    let moved = h.rank(to(moved_to)).await;
    assert_eq!(pick(&moved), (json!(CAPTURE), json!(moved_to)));
    assert_eq!(moved["saved_best"], CAPTURE);
    assert_eq!(moved["differs"], true);

    let kept = h.rank(to(saved_on.as_str().unwrap())).await;
    assert_eq!(pick(&kept), (json!(CAPTURE), saved_on));
    assert_eq!(kept["differs"], false);
}

/// With a web file held at 3.4 GB/h, 700, the capture, 800, replaces it under a
/// tried upgrade threshold of 100 for films and not under 101, whatever the shows' number,
/// before anything is saved. Saved, the number ranks as tried.
#[tokio::test]
async fn a_tried_upgrade_threshold_decides_which_rows_replace_the_held_file() {
    let h = Harness::new().await;
    h.saving.save("scoring.films_upgrade_threshold", json!(100));
    h.search().await;
    h.hold(6_800_000_000).await;
    // Each Release's name, whether it is taken and why it is ruled out; the held file's own
    // row has no Tracker.
    let verdicts = |answer: &Value| -> Vec<Value> {
        (answer["releases"].as_array().unwrap().iter())
            .filter(|row| !row["tracker_id"].is_null())
            .map(|row| json!([row["name"], row["best"] == true, row["ruled_out"]]))
            .collect()
    };
    let tried = |film: u32, show: u32| json!({ "scoring": { "films_upgrade_threshold": film, "shows_upgrade_threshold": show } });
    assert_eq!(
        verdicts(&h.rank(tried(100, 500)).await),
        [
            json!([CAPTURE, true, null]),
            json!([WEB, false, "Not better"])
        ]
    );
    let kept = [CAPTURE, WEB].map(|name| json!([name, false, "Not better"]));
    let answer = h.rank(tried(101, 100)).await;
    assert_eq!(verdicts(&answer), kept);
    assert_eq!(answer["saved_best"], CAPTURE, "nothing is written");

    h.saving.save("scoring.films_upgrade_threshold", json!(101));
    let saved = h.rank(json!({})).await;
    assert_eq!(verdicts(&saved), kept, "saved");
    assert_eq!(saved["saved_best"], Value::Null, "saved");
}

/// A card's ask for a Title never searched searches every Tracker once, starts no
/// Job, changes no Want, and ranks what it found. The search is kept for 12 hours.
#[tokio::test(start_paused = true)]
async fn a_card_searches_a_title_never_searched_once_and_its_search_stands_12_hours() {
    const HOUR: std::time::Duration = std::time::Duration::from_secs(3600);
    let h = Harness::new().await;
    let before = h.jobs_and_wants().await;

    let never = h.rank(json!({})).await;
    assert_eq!(never["searched_at"], Value::Null, "never searched");
    assert_eq!(never["releases"], json!([]), "never searched");
    assert_eq!(h.tracker.searches(), 0, "an ask without search");

    let answer = h.rank_searched().await;
    assert_eq!(ranked(&answer), as_saved(), "searched");
    assert!(answer["searched_at"].is_string(), "searched: {answer}");
    assert_eq!(h.tracker.searches(), 1, "searched");
    assert_eq!(
        h.jobs_and_wants().await,
        before,
        "no job, no want changed by the search"
    );

    for search in [false, true] {
        let again = h.rank(json!({ "search": search })).await;
        assert_eq!(again["searching"], false, "asked again, search {search}");
        assert_eq!(ranked(&again), as_saved(), "asked again, search {search}");
        assert_eq!(h.tracker.searches(), 1, "asked again, search {search}");
    }

    tokio::time::advance(11 * HOUR).await;
    h.rank_searched().await;
    assert_eq!(h.tracker.searches(), 1, "11 hours old stands");
    tokio::time::advance(2 * HOUR).await;
    h.rank_searched().await;
    assert_eq!(h.tracker.searches(), 2, "13 hours old is searched again");
}

/// The kept search stands though a Tracker that has no search gave no answer.
#[tokio::test(start_paused = true)]
async fn a_search_stands_without_a_tracker_that_has_no_search() {
    let feed_only = Arc::new(FakeFeed {
        has_feed: true,
        feed_only: true,
        ..FakeFeed::default()
    });
    let h = Harness::with(vec![("feed", feed_only.clone())]).await;
    for ask in 1..=2 {
        h.rank_searched().await;
        assert_eq!(h.tracker.searches(), 1, "ask {ask}");
    }
    assert_eq!(feed_only.searches(), 0);
}

/// A search that a Tracker failed stands when a Job made it, and not when the Tuner did.
#[tokio::test]
async fn only_a_jobs_search_stands_when_a_tracker_failed() {
    for (by_job, more) in [(true, 0), (false, 1)] {
        let other = Arc::new(FakeFeed::default());
        *other.down.lock().unwrap() = true;
        let h = Harness::with(vec![("other", other)]).await;
        if by_job {
            h.search().await;
        } else {
            h.rank_searched().await;
        }
        let asked = h.tracker.searches();
        assert_eq!(ranked(&h.rank_searched().await), as_saved(), "{by_job}");
        assert_eq!(h.tracker.searches(), asked + more, "by a job: {by_job}");
    }
}

/// The Tuner shown twice at once asks twice for a Title: one search. Both asks
/// answer, and end, while the Tracker still waits; the search goes on and its answers are kept.
#[tokio::test]
async fn asks_answer_before_their_one_search_ends_and_it_outlives_them() {
    let h = Harness::new().await;
    let mut nudges = h.world.store.bus().subscribe_nudges();
    h.gate.held.store(true, Ordering::SeqCst);
    let ask = json!({ "search": true });

    let (first, second) = tokio::join!(h.rank(ask.clone()), h.rank(ask));
    let edit = h.rank(json!({})).await;
    for (asked, answer) in [
        ("first", first),
        ("second", second),
        ("without search", edit),
    ] {
        assert_eq!(answer["searching"], true, "{asked}");
        assert_eq!(answer["releases"], json!([]), "{asked}");
    }

    h.gate.entered.notified().await;
    h.gate.held.store(false, Ordering::SeqCst);
    h.gate.open.notify_one();
    h.searched(&mut nudges).await;
    let done = h.rank(json!({})).await;
    assert_eq!(done["searching"], false, "ended");
    assert_eq!(ranked(&done), as_saved(), "ended");
    assert_eq!(h.tracker.searches(), 1, "ended");
}

/// A search a Tracker failed is reported on its Title's answer, by Tracker, and
/// is not kept: the next ask searches again.
#[tokio::test]
async fn a_failed_search_is_not_kept() {
    let h = Harness::new().await;

    *h.tracker.down.lock().unwrap() = true;
    let failed = h.rank_searched().await;
    assert_eq!(failed["searching"], false);
    assert_eq!(failed["search_failed"]["tracker_ids"], json!(["t"]));
    assert_eq!(failed["search_failed"]["terms"][0]["failed"], "unanswered");
    let message = &failed["search_failed"]["error"]["message"];
    assert_eq!(message, "not searched: t");
    assert_eq!(h.tracker.searches(), 1);

    *h.tracker.down.lock().unwrap() = false;
    let answer = h.rank_searched().await;
    assert_eq!(h.tracker.searches(), 2, "the failed search was not kept");
    assert_eq!(ranked(&answer).len(), 2);
    assert_eq!(answer["search_failed"], Value::Null);
}

/// Every row is scored, a refused one too; a row says its whole size and why it is out as a
/// constant. A row only no better than the held file stays above the refused ones. The held
/// file is one row in the same order, as Choose gives it, whatever the search lists.
#[tokio::test]
async fn every_row_is_scored_and_the_held_file_is_one_row_as_choose_gives_it() {
    const GONE: &str = "Glass.Orchard.2019.1080p.WEB-DL.x264-GONE";
    let h = Harness::new().await;
    h.saving.save("scoring.films_upgrade_threshold", json!(100));
    h.tracker
        .find(vec![offer(SMALL, 4), offer(CAPTURE, 10), offer(WEB, 16)]);
    let job = h.search().await;
    // Not the size of WEB, or it would be taken for that very file.
    let file = h.hold(15 * GB).await;
    let capture = json!([CAPTURE, 10 * GB, 1, 800, false, null]);
    let web = json!([WEB, 16 * GB, 1, 500, false, "not_upgrade"]);
    // Recorded from TV alone: no Level, so no `on_target`.
    let small = json!([SMALL, 4 * GB, null, -200, false, "no_level"]);
    let own = |name: &str| json!([name, 15 * GB, 1, 600, true, null]);

    for (case, release, expected) in [
        (
            "a scan found it",
            None,
            vec![capture.clone(), own(HELD), web.clone(), small.clone()],
        ),
        (
            "its release is listed",
            Some(WEB),
            vec![capture.clone(), own(WEB), small.clone()],
        ),
        (
            "its release is not listed",
            Some(GONE),
            vec![capture, own(GONE), web, small],
        ),
    ] {
        h.came_from(&file, release).await;
        let answer = h.rank(json!({})).await;
        let rows: Vec<Value> = (answer["releases"].as_array().unwrap().iter())
            .map(|row| {
                json!([
                    row["name"],
                    row["bytes"],
                    row["level"],
                    row["score"]["total"],
                    row["held"],
                    row["cause"]
                ])
            })
            .collect();
        assert_eq!(rows, expected, "{case}");
        let listed = h.asked_of_title("title_list_releases", json!({})).await;
        assert_eq!(held_rows(&answer), [&listed["held_file"]], "{case}");
        if release == Some(WEB) {
            let job = h.world.job_output(&h.engine, &job).await;
            assert_eq!(job["held"], json!([WEB]), "job_get");
        }
    }
}

/// A Release of the held file's name at another size is another file: taken, it keeps its row.
#[tokio::test]
async fn a_release_taken_over_a_file_of_its_name_is_a_row_beside_it() {
    let h = Harness::new().await;
    h.saving.save("scoring.films_upgrade_threshold", json!(100));
    h.search().await;
    let file = h.hold(3 * GB).await;
    h.came_from(&file, Some(CAPTURE)).await;

    let answer = h.rank(json!({})).await;
    let rows: Vec<Value> = (answer["releases"].as_array().unwrap().iter())
        .filter(|row| row["name"] == CAPTURE)
        .map(|row| json!([row["bytes"], row["best"], row["held"]]))
        .collect();
    assert_eq!(
        rows,
        [json!([10 * GB, true, false]), json!([3 * GB, false, true])]
    );
}

/// A Title never searched lists what is held.
#[tokio::test]
async fn a_held_file_is_a_row_before_any_search() {
    let h = Harness::new().await;
    h.hold(15 * GB).await;
    let answer = h.rank(json!({})).await;
    assert_eq!(answer["searched_at"], Value::Null);
    assert_eq!(answer["releases"].as_array().unwrap().len(), 1);
    assert_eq!(held_rows(&answer)[0]["name"], HELD);
}

/// A row serves its seeders and the Rule that rules it out, so a list shows the number
/// behind `No seeders`.
#[tokio::test]
async fn a_row_serves_its_seeders_and_its_ruling_rule() {
    let h = Harness::new().await;
    let seeded = |seeders, offered| Release { seeders, ..offered };
    h.tracker.find(vec![
        seeded(Some(0), offer(CAPTURE, 10)),
        seeded(None, offer(SMALL, 4)),
        offer(WEB, 16),
    ]);
    h.search().await;

    let answer = h.rank(json!({})).await;
    let mut rows: Vec<Value> = (answer["releases"].as_array().unwrap().iter())
        .map(|row| json!([row["name"], row["seeders"], row["rule"]]))
        .collect();
    rows.sort_by_key(|row| row[0].as_str().unwrap().to_owned());
    assert_eq!(
        rows,
        [
            json!([CAPTURE, 0, "min_seeders"]),
            json!([WEB, 50, null]),
            json!([SMALL, null, null]),
        ]
    );
}
