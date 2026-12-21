//! #2658: `release_rank` ranks a Title's last stored search with Decide's own code, under
//! numbers and Profiles tried, and asks no Tracker. What it ranks under a tried number is what
//! it ranks once that number is saved.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

mod common;

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::{IndexerId, ProfileId, ReleaseId, TitleId, UserId};
use bowerbird_core::plugin::{FeedPage, FetchedLink, IndexerProtocol, PageToken, SearchQuery};
use bowerbird_core::{
    CallContext, Caller, Kind, Nudge, OperationError, PartState, Profile, Release, Tag, TagOrigin,
    Title,
};
use bowerbird_engine::{Engine, Plugins, min_increase_of, points_of};
use bowerbird_rules::Profiles;
use bowerbird_wants::tag;
use common::{Saving, World, now};
use futures::FutureExt as _;
use futures::future::BoxFuture;
use serde_json::{Value, json};
use tokio::sync::{Notify, broadcast, watch};

const GB: u64 = 1_000_000_000;

/// 5 GB/h over two hours, on target: 1000 for the target, less 300 as a capture.
const CAPTURE: &str = "Glass.Orchard.2019.1080p.HDTV.x264-A";
/// 8 GB/h: 400 for the target.
const WEB: &str = "Glass.Orchard.2019.1080p.WEB-DL.x264-B";

fn hd(target: &str) -> Value {
    json!({ "levels": [{ "resolution": "1080p", "min": "1GB/h", "max": "10GB/h",
                         "target": target }],
            "choose_after": "0s" })
}

fn saved(profile: Value) -> Arc<BTreeMap<ProfileId, Profile>> {
    Arc::new(serde_json::from_value(json!({ "hd": profile })).unwrap())
}

fn offer(name: &str, gb: u64) -> Release {
    offer_on("t", name, gb)
}

fn offer_on(tracker: &str, name: &str, gb: u64) -> Release {
    let indexer_id = IndexerId::new(tracker);
    Release {
        id: ReleaseId::of(&indexer_id, name),
        indexer_id,
        bytes: Some(gb * GB),
        seeders: Some(50),
        published_at: Some(bowerbird_core::date::timestamp(now())),
        ..common::release_from(tracker, name)
    }
}

/// The tracker, but while `held` its searches wait for `open`.
#[derive(Default)]
struct Gate {
    tracker: Arc<FakeFeed>,
    held: AtomicBool,
    entered: Notify,
    open: Notify,
}

impl Gate {
    /// Lets the waiting search and every later one through.
    fn release(&self) {
        self.held.store(false, Ordering::SeqCst);
        self.open.notify_one();
    }
}

impl IndexerProtocol for Gate {
    fn search<'a>(
        &'a self,
        query: &'a SearchQuery,
    ) -> BoxFuture<'a, Result<Vec<Release>, OperationError>> {
        async move {
            if self.held.load(Ordering::SeqCst) {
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

    fn priority(&self) -> Option<u32> {
        self.tracker.priority()
    }

    fn used_for(&self, title: &Title) -> bool {
        self.tracker.used_for(title)
    }

    fn points(&self, kind: Kind) -> i64 {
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

struct Harness {
    world: World,
    tracker: Arc<FakeFeed>,
    gate: Arc<Gate>,
    engine: Engine,
    saving: Saving,
    profiles: Profiles,
    save_profiles: watch::Sender<Arc<BTreeMap<ProfileId, Profile>>>,
}

impl Harness {
    fn new() -> Self {
        Self::with(Vec::new())
    }

    /// With `more` Trackers beside `t`.
    fn with(more: Vec<(&'static str, Arc<FakeFeed>)>) -> Self {
        let world = World::new();
        let tracker = Arc::new(FakeFeed::default());
        tracker.find(vec![offer(CAPTURE, 10), offer(WEB, 16)]);
        let gate = Arc::new(Gate {
            tracker: Arc::clone(&tracker),
            ..Gate::default()
        });
        let (save_profiles, config) = watch::channel(saved(hd("5GB/h")));
        let mut kept = None;
        let (engine, saving) = world.saving_engine_with(|settings| {
            let profiles = Profiles::new(config)
                .with_points(points_of(settings.clone()))
                .with_min_increase(min_increase_of(settings.clone()));
            kept = Some(profiles.clone());
            Plugins {
                indexers: common::indexers(
                    [("t", Arc::clone(&gate) as _)]
                        .into_iter()
                        .chain(more.iter().map(|(id, feed)| (*id, Arc::clone(feed) as _)))
                        .collect(),
                ),
                profiles,
                ..world.plugins()
            }
        });
        Self {
            profiles: kept.unwrap(),
            world,
            tracker,
            gate,
            engine,
            saving,
            save_profiles,
        }
    }

    /// The English film Glass Orchard, two hours, missing and out.
    async fn film(&self) -> TitleId {
        let (want, part_id) = self
            .world
            .matched_film("Glass Orchard", 2019, "hd", PartState::Missing, Some(120))
            .await;
        let id = want.title.id.clone();
        self.world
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
        want.title.id
    }

    async fn search(&self, title_id: &TitleId) {
        self.engine.search_title(title_id.clone()).await.unwrap();
        self.engine.tick_at(now()).await.unwrap();
    }

    async fn rank(&self, input: Value) -> Value {
        let registry = self.world.registry_with(&self.profiles, &self.engine);
        let context = CallContext {
            caller: Caller::User(UserId::generate()),
        };
        (registry.call(context, "release_rank", input).await)
            .unwrap_or_else(|error| panic!("release_rank: {}", error.message))
    }

    /// Asks with `search`, waits for the Tuner search it started, if any, then ranks again.
    async fn rank_searched(&self, title_id: &TitleId) -> Value {
        let mut nudges = self.world.bus.subscribe_nudges();
        let ask = self
            .rank(json!({ "title_id": title_id, "search": true }))
            .await;
        if ask["searching"] == true {
            searched(&mut nudges, title_id).await;
        }
        self.rank(json!({ "title_id": title_id })).await
    }
}

/// Waits for the Title's Tuner search to end.
async fn searched(nudges: &mut broadcast::Receiver<Nudge>, title_id: &TitleId) {
    loop {
        if let Nudge::TunerSearch { title_id: ended } = nudges.recv().await.unwrap()
            && &ended == title_id
        {
            return;
        }
    }
}

/// The order, the one taken, and each score, as a page shows them.
fn ranked(answer: &Value) -> Vec<(String, bool, Value)> {
    (answer["releases"].as_array().unwrap().iter())
        .map(|row| {
            let name = row["name"].as_str().unwrap().to_owned();
            (name, row["best"] == true, row["score"]["total"].clone())
        })
        .collect()
}

/// Mutation: the tried points ignored: the tried ranking keeps the capture first.
#[tokio::test]
async fn a_tried_number_ranks_as_it_does_once_saved() {
    let h = Harness::new();
    let title_id = h.film().await;
    h.search(&title_id).await;
    let searches = h.tracker.searches();

    let now = h.rank(json!({ "title_id": title_id })).await;
    assert_eq!(
        ranked(&now),
        [
            (CAPTURE.to_owned(), true, json!(700)),
            (WEB.to_owned(), false, json!(400))
        ]
    );
    assert_eq!(now["saved_best"], CAPTURE);

    let points = json!({ "recorded_from_tv": -800 });
    let tried = h
        .rank(json!({ "title_id": title_id, "engine": { "points": points } }))
        .await;
    assert_eq!(
        ranked(&tried),
        [
            (WEB.to_owned(), true, json!(400)),
            (CAPTURE.to_owned(), false, json!(200))
        ]
    );
    assert_eq!(tried["saved_best"], CAPTURE, "nothing is written");

    h.saving.save("engine.points", points);
    let saved = h.rank(json!({ "title_id": title_id })).await;
    assert_eq!(ranked(&saved), ranked(&tried));
    assert_eq!(saved["saved_best"], WEB);
    assert_eq!(h.tracker.searches(), searches, "no Tracker is asked");
}

/// Mutation: the tried Profile ignored: the tried ranking keeps the capture first.
#[tokio::test]
async fn a_tried_profile_ranks_as_it_does_once_saved() {
    let h = Harness::new();
    let title_id = h.film().await;
    h.search(&title_id).await;

    let tried = h
        .rank(json!({ "title_id": title_id, "profiles": { "hd": hd("8GB/h") } }))
        .await;
    assert_eq!(ranked(&tried)[0], (WEB.to_owned(), true, json!(1000)));
    assert_eq!(tried["saved_best"], CAPTURE);

    h.save_profiles.send(saved(hd("8GB/h"))).unwrap();
    let saved = h.rank(json!({ "title_id": title_id })).await;
    assert_eq!(ranked(&saved), ranked(&tried));
    assert_eq!(saved["saved_best"], WEB);
}

/// #2986: two Trackers list the same name. A Tracker number that moves the pick to the other
/// Tracker's copy changes the pick though its name stays.
///
/// Mutation: `differs` compared by name: the moved pick does not differ.
#[tokio::test]
async fn a_pick_moved_to_the_same_name_on_another_tracker_differs() {
    let other = Arc::new(FakeFeed::default());
    other.find(vec![offer_on("u", CAPTURE, 10), offer_on("u", WEB, 16)]);
    let h = Harness::with(vec![("u", other)]);
    let title_id = h.film().await;
    h.search(&title_id).await;
    let pick = |answer: &Value| {
        let rows = answer["releases"].as_array().unwrap();
        let best = rows.iter().find(|row| row["best"] == true).unwrap();
        (best["name"].clone(), best["indexer_id"].clone())
    };

    let now = h.rank(json!({ "title_id": title_id })).await;
    assert_eq!(now["differs"], false);
    let (name, saved_on) = pick(&now);
    assert_eq!(name, CAPTURE);
    let moved_to = if saved_on == "t" { "u" } else { "t" };

    let to = |tracker: &str| json!({ "title_id": title_id, "trackers": { tracker: { "film_points": 50 } } });
    let moved = h.rank(to(moved_to)).await;
    assert_eq!(pick(&moved), (json!(CAPTURE), json!(moved_to)));
    assert_eq!(moved["saved_best"], CAPTURE);
    assert_eq!(moved["differs"], true);

    let kept = h.rank(to(saved_on.as_str().unwrap())).await;
    assert_eq!(pick(&kept), (json!(CAPTURE), saved_on));
    assert_eq!(kept["differs"], false);
}

#[tokio::test]
async fn a_title_never_searched_ranks_nothing_and_asks_no_tracker() {
    let h = Harness::new();
    let title_id = h.film().await;
    let answer = h.rank(json!({ "title_id": title_id })).await;
    assert_eq!(answer["searched_at"], Value::Null);
    assert_eq!(answer["releases"], json!([]));
    assert_eq!(h.tracker.searches(), 0);
}

/// Each row's name, whether it is the one taken, and why it is ruled out.
/// The Releases' rows: a held file's own row, with no Tracker, is #3053's test's.
fn verdicts(answer: &Value) -> Vec<(String, bool, Value)> {
    (answer["releases"].as_array().unwrap().iter())
        .filter(|row| !row["indexer_id"].is_null())
        .map(|row| {
            let name = row["name"].as_str().unwrap().to_owned();
            (name, row["best"] == true, row["ruled_out"].clone())
        })
        .collect()
}

/// #2756: with a web file held at 3.4 GB/h, 600, the capture, 700, replaces it under a
/// tried minimum increase of 100 for films and not under 101, whatever the shows' number,
/// before anything is saved. Saved, the number ranks as tried.
///
/// Mutation: `tried` dropping `with_min_increase`: the tried 101 still takes the capture.
/// `Offered::kind` read as a show: the 101-for-films row takes it.
#[tokio::test]
async fn a_tried_minimum_increase_decides_which_rows_replace_the_held_file() {
    let h = Harness::new();
    let title_id = h.film().await;
    h.search(&title_id).await;
    let id = title_id.clone();
    h.world
        .store
        .call(move |c| {
            let part_id = bowerbird_wants::want::parts(c, &id)?.remove(0).id;
            bowerbird_wants::want::set_part_state(c, &part_id, PartState::Available)?;
            let quality = json!({"source": "web_dl", "resolution": "1080p"}).to_string();
            let path = "Glass Orchard (2019)/Glass Orchard (2019).mkv";
            common::hold(c, &part_id, "films", path, 6_800_000_000, &quality)?;
            Ok(())
        })
        .await
        .unwrap();
    let not_better = json!("Not better");
    let tried = |film: u32, show: u32| json!({ "title_id": title_id, "engine": { "min_increase": { "film": film, "show": show } } });
    assert_eq!(
        verdicts(&h.rank(tried(100, 500)).await),
        [
            (CAPTURE.to_owned(), true, Value::Null),
            (WEB.to_owned(), false, not_better.clone())
        ]
    );
    let kept = [
        (CAPTURE.to_owned(), false, not_better.clone()),
        (WEB.to_owned(), false, not_better),
    ];
    let answer = h.rank(tried(101, 100)).await;
    assert_eq!(verdicts(&answer), kept);
    assert_eq!(answer["saved_best"], CAPTURE, "nothing is written");

    h.saving
        .save("engine.min_increase", json!({ "film": 101, "show": 100 }));
    let saved = h.rank(json!({ "title_id": title_id })).await;
    assert_eq!(verdicts(&saved), kept);
    assert_eq!(saved["saved_best"], Value::Null);
}

const HOUR: std::time::Duration = std::time::Duration::from_secs(3600);

/// The stored Jobs, Wants and Parts, to see a search change none.
async fn jobs_and_wants(h: &Harness) -> (i64, Vec<String>) {
    let read = |c: &mut rusqlite::Connection| {
        let jobs = c.query_row("SELECT count(*) FROM job", [], |row| row.get(0))?;
        let mut statement =
            c.prepare("SELECT body FROM want UNION ALL SELECT body FROM part ORDER BY body")?;
        let rows = statement
            .query_map([], |row| row.get(0))?
            .collect::<Result<_, _>>()?;
        Ok((jobs, rows))
    };
    h.world.store.call(read).await.unwrap()
}

/// #2839: a card's ask for a Title never searched searches every Tracker once, starts no Job,
/// changes no Want, and ranks what it found.
///
/// Mutation: no search on `search`, or its answers not kept: nothing is ranked.
#[tokio::test]
async fn a_card_for_a_title_never_searched_searches_once_and_ranks_with_no_job() {
    let h = Harness::new();
    let title_id = h.film().await;
    let before = jobs_and_wants(&h).await;

    let answer = h.rank_searched(&title_id).await;
    assert_eq!(
        ranked(&answer),
        [
            (CAPTURE.to_owned(), true, json!(700)),
            (WEB.to_owned(), false, json!(400))
        ]
    );
    assert!(answer["searched_at"].is_string(), "{answer}");
    assert_eq!(h.tracker.searches(), 1);
    assert_eq!(jobs_and_wants(&h).await, before, "no Job, no Want changed");

    let edit = h.rank(json!({ "title_id": title_id })).await;
    assert_eq!(
        ranked(&edit),
        ranked(&answer),
        "an edit ranks the kept search"
    );
    assert_eq!(h.tracker.searches(), 1);
}

/// #2839: a search 11 hours old stands; at 13 hours a card's ask searches again.
///
/// Mutation: the age compared with 0: the 11-hour ask searches. Any search standing for
/// good: the 13-hour ask does not search.
#[tokio::test(start_paused = true)]
async fn a_search_stands_12_hours() {
    let h = Harness::new();
    let title_id = h.film().await;

    h.rank_searched(&title_id).await;
    assert_eq!(h.tracker.searches(), 1);
    tokio::time::advance(11 * HOUR).await;
    h.rank_searched(&title_id).await;
    assert_eq!(h.tracker.searches(), 1, "11 hours old stands");
    tokio::time::advance(2 * HOUR).await;
    h.rank_searched(&title_id).await;
    assert_eq!(h.tracker.searches(), 2, "13 hours old is searched again");
}

/// #2839: a Job's search counts as the Title's search.
///
/// Mutation: `last_searched` reading no Job's search: the ask searches again.
#[tokio::test]
async fn a_jobs_recent_search_stands_for_a_card() {
    let h = Harness::new();
    let title_id = h.film().await;
    h.search(&title_id).await;
    let searches = h.tracker.searches();

    let answer = h
        .rank(json!({ "title_id": title_id, "search": true }))
        .await;
    assert_eq!(h.tracker.searches(), searches);
    assert_eq!(ranked(&answer)[0].0, CAPTURE);
}

/// #2839: the Tuner shown twice at once asks twice for a Title: one search.
///
/// Mutation: a running search not looked for: two searches.
#[tokio::test]
async fn two_asks_at_once_search_a_title_once() {
    let h = Harness::new();
    let title_id = h.film().await;
    let mut nudges = h.world.bus.subscribe_nudges();
    h.gate.held.store(true, Ordering::SeqCst);
    let ask = json!({ "title_id": title_id, "search": true });

    let (first, second) = tokio::join!(h.rank(ask.clone()), h.rank(ask));
    assert_eq!(
        (&first["searching"], &second["searching"]),
        (&json!(true), &json!(true))
    );
    h.gate.entered.notified().await;
    h.gate.release();
    searched(&mut nudges, &title_id).await;
    assert_eq!(h.tracker.searches(), 1);
    assert_eq!(
        ranked(&h.rank(json!({ "title_id": title_id })).await).len(),
        2
    );
}

/// #2839, #2845: a search a Tracker failed is reported on its Title's answer, by Tracker, and
/// is not kept: the next ask searches again.
///
/// Mutation: the failed Tracker's answer kept: the second ask finds a search and asks no Tracker.
/// The failure not kept in memory: the answer reports none.
#[tokio::test]
async fn a_failed_search_is_not_kept() {
    let h = Harness::new();
    let title_id = h.film().await;

    *h.tracker.down.lock().unwrap() = true;
    let failed = h.rank_searched(&title_id).await;
    assert_eq!(failed["searching"], false);
    assert_eq!(failed["search_failed"]["indexer_ids"], json!(["t"]));
    let message = &failed["search_failed"]["error"]["message"];
    assert_eq!(message, "not searched: t");
    assert_eq!(h.tracker.searches(), 1);

    *h.tracker.down.lock().unwrap() = false;
    let answer = h.rank_searched(&title_id).await;
    assert_eq!(h.tracker.searches(), 2, "the failed search was not kept");
    assert_eq!(ranked(&answer).len(), 2);
    assert_eq!(answer["search_failed"], Value::Null);
}

/// #2845: an ask that ends while its Tracker still answers leaves the search running, and its
/// answers are kept.
///
/// Mutation: the search run inside the ask, not spawned: dropping the ask ends it, so no
/// search ends and the test waits for good.
#[tokio::test]
async fn a_search_outlives_the_ask_that_started_it() {
    let h = Harness::new();
    let title_id = h.film().await;
    let mut nudges = h.world.bus.subscribe_nudges();
    h.gate.held.store(true, Ordering::SeqCst);

    let ask = h.rank(json!({ "title_id": title_id, "search": true }));
    tokio::select! {
        _ = ask => h.gate.entered.notified().await,
        () = h.gate.entered.notified() => {}
    }
    h.gate.release();
    searched(&mut nudges, &title_id).await;

    let answer = h.rank(json!({ "title_id": title_id })).await;
    assert_eq!(ranked(&answer).len(), 2, "{answer}");
    assert_eq!(answer["searching"], false);
    assert_eq!(h.tracker.searches(), 1);
}

/// #2845: an ask with `search` answers while its Tracker still waits, and says a search runs.
///
/// Mutation: the search awaited inside the ask: the ask waits for good. `searching` read
/// from Jobs alone: the answer says none runs.
#[tokio::test]
async fn an_ask_answers_before_the_search_ends() {
    let h = Harness::new();
    let title_id = h.film().await;
    let mut nudges = h.world.bus.subscribe_nudges();
    h.gate.held.store(true, Ordering::SeqCst);

    let answer = h
        .rank(json!({ "title_id": title_id, "search": true }))
        .await;
    assert_eq!(answer["searching"], true);
    assert_eq!(answer["releases"], json!([]));
    let edit = h.rank(json!({ "title_id": title_id })).await;
    assert_eq!(
        edit["searching"], true,
        "an ask without search says it runs"
    );

    h.gate.entered.notified().await;
    h.gate.release();
    searched(&mut nudges, &title_id).await;
    let done = h.rank(json!({ "title_id": title_id })).await;
    assert_eq!(done["searching"], false);
    assert_eq!(ranked(&done).len(), 2);
}

/// #2845: once the search ends, the next ask with `search` ranks its Releases and asks no
/// Tracker.
///
/// Mutation: the ended search's answers not kept: the second ask searches again.
#[tokio::test]
async fn a_second_ask_finds_the_kept_search() {
    let h = Harness::new();
    let title_id = h.film().await;
    h.rank_searched(&title_id).await;
    assert_eq!(h.tracker.searches(), 1);

    let again = h
        .rank(json!({ "title_id": title_id, "search": true }))
        .await;
    assert_eq!(again["searching"], false);
    assert_eq!(ranked(&again).len(), 2);
    assert_eq!(h.tracker.searches(), 1);
}

/// Rewrites the Job's judged steps as an older build stored them: `size` and `parts`, no
/// `bytes`; with `None`, neither `size` nor `bytes`.
async fn stored_before_bytes(h: &Harness, size: Option<i64>, parts: i64) {
    h.world
        .store
        .call(move |c| {
            c.execute(
                "UPDATE step_result
                 SET body = json_set(json_remove(body, '$.detail.bytes', '$.detail.size'),
                                     '$.detail.size', ?1, '$.detail.parts', ?2)
                 WHERE json_extract(body, '$.step') = 'rule chain'
                     AND json_extract(body, '$.detail.name') = 'judged'",
                (size, parts),
            )?;
            Ok(())
        })
        .await
        .unwrap();
}

async fn per_hours(h: &Harness, title_id: &TitleId) -> Vec<Value> {
    let answer = h.rank(json!({ "title_id": title_id })).await;
    let mut rows = answer["releases"].as_array().unwrap().clone();
    rows.sort_by_key(|row| row["name"].as_str().unwrap().to_owned());
    rows.iter().map(|row| row["per_hour"].clone()).collect()
}

/// #2844: a step stored before `bytes` ranks with its `size`.
///
/// Mutation: `found` reading `bytes` only: both read size unknown.
#[tokio::test]
async fn a_search_stored_before_bytes_ranks_with_its_size() {
    let h = Harness::new();
    let title_id = h.film().await;
    h.search(&title_id).await;
    stored_before_bytes(&h, Some(10_000_000_000), 1).await;
    // Two hours: 10 GB is 5 GB/h.
    assert_eq!(
        per_hours(&h, &title_id).await,
        [json!(5_000_000_000_u64), json!(5_000_000_000_u64)]
    );
}

/// #2844: `size` is per Part, so a pack of three ranks as three times it.
///
/// Mutation: `parts` ignored: the pack ranks as one Part's size.
#[tokio::test]
async fn a_season_pack_stored_before_bytes_ranks_with_its_whole_size() {
    let h = Harness::new();
    let title_id = h.film().await;
    h.search(&title_id).await;
    stored_before_bytes(&h, Some(2_000_000_000), 3).await;
    // 6 GB over two hours.
    assert_eq!(
        per_hours(&h, &title_id).await,
        [json!(3_000_000_000_u64), json!(3_000_000_000_u64)]
    );
}

/// #2844: a step with neither field is still size unknown.
///
/// Mutation: a missing `size` read as 0: the rows read 0.
#[tokio::test]
async fn a_step_with_no_size_still_reads_size_unknown() {
    let h = Harness::new();
    let title_id = h.film().await;
    h.search(&title_id).await;
    stored_before_bytes(&h, None, 1).await;
    assert_eq!(per_hours(&h, &title_id).await, [Value::Null, Value::Null]);
}

/// 4 GB of 720p: the Profile has no 720p Level, so it meets none.
const SMALL: &str = "Glass.Orchard.2019.720p.HDTV.x264-C";

/// #2932: every row is scored, a refused one too; a row says its whole size, whether the
/// held file came from it, and why it is out as a constant. A row only no better than the
/// held file stays above the refused ones.
///
/// Mutation: `scored` returning Decide's score alone: the 720p row's score is null.
/// `held` always false: the WEB-DL row is not marked.
#[tokio::test]
async fn every_row_is_scored_and_the_held_release_is_marked() {
    let h = Harness::new();
    h.tracker
        .find(vec![offer(SMALL, 4), offer(CAPTURE, 10), offer(WEB, 16)]);
    let title_id = h.film().await;
    h.search(&title_id).await;
    let id = title_id.clone();
    h.world
        .store
        .call(move |c| {
            let part_id = bowerbird_wants::want::parts(c, &id)?.remove(0).id;
            bowerbird_wants::want::set_part_state(c, &part_id, PartState::Available)?;
            let quality = json!({"source": "web_dl", "resolution": "1080p"}).to_string();
            let path = "Glass Orchard (2019)/Glass Orchard (2019).mkv";
            let file = common::hold(c, &part_id, "films", path, 16 * GB, &quality)?;
            c.execute(
                "UPDATE media_file SET body = json_set(body, '$.release_name', ?1) WHERE id = ?2",
                (WEB, &file),
            )?;
            Ok(())
        })
        .await
        .unwrap();

    let answer = h.rank(json!({ "title_id": title_id })).await;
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
    assert_eq!(
        rows,
        [
            json!([CAPTURE, 10 * GB, 1, 700, false, null]),
            json!([WEB, 16 * GB, 1, 400, true, "not_upgrade"]),
            // Recorded from TV alone: no Level, so no `on_target`.
            json!([SMALL, 4 * GB, null, -300, false, "no_level"]),
        ]
    );
}

/// #3033: a row serves its seeders and the Rule that rules it out, so a list shows the number
/// behind `Few seeders`; and `job_get` names the Release a held file came from.
///
/// Mutation: `seeders` or `rule` left null: the rows differ. `held` left empty: the Job's
/// list is empty.
#[tokio::test]
async fn a_row_serves_its_seeders_and_ruling_rule_and_a_job_its_held_release() {
    let h = Harness::new();
    let dead = Release {
        seeders: Some(0),
        ..offer(CAPTURE, 10)
    };
    let unknown = Release {
        seeders: None,
        ..offer(SMALL, 4)
    };
    h.tracker.find(vec![dead, unknown, offer(WEB, 16)]);
    let title_id = h.film().await;
    let jobs = h.engine.search_title(title_id.clone()).await.unwrap();
    h.engine.tick_at(now()).await.unwrap();

    let answer = h.rank(json!({ "title_id": title_id })).await;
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

    let id = title_id.clone();
    h.world
        .store
        .call(move |c| {
            let part_id = bowerbird_wants::want::parts(c, &id)?.remove(0).id;
            let quality = json!({"source": "web_dl", "resolution": "1080p"}).to_string();
            let path = "Glass Orchard (2019)/Glass Orchard (2019).mkv";
            let file = common::hold(c, &part_id, "films", path, 16 * GB, &quality)?;
            c.execute(
                "UPDATE media_file SET body = json_set(body, '$.release_name', ?1) WHERE id = ?2",
                (WEB, &file),
            )?;
            Ok(())
        })
        .await
        .unwrap();
    let job = h.world.job_output(&h.engine, &jobs[0]).await;
    assert_eq!(job["held"], json!([WEB]));
}

// #3053: a file a scan found names no Release. Mutation: the held row left out, given a
// Tracker, or put at the end instead of by its Level and score.
#[tokio::test]
async fn a_held_file_with_no_known_release_is_a_row_of_its_own_in_rank_order() {
    let h = Harness::new();
    h.tracker
        .find(vec![offer(CAPTURE, 10), offer(WEB, 16), offer(SMALL, 4)]);
    let title_id = h.film().await;
    h.engine.search_title(title_id.clone()).await.unwrap();
    h.engine.tick_at(now()).await.unwrap();
    let id = title_id.clone();
    h.world
        .store
        .call(move |c| {
            let part_id = bowerbird_wants::want::parts(c, &id)?.remove(0).id;
            let quality = json!({"source": "web_dl", "resolution": "1080p"}).to_string();
            let path = "Glass Orchard (2019)/Glass Orchard (2019) WEBDL-1080p.mkv";
            common::hold(c, &part_id, "films", path, 16 * GB, &quality)?;
            Ok(())
        })
        .await
        .unwrap();

    let answer = h.rank(json!({ "title_id": title_id })).await;
    let rows = answer["releases"].as_array().unwrap();
    let held: Vec<&Value> = rows.iter().filter(|row| row["held"] == true).collect();
    assert_eq!(held.len(), 1, "{rows:#?}");
    assert_eq!(held[0]["name"], "Glass Orchard (2019) WEBDL-1080p.mkv");
    assert_eq!(held[0]["indexer_id"], Value::Null);
    assert_eq!(held[0]["bytes"], 16 * GB);
    let names: Vec<&str> = rows
        .iter()
        .map(|row| row["name"].as_str().unwrap())
        .collect();
    let at = |name: &str| names.iter().position(|n| *n == name).unwrap();
    // Below the one taken, above a 720p Release a Level down.
    let file = at("Glass Orchard (2019) WEBDL-1080p.mkv");
    assert!(at(CAPTURE) < file && file < at(SMALL), "{names:?}");
    // No row ruled out by its Rules or Level stands above it.
    let refused = |row: &&Value| !row["cause"].is_null() && row["cause"] != "not_upgrade";
    assert!(!rows[..file].iter().any(|row| refused(&row)), "{rows:#?}");
}
