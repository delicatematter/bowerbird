//! BEHAVIORS.md 1 and 4, Pick Release (#1499): a person lists what the Trackers have and
//! takes one Release, even one the Profile rules out. The pick reuses the list's answers,
//! is kept until the person asks again, and a failed one waits at needs help.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

mod common;

use std::path::PathBuf;
use std::sync::Arc;

use bowerbird_core::fake::{FakeFeed, FakeMetadataSource};
use bowerbird_core::id::UserId;
use bowerbird_core::plugin::{ClientDownloadId, DownloadFile, ReleaseDates, TitleMetadata};
use bowerbird_core::{
    CallContext, Caller, ErrorKind, ExternalIds, Kind, Mode, OperationError, PartState, Release,
};
use bowerbird_engine::{Engine, Plugins};
use bowerbird_rules::Profiles;
use bowerbird_wants::want;
use common::{World, now};
use serde_json::{Value, json};

const MINUTE: i64 = 60;
const DAY: i64 = 24 * 60 * MINUTE;
const TMDB: u64 = 700_001;
const SHOW: u64 = 700_002;
const OUT: &str = "2020-05-01";
const NOT_OUT: &str = "2099-05-01";
const BEST: &str = "Larkspur.2020.1080p.WEB-DL-GROUP";
/// Meets no Level of `hd`.
const LOW: &str = "Larkspur.2020.720p.WEB-DL-GROUP";
const OTHER: &str = "Brightwater.2020.1080p.WEB-DL-GROUP";

/// `hd` takes 1080p only, at once; `any` takes 720p too.
fn profiles() -> Profiles {
    common::profiles(json!({
        "hd": { "levels": [{ "resolution": "1080p" }], "choose_after": "0s" },
        "any": {
            "levels": [{ "resolution": "1080p" }, { "resolution": "720p" }],
            "choose_after": "0s",
        },
    }))
}

fn release(name: &str) -> Release {
    Release {
        bytes: None,
        ..common::release_from("tracker", name)
    }
}

/// Larkspur, out on `digital`, and a show with one season out.
fn larkspur(digital: &str) -> Arc<FakeMetadataSource> {
    Arc::new(FakeMetadataSource {
        titles: vec![larkspur_film(digital), tidewater()],
    })
}

fn larkspur_film(digital: &str) -> TitleMetadata {
    TitleMetadata {
        ids: ExternalIds {
            tmdb_id: Some(TMDB),
            ..ExternalIds::default()
        },
        parts: vec![bowerbird_core::plugin::PartMetadata {
            absolute: None,
            running_minutes: None,
            season: None,
            number: None,
            name: None,
            release_dates: ReleaseDates {
                digital: Some(digital.into()),
                ..ReleaseDates::default()
            },
            tvdb_id: None,
        }],
        ..TitleMetadata::new(Kind::Film, "Larkspur", Some(2020))
    }
}

/// A show whose source lists season 1 only: two episodes out and a third not.
fn tidewater() -> TitleMetadata {
    let episode = |number, air: &str| bowerbird_core::plugin::PartMetadata {
        absolute: None,
        running_minutes: None,
        season: Some(1),
        number: Some(number),
        name: None,
        release_dates: ReleaseDates {
            air: Some(air.into()),
            ..ReleaseDates::default()
        },
        tvdb_id: None,
    };
    TitleMetadata {
        ids: ExternalIds {
            tmdb_id: Some(SHOW),
            ..ExternalIds::default()
        },
        parts: vec![
            episode(1, "2021-03-01"),
            episode(2, "2021-03-08"),
            episode(3, NOT_OUT),
        ],
        ..TitleMetadata::new(Kind::Show, "Tidewater", Some(2021))
    }
}

struct Harness {
    world: World,
    tracker: Arc<FakeFeed>,
    engine: Engine,
}

impl Harness {
    fn new(mode: Mode) -> Self {
        Self::with(mode, OUT, vec![release(BEST), release(LOW), release(OTHER)])
    }

    /// Larkspur out on `digital`, and the tracker finding `found`.
    fn with(mode: Mode, digital: &str, found: Vec<Release>) -> Self {
        let world = World::new();
        let tracker = FakeFeed::new(true);
        tracker.find(found);
        let plugins = Plugins {
            metadata_source: larkspur(digital),
            indexers: common::indexers(vec![("tracker", tracker.clone())]),
            profiles: profiles(),
            ..world.plugins()
        };
        let engine = world.engine_as(
            mode,
            world.settings(),
            plugins,
            world.library_config.clone(),
        );
        Self {
            world,
            tracker,
            engine,
        }
    }

    async fn call(&self, name: &str, input: Value) -> Result<Value, OperationError> {
        let registry = self.world.registry_with(&profiles(), &self.engine);
        let context = CallContext {
            caller: Caller::User(UserId::generate()),
        };
        registry.call(context, name, input).await
    }

    async fn list(&self) -> Value {
        let input = json!({"kind": "film", "ids": {"tmdb_id": TMDB}, "profile_id": "hd"});
        self.call("release_list", input).await.unwrap()
    }

    async fn add(&self, release_name: &str) -> Result<Value, OperationError> {
        let input = json!({
            "kind": "film", "name": "Larkspur", "year": 2020, "ids": {"tmdb_id": TMDB},
            "profile_id": "hd", "release_name": release_name,
        });
        self.call("want_add", input).await
    }

    async fn add_show(&self, release_name: &str) -> Result<Value, OperationError> {
        let input = json!({
            "kind": "show", "name": "Tidewater", "year": 2021, "ids": {"tmdb_id": SHOW},
            "profile_id": "hd", "release_name": release_name,
        });
        self.call("want_add", input).await
    }

    async fn run(&self, at: i64) {
        self.engine.follow(at).await;
        self.engine.pace_at(at).await;
        self.engine.tick_at(at).await.unwrap();
    }

    /// Download `n` (from 1) completes with one video named for its Release.
    async fn finish(&self, n: usize, at: i64) {
        let name = &self.world.client.added()[n - 1].name;
        let file = DownloadFile {
            path: PathBuf::from(format!("/downloads/{name}/{name}.mkv")),
            bytes: 1000,
        };
        let id = ClientDownloadId::new(format!("fake-{n}"));
        self.world.client.complete(&id, vec![file]);
        for _ in 0..3 {
            self.engine.tick_at(at).await.unwrap();
        }
    }

    fn added(&self) -> Vec<String> {
        self.world
            .client
            .added()
            .into_iter()
            .map(|r| r.name)
            .collect()
    }

    async fn want(&self, want_id: &Value) -> Value {
        self.call("want_get", json!({ "want_id": want_id }))
            .await
            .unwrap()
    }
}

/// Mutation: list `best` on the second row; and `pickable` true for every row.
#[tokio::test(start_paused = true)]
async fn the_list_puts_best_first_and_says_why_others_are_ruled_out() {
    let h = Harness::new(Mode::default());
    let listed = h.list().await;
    let rows = listed["releases"].as_array().unwrap();
    let row = |name: &str| rows.iter().find(|row| row["name"] == name).unwrap();
    assert_eq!(rows[0]["name"], BEST, "{listed:#}");
    assert_eq!(rows[0]["best"], true);
    assert_eq!(rows[0]["ruled_out"], Value::Null);
    assert_eq!(rows[0]["indexer_id"], "tracker");
    assert_eq!(rows[0]["seeders"], 5);
    assert_eq!(
        (&row(LOW)["ruled_out"], &row(LOW)["pickable"]),
        (&json!("Outside the Profile"), &json!(true))
    );
    assert_eq!(row(LOW)["best"], false);
    assert_eq!(row(LOW)["rule"], Value::Null, "the Profile is no Rule");
    assert_eq!(
        (&row(OTHER)["ruled_out"], &row(OTHER)["pickable"]),
        (&json!("Other Title"), &json!(false)),
        "a Release for another film is never taken"
    );
    assert_eq!(h.tracker.searches(), 1);
    assert!(h.added().is_empty(), "a list starts nothing");
}

/// #1535, #2019: the list words a Rule's reject as `RuledOut::short` does, but names the audio language.
/// Mutation: `rule_words` gives the pill `Burned-in subs`: fails.
/// Mutation: pick.rs drops its languages arm: the pill says `Other language`.
#[tokio::test(start_paused = true)]
async fn the_list_words_a_rule_as_the_rest_of_bowerbird_does() {
    const SUBBED: &str = "Larkspur.2020.1080p.WEB-DL.HC-GROUP";
    const FRENCH: &str = "Larkspur.2020.1080p.WEB-DL.FRENCH-GROUP";
    let h = Harness::with(Mode::default(), OUT, vec![release(SUBBED), release(FRENCH)]);
    let listed = h.list().await;
    let rows: Vec<_> = (listed["releases"].as_array().into_iter().flatten())
        .map(|row| {
            (
                row["name"].clone(),
                row["ruled_out"].clone(),
                row["rule"].clone(),
            )
        })
        .collect();
    // #3033: `rule` names the Rule, so a page tells a reason with a number from one without.
    assert!(
        rows.contains(&(
            json!(SUBBED),
            json!("Hardcoded subs"),
            json!("reject_hardcoded_subs")
        )),
        "{listed:#}"
    );
    assert!(
        rows.contains(&(json!(FRENCH), json!("French audio"), json!("languages"))),
        "{listed:#}"
    );
}

/// #1896: a 3D Release of the plain one's Level, with more seeders, is never Best; the list
/// says 3D and a pick takes it.
/// Mutation: `reject_3d` accepts every Release: the 3D row is Best.
#[tokio::test(start_paused = true)]
async fn a_3d_release_is_never_best_and_a_pick_takes_it() {
    const THREE_D: &str = "Larkspur.2020.1080p.WEB-DL.3D.HSBS-GROUP";
    let three_d = Release {
        seeders: Some(500),
        ..release(THREE_D)
    };
    let h = Harness::with(Mode::default(), OUT, vec![three_d, release(BEST)]);
    let listed = h.list().await;
    let rows = listed["releases"].as_array().unwrap();
    let row = |name: &str| rows.iter().find(|row| row["name"] == name).unwrap();
    assert_eq!(rows[0]["name"], BEST, "{listed:#}");
    assert_eq!(rows[0]["best"], true);
    assert_eq!(
        (
            &row(THREE_D)["ruled_out"],
            &row(THREE_D)["pickable"],
            &row(THREE_D)["best"]
        ),
        (&json!("3D"), &json!(true), &json!(false))
    );

    let added = h.add(THREE_D).await.unwrap();
    assert_eq!(added["picked"], true, "{added:#}");
    h.run(now()).await;
    assert_eq!(h.added(), [THREE_D]);
}

/// #2248: a group's name is never read for burned-in subtitles, so its only Release is taken.
/// Mutation: `Group::blanked` blanks nothing: nothing is taken.
#[tokio::test(start_paused = true)]
async fn a_wanted_film_whose_only_release_is_from_a_group_ending_in_subs_is_taken() {
    const NORDSUBS: &str = "Larkspur.2020.1080p.WEB-DL.DDP5.1.H.264-NORDSUBS";
    let h = Harness::with(Mode::default(), OUT, vec![release(NORDSUBS)]);
    let input = json!({
        "kind": "film", "name": "Larkspur", "year": 2020, "ids": {"tmdb_id": TMDB},
        "profile_id": "hd",
    });
    h.call("want_add", input).await.unwrap();
    h.run(now()).await;
    assert_eq!(h.added(), [NORDSUBS]);
}

/// Mutation: pick.rs `listed` and `pick` ignore the kept list and search again: two searches.
/// Mutation: engine.rs passes the Profile to Verify for a picked Job: the 720p file is refused.
#[tokio::test(start_paused = true)]
async fn a_ruled_out_release_picked_on_add_is_fetched_from_the_list_and_placed() {
    let h = Harness::new(Mode::default());
    h.list().await;
    let added = h.add(LOW).await.unwrap();
    assert_eq!(added["picked"], true, "{added:#}");
    h.run(now()).await;
    assert_eq!(
        h.tracker.searches(),
        1,
        "the list's answers, no second search"
    );
    assert_eq!(h.added(), [LOW]);

    h.finish(1, now()).await;
    let got = h.want(&added["id"]).await;
    assert_eq!(got["want"]["progress"]["available"], 1, "{got:#}");
    assert_eq!(
        got["want"]["picked"].as_array().unwrap().len(),
        1,
        "kept as the person's choice"
    );
}

/// Mutation: the `picked` filters off in want::available and available_done, and Decide's
/// picked guard off: the Feed's 1080p replaces it (either alone holds). Search now keeps
/// the picks: it takes nothing.
#[tokio::test(start_paused = true)]
async fn a_picked_file_is_kept_until_search_now() {
    let h = Harness::new(Mode::default());
    let start = now();
    let added = h.add(LOW).await.unwrap();
    h.run(start).await;
    h.finish(1, start).await;

    h.tracker.publish(vec![release(BEST)]);
    let searches = h.tracker.searches();
    for at in (MINUTE..DAY).step_by(15 * 60) {
        h.run(start + at).await;
    }
    assert_eq!(h.added(), [LOW], "a better Release does not replace a pick");
    assert_eq!(h.tracker.searches(), searches, "no search for a done Want");

    let want_id = &added["id"];
    h.call("want_search", json!({ "want_id": want_id }))
        .await
        .unwrap();
    h.run(start + DAY).await;
    assert_eq!(h.added(), [LOW, BEST], "Search now forgets the pick");
    assert_eq!(h.want(want_id).await["want"]["picked"], json!([]));
}

/// Mutation: Engine::refuse leaves a picked Part missing: the next search takes 1080p.
#[tokio::test(start_paused = true)]
async fn a_pick_the_client_refuses_waits_at_needs_help_and_takes_nothing_else() {
    let h = Harness::new(Mode::default());
    let start = now();
    h.world.client.fail_adds_of(
        LOW,
        OperationError::new(ErrorKind::InvalidInput, "not a torrent"),
    );
    let added = h.add(LOW).await.unwrap();
    for minute in 1..=30 {
        h.run(start + minute * 60).await;
    }
    let got = h.want(&added["id"]).await;
    let part = &got["seasons"][0]["parts"][0];
    assert_eq!(part["state"], "needs_help", "{got:#}");
    assert_eq!(
        h.added(),
        [LOW],
        "the refused add, and no fallback to Best Release"
    );
}

/// Mutation: want_add drops the blank check: the Want is added with nothing picked.
#[tokio::test(start_paused = true)]
async fn pick_release_with_no_release_or_one_not_listed_is_refused_before_adding() {
    let h = Harness::new(Mode::default());
    let blank = h.add(" ").await.unwrap_err();
    assert_eq!(blank.kind, ErrorKind::InvalidInput, "{blank:?}");
    let unlisted = h
        .add("Larkspur.2020.2160p.WEB-DL-NOBODY")
        .await
        .unwrap_err();
    assert_eq!(unlisted.kind, ErrorKind::NotFound, "{unlisted:?}");
    let listed = h.call("want_list", json!({})).await.unwrap();
    assert_eq!(listed["total"], 0, "nothing written: {listed}");
}

/// Mutation: not_pickable allows title_match: the other film is fetched.
/// Mutation: `listed` judges nothing: the Want is written and Best Release fetches BEST.
#[tokio::test(start_paused = true)]
async fn a_release_for_another_film_cannot_be_picked() {
    let h = Harness::new(Mode::default());
    let refused = h.add(OTHER).await.unwrap_err();
    assert_eq!(refused.kind, ErrorKind::Conflict, "{refused:?}");
    assert!(refused.message.contains("Other Title"), "{refused:?}");
    let listed = h.call("want_list", json!({})).await.unwrap();
    assert_eq!(listed["total"], 0, "nothing written: {listed}");
    h.run(now() + MINUTE).await;
    assert!(h.added().is_empty(), "no fallback to Best Release");
}

/// The worker, woken by the new Want, matches it and starts its search before the pick.
/// Mutation: `stored` counts an unchosen holder as elsewhere: the pick is refused as running.
/// Mutation: start_picked refuses a held Part rather than `take_from`: a Conflict.
#[tokio::test(start_paused = true)]
async fn a_pick_wins_over_the_search_its_add_started() {
    let h = Harness::new(Mode::default());
    let real = h.engine.pick_of();
    let (engine, take) = (h.engine.clone(), real.take.clone());
    let pick_of = want::PickOf {
        listed: real.listed.clone(),
        take: Arc::new(move |want_id, name, caller| {
            let (engine, take) = (engine.clone(), take.clone());
            Box::pin(async move {
                engine.pace_at(now()).await;
                take(want_id, name, caller).await
            })
        }),
    };
    let registry = h.world.registry_picking(&profiles(), &h.engine, &pick_of);
    let context = CallContext {
        caller: Caller::User(UserId::generate()),
    };
    let input = json!({
        "kind": "film", "name": "Larkspur", "year": 2020, "ids": {"tmdb_id": TMDB},
        "profile_id": "hd", "release_name": LOW,
    });
    registry.call(context, "want_add", input).await.unwrap();
    let canceled = h
        .world
        .store
        .call(|c| {
            Ok(c.query_row(
                "SELECT count(*) FROM job WHERE json_extract(body, '$.state') = 'canceled'",
                [],
                |r| r.get::<_, i64>(0),
            )?)
        })
        .await
        .unwrap();
    assert_eq!(canceled, 1, "the worker's search started, then gave way");
    h.run(now()).await;
    assert_eq!(h.added(), [LOW]);
}

/// Mutation: Shadow's stop at Fetch off: the pick is added.
#[tokio::test(start_paused = true)]
async fn in_shadow_a_picked_release_is_recorded_and_nothing_is_added() {
    let h = Harness::new(Mode::Shadow);
    h.add(LOW).await.unwrap();
    h.run(now() + 60).await;
    assert!(h.added().is_empty());
    let shadowed = h
        .world
        .store
        .call(|c| {
            Ok(c.query_row(
                "SELECT json_extract(payload, '$.release_name') FROM event
                 WHERE name = 'release_shadowed'",
                [],
                |r| r.get::<_, String>(0),
            )?)
        })
        .await
        .unwrap();
    assert_eq!(shadowed, LOW);
}

/// Mutation: `listed` answers Take with nothing pickable: the add is refused as not listed.
#[tokio::test(start_paused = true)]
async fn with_nothing_to_pick_a_named_release_is_added_on_best_release() {
    for found in [vec![], vec![release(OTHER)]] {
        let h = Harness::with(Mode::default(), OUT, found);
        let added = h.add("Larkspur.2020.2160p.WEB-DL-NOBODY").await.unwrap();
        assert_eq!(added["picked"], false, "{added:#}");
        h.tracker.find(vec![release(BEST)]);
        for minute in 1..=3 {
            h.run(now() + minute * MINUTE).await;
        }
        assert_eq!(h.added(), [BEST], "Bowerbird chooses");
    }
}

/// Mutation: `any_out` true for every Part: the tracker is searched for a film not out.
#[tokio::test(start_paused = true)]
async fn a_film_not_out_lists_nothing_and_is_added_on_best_release() {
    let h = Harness::with(Mode::default(), NOT_OUT, vec![release(BEST)]);
    let listed = h.list().await;
    assert_eq!(listed["releases"], json!([]), "{listed:#}");
    assert_eq!(listed["out"], false);
    let added = h.add(BEST).await.unwrap();
    assert_eq!(added["picked"], false, "{added:#}");
    for minute in 1..=3 {
        h.run(now() + minute * MINUTE).await;
    }
    assert_eq!(h.want(&added["id"]).await["want"]["state"], "unreleased");
    assert_eq!(h.tracker.searches(), 0, "nothing out, nothing searched");
    assert!(h.added().is_empty());
}

/// Mutation: `asked` refuses a season with no Parts as NotFound.
#[tokio::test(start_paused = true)]
async fn a_season_the_source_lists_nothing_of_yet_lists_nothing() {
    let h = Harness::new(Mode::default());
    let input = json!({"kind": "show", "ids": {"tmdb_id": SHOW}, "profile_id": "hd", "season": 2});
    let listed = h.call("release_list", input).await.unwrap();
    assert_eq!(listed["releases"], json!([]), "{listed:#}");
    assert_eq!(listed["out"], false);
    assert_eq!(h.tracker.searches(), 0);
}

/// #1576. Mutation: `named` refuses no empty list: the Want is added on Best Release.
#[tokio::test(start_paused = true)]
async fn a_name_for_a_season_or_episode_the_show_lacks_is_refused() {
    let h = Harness::new(Mode::default());
    for name in [
        "Tidewater.S07.1080p.WEB-DL-GROUP",
        "Tidewater.S01E09.1080p.WEB-DL-GROUP",
    ] {
        let refused = h.add_show(name).await.unwrap_err();
        assert_eq!(refused.kind, ErrorKind::NotFound, "{refused:?}");
        assert!(refused.message.contains("Tidewater"), "{refused:?}");
    }
    let listed = h.call("want_list", json!({})).await.unwrap();
    assert_eq!(listed["total"], 0, "nothing written: {listed}");
    assert_eq!(h.tracker.searches(), 0);
}

/// #1613. Mutation: `named` ignores `absolute_numbers`: both names ask for every Part.
#[tokio::test(start_paused = true)]
async fn a_name_by_absolute_number_names_its_one_episode() {
    let h = Harness::new(Mode::default());
    let refused = h.add_show("Tidewater - 07 [1080p]").await.unwrap_err();
    assert_eq!(refused.kind, ErrorKind::NotFound, "{refused:?}");
    assert!(refused.message.contains("names no season"), "{refused:?}");

    let added = h.add_show("Tidewater - 03 [1080p]").await.unwrap();
    assert_eq!(added["picked"], false, "episode 3 is not out: {added:#}");
    assert_eq!(h.tracker.searches(), 0, "nothing out, nothing searched");
}

/// Mutation: `listed` refuses a Part not out: the add is refused.
#[tokio::test(start_paused = true)]
async fn a_name_for_an_episode_not_out_yet_is_added_on_best_release() {
    let h = Harness::new(Mode::default());
    let added = h
        .add_show("Tidewater.S01E03.1080p.WEB-DL-GROUP")
        .await
        .unwrap();
    assert_eq!(added["picked"], false, "{added:#}");
    assert_eq!(h.tracker.searches(), 0, "nothing out, nothing searched");
}

/// Mutation: `named` refuses no empty list: the Tracker is searched for season 7.
#[tokio::test(start_paused = true)]
async fn want_search_with_a_name_for_a_season_the_show_lacks_is_refused() {
    let h = Harness::with(Mode::default(), OUT, Vec::new());
    let input = json!({
        "kind": "show", "name": "Tidewater", "year": 2021, "ids": {"tmdb_id": SHOW},
        "profile_id": "hd",
    });
    let added = h.call("want_add", input).await.unwrap();
    for minute in 1..=3 {
        h.run(now() + minute * MINUTE).await;
    }
    let searched = h.tracker.searches();
    let input = json!({"want_id": added["id"], "release_name": "Tidewater.S07.1080p.WEB-DL-GROUP"});
    let refused = h.call("want_search", input).await.unwrap_err();
    assert_eq!(refused.kind, ErrorKind::NotFound, "{refused:?}");
    assert_eq!(
        h.tracker.searches(),
        searched,
        "no search for a season it lacks"
    );
}

impl Harness {
    /// The Want's Title's running Job.
    async fn running_job(&self) -> String {
        self.world
            .store
            .call(|c| {
                Ok(c.query_row(
                    "SELECT id FROM job WHERE json_extract(body, '$.state') = 'running'",
                    [],
                    |row| row.get(0),
                )?)
            })
            .await
            .unwrap()
    }

    async fn cancel_download(&self) {
        let job_id = self.running_job().await;
        self.call("download_cancel", json!({ "job_id": job_id }))
            .await
            .unwrap();
    }
}

/// BEHAVIORS.md 4.8 and 5.15: Best Release never takes a canceled Download's Release
/// again. The list marks it Blocked, and a pick still takes it.
/// Mutation: `not_pickable` refuses a blocked Release: the pick is a conflict.
/// Mutation: `ruled_out_words` ignores `blocked`: the row reads Refused.
#[tokio::test(start_paused = true)]
async fn a_blocked_release_is_listed_blocked_and_a_pick_takes_it() {
    let h = Harness::new(Mode::default());
    let start = now();
    let input = json!({
        "kind": "film", "name": "Larkspur", "year": 2020, "ids": {"tmdb_id": TMDB},
        "profile_id": "hd",
    });
    let added = h.call("want_add", input).await.unwrap();
    h.run(start).await;
    assert_eq!(h.added(), [BEST]);

    h.cancel_download().await;
    for minute in 1..=3 {
        h.run(start + minute * MINUTE).await;
    }
    assert_eq!(h.world.client.removed(), [ClientDownloadId::new("fake-1")]);
    assert_eq!(h.added(), [BEST], "Best Release does not take it again");
    let got = h.want(&added["id"]).await;
    let part = &got["seasons"][0]["parts"][0];
    assert_eq!(part["state"], "missing", "{got:#}");
    assert_eq!(
        got["want"]["state"], "stopped",
        "waits for the person: {got:#}"
    );

    let listed = h.list().await;
    let rows = listed["releases"].as_array().unwrap();
    let best = rows.iter().find(|row| row["name"] == BEST).unwrap();
    assert_eq!(
        (&best["ruled_out"], &best["pickable"], &best["best"]),
        (&json!("Blocked"), &json!(true), &json!(false)),
        "{listed:#}"
    );

    let input = json!({ "want_id": added["id"], "release_name": BEST });
    h.call("want_search", input).await.unwrap();
    h.run(start + 4 * MINUTE).await;
    assert_eq!(h.added(), [BEST, BEST], "picked by hand");
}

/// A canceled pick is no longer the person's choice: their Best Release takes the best, and
/// its file is not marked picked.
/// Mutation: `ask_cancel` keeps `picked`: the placed file reads picked.
#[tokio::test(start_paused = true)]
async fn a_canceled_pick_goes_on_to_best_release() {
    let h = Harness::new(Mode::default());
    let start = now();
    let added = h.add(LOW).await.unwrap();
    h.run(start).await;
    assert_eq!(h.added(), [LOW]);

    h.cancel_download().await;
    for minute in 1..=3 {
        h.run(start + minute * MINUTE).await;
    }
    assert_eq!(h.added(), [LOW], "nothing in its place by itself");
    let input = json!({ "want_id": added["id"] });
    h.call("want_search", input).await.unwrap();
    h.run(start + 4 * MINUTE).await;
    assert_eq!(h.added(), [LOW, BEST]);
    h.finish(2, start + 4 * MINUTE).await;
    let got = h.want(&added["id"]).await;
    assert_eq!(got["want"]["progress"]["available"], 1, "{got:#}");
    assert_eq!(got["want"]["picked"], json!([]), "{got:#}");
}

/// `any` added with Best Release, its first Download canceled with Cancel and remove.
async fn canceled_and_removed(h: &Harness, start: i64) -> Value {
    let input = json!({
        "kind": "film", "name": "Larkspur", "year": 2020, "ids": {"tmdb_id": TMDB},
        "profile_id": "any",
    });
    let added = h.call("want_add", input).await.unwrap();
    h.run(start).await;
    assert_eq!(h.added(), [BEST], "the best first");
    h.cancel_download().await;
    for minute in 1..=3 {
        h.run(start + minute * MINUTE).await;
    }
    assert_eq!(
        h.world.client.removed(),
        [ClientDownloadId::new("fake-1")],
        "removed"
    );
    added
}

/// BEHAVIORS.md 5.15 (#1899): Cancel and remove sends nothing in the Download's place, and no
/// Feed Release or scheduled search takes one for it later. The Want and its Part read
/// Stopped; the Job reads Canceled.
/// Mutation: `refuse` goes back to Search after a person's cancel: the next best is added.
/// Mutation: `SEARCHED` leaves out the `stopped` mark: the Feed's 720p is taken.
#[tokio::test(start_paused = true)]
async fn cancel_and_remove_sends_nothing_and_no_later_search_takes_one() {
    let h = Harness::new(Mode::default());
    let start = now();
    let added = canceled_and_removed(&h, start).await;
    assert_eq!(h.added(), [BEST], "nothing in its place");
    let searches = h.tracker.searches();

    let got = h.want(&added["id"]).await;
    assert_eq!(got["want"]["state"], "stopped", "{got:#}");
    let part = &got["seasons"][0]["parts"][0];
    assert_eq!(
        (&part["state"], &part["stopped"]),
        (&json!("missing"), &json!(true))
    );
    let jobs = h.call("job_list", json!({})).await.unwrap();
    let job = &jobs["items"][0];
    assert_eq!(job["state"], "failed", "{jobs:#}");
    assert!(job["canceled"].is_object(), "who canceled: {jobs:#}");

    h.tracker
        .publish(vec![release("Larkspur.2020.720p.BluRay-OTHERGROUP")]);
    for at in (0..2 * DAY).step_by(15 * 60) {
        h.run(start + 4 * MINUTE + at).await;
        h.engine.search_missing(start + at, false).await.unwrap();
    }
    assert_eq!(
        h.added(),
        [BEST],
        "two days of Feed and backlog rounds take nothing"
    );
    assert_eq!(h.tracker.searches(), searches, "nothing searched for it");
    let got = h.want(&added["id"]).await;
    assert_eq!(got["want"]["state"], "stopped", "{got:#}");
}

/// #1899: after Cancel and remove, the person's Best Release (a search of the Want) sends the
/// next fitting Release, never the canceled one.
/// Mutation: `search_title` keeps the `stopped` mark: nothing is searched.
#[tokio::test(start_paused = true)]
async fn best_release_after_cancel_and_remove_sends_the_next_fitting() {
    let h = Harness::new(Mode::default());
    let start = now();
    let added = canceled_and_removed(&h, start).await;
    let plan = json!({ "want_id": added["id"], "plan": true });
    let planned = h.call("want_search", plan).await.unwrap();
    assert_eq!(
        planned["part_ids"].as_array().map(Vec::len),
        Some(1),
        "{planned:#}"
    );

    h.call("want_search", json!({ "want_id": added["id"] }))
        .await
        .unwrap();
    h.run(start + 4 * MINUTE).await;
    assert_eq!(h.added(), [BEST, LOW]);
    let got = h.want(&added["id"]).await;
    assert_eq!(got["want"]["state"], "queued", "{got:#}");
}

/// #1899: Cancel and remove on a held film's upgrade keeps the held file, and no later Feed
/// Release upgrades it until the person asks.
/// Mutation: `kept_as_is!` leaves out the `stopped` mark: the Feed's other 1080p is taken.
#[tokio::test(start_paused = true)]
async fn cancel_and_remove_on_an_upgrade_takes_no_other() {
    let h = Harness::with(Mode::default(), OUT, vec![release(LOW)]);
    let start = now();
    let input = json!({
        "kind": "film", "name": "Larkspur", "year": 2020, "ids": {"tmdb_id": TMDB},
        "profile_id": "any",
    });
    let added = h.call("want_add", input).await.unwrap();
    h.run(start).await;
    h.finish(1, start + MINUTE).await;
    h.tracker.publish(vec![release(BEST)]);
    for minute in 2..=4 {
        h.run(start + minute * MINUTE).await;
    }
    assert_eq!(h.added(), [LOW, BEST], "the upgrade");
    h.cancel_download().await;
    for minute in 5..=7 {
        h.run(start + minute * MINUTE).await;
    }
    assert_eq!(h.world.client.removed(), [ClientDownloadId::new("fake-2")]);

    h.tracker
        .publish(vec![release("Larkspur.2020.1080p.BluRay-OTHERGROUP")]);
    for at in (0..DAY).step_by(15 * 60) {
        h.run(start + 8 * MINUTE + at).await;
    }
    assert_eq!(h.added(), [LOW, BEST], "no other upgrade");
    let got = h.want(&added["id"]).await;
    assert_eq!(got["want"]["progress"]["available"], 1, "{got:#}");
}

/// BEHAVIORS.md 1.24: a list for what a running Download holds lists what the Trackers have,
/// that Download's Release marked Running. A pick of another replaces it: the Download goes,
/// its Release is blocked, and the pick downloads in its place.
/// Mutation: `free_for_pick` freeing nothing: the list is a conflict.
/// Mutation: `picked_over` canceling as `cancel_download` does: Best Release takes the next
/// best, not the pick.
#[tokio::test(start_paused = true)]
async fn a_pick_replaces_the_running_download() {
    let h = Harness::new(Mode::default());
    let start = now();
    let input = json!({
        "kind": "film", "name": "Larkspur", "year": 2020, "ids": {"tmdb_id": TMDB},
        "profile_id": "hd",
    });
    let added = h.call("want_add", input).await.unwrap();
    h.run(start).await;
    assert_eq!(h.added(), [BEST]);

    let listed = h.list().await;
    assert_eq!(listed["running_release"], BEST, "{listed:#}");
    let rows = listed["releases"].as_array().unwrap();
    let row = |name: &str| rows.iter().find(|row| row["name"] == name).unwrap();
    assert_eq!(
        (&row(BEST)["ruled_out"], &row(BEST)["pickable"]),
        (&json!("Running"), &json!(false)),
        "{listed:#}"
    );
    assert_eq!(row(LOW)["pickable"], true, "{listed:#}");

    let input = json!({ "want_id": added["id"], "release_name": BEST });
    let same = h.call("want_search", input).await.unwrap_err();
    assert_eq!(same.kind, ErrorKind::Conflict, "{same:?}");

    let input = json!({ "want_id": added["id"], "release_name": LOW });
    h.call("want_search", input).await.unwrap();
    for minute in 1..=3 {
        h.run(start + minute * MINUTE).await;
    }
    assert_eq!(h.world.client.removed(), [ClientDownloadId::new("fake-1")]);
    assert_eq!(h.added(), [BEST, LOW], "the pick, not the next best");
    h.finish(2, start + 4 * MINUTE).await;
    let got = h.want(&added["id"]).await;
    assert_eq!(got["want"]["progress"]["available"], 1, "{got:#}");
    assert_eq!(
        got["want"]["picked"].as_array().unwrap().len(),
        1,
        "{got:#}"
    );

    let listed = h.list().await;
    let rows = listed["releases"].as_array().unwrap();
    let best = rows.iter().find(|row| row["name"] == BEST).unwrap();
    assert_eq!(best["ruled_out"], "Blocked", "{listed:#}");
}

impl Harness {
    /// What the last `title_changed` or `want_changed` says the change did.
    async fn last_change(&self) -> Option<String> {
        self.world
            .store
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
}

/// #1904, BEHAVIORS.md 4.9: a Profile change keeps a running pick's mark, which its Job
/// sets again when it places, and says so.
/// Mutation: `job::forget_picks` keeps nothing: the Want reads no pick while it downloads.
/// Mutation: the change line drops `pick kept`: it reads `1 downloading, unchanged`.
#[tokio::test(start_paused = true)]
async fn a_profile_change_keeps_a_running_pick() {
    let h = Harness::new(Mode::default());
    let start = now();
    let added = h.add(LOW).await.unwrap();
    h.run(start).await;
    assert_eq!(h.added(), [LOW]);
    let picked = h.want(&added["id"]).await["want"]["picked"].clone();
    assert_eq!(picked.as_array().map(Vec::len), Some(1), "{picked}");

    let title_id = h.want(&added["id"]).await["want"]["title"]["id"].clone();
    let input = json!({ "title_id": title_id, "profile_id": "any" });
    h.call("title_set", input).await.unwrap();
    assert_eq!(h.want(&added["id"]).await["want"]["picked"], picked);
    let change = h.last_change().await.unwrap_or_default();
    assert!(change.contains("1 downloading, pick kept"), "{change}");

    h.finish(1, start + MINUTE).await;
    let got = h.want(&added["id"]).await;
    assert_eq!(got["want"]["progress"]["available"], 1, "{got:#}");
    assert_eq!(
        got["want"]["picked"], picked,
        "the same pick after it places"
    );
    assert_eq!(h.added(), [LOW], "nothing replaced it");
}

/// #2777, BEHAVIORS.md 2.13: an edit to the Profile's Levels judges no running pick again.
/// Mutation: the Fetch poll judging a picked Download as an unpicked one: the 720p pick, out of
/// `hd`, is replaced by the 1080p.
#[tokio::test(start_paused = true)]
async fn a_profile_edit_keeps_a_running_pick() {
    let (save, read) = tokio::sync::watch::channel(Arc::new(
        serde_json::from_value(json!({
            "hd": { "levels": [{ "resolution": "1080p" }], "choose_after": "0s" },
        }))
        .unwrap(),
    ));
    let mut h = Harness::new(Mode::default());
    let plugins = Plugins {
        metadata_source: larkspur(OUT),
        indexers: common::indexers(vec![("tracker", h.tracker.clone())]),
        profiles: Profiles::new(read),
        ..h.world.plugins()
    };
    h.engine = h.world.engine(h.world.settings(), plugins);
    let start = now();
    h.add(LOW).await.unwrap();
    h.run(start).await;
    assert_eq!(h.added(), [LOW]);

    let edited = json!({
        "hd": { "levels": [{ "resolution": "1080p", "prefer_hdr": true }], "choose_after": "0s" },
    });
    save.send(Arc::new(serde_json::from_value(edited).unwrap()))
        .unwrap();
    h.run(start + MINUTE).await;
    h.run(start + 2 * DAY).await;
    assert_eq!(h.added(), [LOW], "nothing replaced it");
}

/// #1904, BEHAVIORS.md 4.9: Search now keeps a running pick's mark.
/// Mutation: `job::forget_picks` keeps nothing: the Want reads no pick while it downloads.
#[tokio::test(start_paused = true)]
async fn search_now_keeps_a_running_pick() {
    let h = Harness::new(Mode::default());
    let start = now();
    let added = h.add(LOW).await.unwrap();
    h.run(start).await;
    let picked = h.want(&added["id"]).await["want"]["picked"].clone();
    assert_eq!(picked.as_array().map(Vec::len), Some(1), "{picked}");

    h.call("want_search", json!({ "want_id": added["id"] }))
        .await
        .unwrap();
    assert_eq!(h.want(&added["id"]).await["want"]["picked"], picked);

    h.run(start + MINUTE).await;
    h.finish(1, start + MINUTE).await;
    let got = h.want(&added["id"]).await;
    assert_eq!(got["want"]["progress"]["available"], 1, "{got:#}");
    assert_eq!(
        got["want"]["picked"], picked,
        "the same pick after it places"
    );
    assert_eq!(h.added(), [LOW], "nothing replaced it");
}

/// 4k-bluray's Levels, choosing at once.
fn bluray() -> Profiles {
    common::profiles(json!({"4k-bluray": {
        "levels": [
            {"resolution": "2160p", "min": "18GB/h", "max": "45GB/h", "target": "30GB/h",
             "prefer_hdr": true},
            {"resolution": "2160p", "min": "4GB/h", "max": "18GB/h", "target": "10GB/h",
             "prefer_hdr": true},
            {"resolution": "1080p", "min": "1GB/h", "max": "11GB/h", "target": "8GB/h"},
        ],
        "choose_after": "0s",
    }}))
}

const ODYSSEY_DISC: &str = "The.Odyssey.2026.COMPLETE.UHD.BLURAY-SURCODE";
const ODYSSEY_BD50: &str = "The.Odyssey.2026.BD50.AVC.DTSHD.HUN-TRiNiTY";
const ODYSSEY_REMUX: &str =
    "The Odyssey 2026 2160p UHD Blu-ray Remux HDR HEVC DTS-HD MA 5 1-playBD";
const OBSESSION_DISC: &str = "Obsession 2025 COMPLETE UHD BLURAY-SURCODE";
const OBSESSION_UNTOUCHED: &str = "Obsession 2025 COMPLETE BLURAY-UNTOUCHED";
const DISC_REFUSED: &str = "disc image, not placed";

/// A two-hour film under `4k-bluray`, out, with `engine.take_files_it_cannot_check` as given, its one
/// Tracker finding each name at its GB/h.
struct Discs {
    world: World,
    engine: Engine,
    title_id: Value,
}

impl Discs {
    async fn new(
        take_files_it_cannot_check: bool,
        (name, year): (&str, u16),
        found: &[(&str, f64)],
    ) -> Self {
        let world = World::new();
        let found = (found.iter())
            .map(|(name, per_hour)| Release {
                bytes: Some((per_hour * 2.0 * 1e9) as u64),
                seeders: Some(10),
                ..common::release_from("tracker", name)
            })
            .collect();
        let plugins = Plugins {
            indexers: common::indexers(vec![("tracker", FakeFeed::finding(found))]),
            profiles: bluray(),
            ..world.plugins()
        };
        let settings = bowerbird_engine::EngineSettings {
            take_files_it_cannot_check,
            ..world.settings()
        };
        let engine = world.engine(settings, plugins);
        let (want, part_id) = world
            .matched_film(name, year, "4k-bluray", PartState::Missing, Some(120))
            .await;
        world
            .store
            .call(move |c| {
                c.execute(
                    "UPDATE part SET body = json_set(body, '$.release_dates.digital', ?2)
                     WHERE id = ?1",
                    (&part_id, OUT),
                )?;
                Ok(())
            })
            .await
            .unwrap();
        Self {
            world,
            engine,
            title_id: json!(want.title.id),
        }
    }

    /// One search and its Fetch: each name's judged step.
    async fn search(&self) -> Vec<Value> {
        let title_id = serde_json::from_value(self.title_id.clone()).unwrap();
        let jobs = self.engine.search_title(title_id).await.unwrap();
        for _ in 0..3 {
            self.engine.tick_at(now()).await.unwrap();
        }
        let steps = self.world.job_output(&self.engine, &jobs[0]).await["steps"].clone();
        (steps.as_array().unwrap().iter())
            .filter(|step| step["detail"]["name"] == "judged")
            .cloned()
            .collect()
    }

    async fn call(&self, name: &str, input: Value) -> Result<Value, OperationError> {
        let registry = self.world.registry_with(&bluray(), &self.engine);
        let context = CallContext {
            caller: Caller::User(UserId::generate()),
        };
        registry.call(context, name, input).await
    }

    fn added(&self) -> Vec<String> {
        (self.world.client.added().into_iter())
            .map(|r| r.name)
            .collect()
    }
}

fn judged<'a>(steps: &'a [Value], name: &str) -> &'a Value {
    (steps.iter())
        .find(|step| step["release_name"] == name)
        .unwrap_or_else(|| panic!("{name} not judged: {steps:#?}"))
}

/// #2887, BEHAVIORS.md 4.1 and 5.4: placement refuses a disc image while
/// `engine.take_files_it_cannot_check` is off, so Decide never fetches one, whatever its resolution.
/// Mutation: `reject_disc` accepts every Release: the Odyssey disc is fetched.
/// Mutation: Decide reads the Level before `rejects_at_any_size`: the 1080p discs read
/// "unknown resolution".
#[tokio::test(start_paused = true)]
async fn a_disc_image_is_never_chosen_while_take_files_it_cannot_check_is_off() {
    let odyssey = [
        (ODYSSEY_DISC, 33.8),
        (ODYSSEY_REMUX, 30.8),
        (ODYSSEY_BD50, 33.8),
    ];
    let discs = Discs::new(false, ("The Odyssey", 2026), &odyssey).await;
    let steps = discs.search().await;
    assert_eq!(discs.added(), [ODYSSEY_REMUX], "{steps:#?}");
    for name in [ODYSSEY_DISC, ODYSSEY_BD50] {
        let step = judged(&steps, name);
        assert_eq!(step["detail"]["ruled_out"], "rules", "{name}: {step:#}");
        let reason = step["reason"].as_str().unwrap();
        assert!(reason.contains(DISC_REFUSED), "{name}: {reason}");
        assert!(!reason.contains("resolution"), "{name}: {reason}");
    }

    let obsession = [(OBSESSION_DISC, 36.5), (OBSESSION_UNTOUCHED, 20.0)];
    let discs = Discs::new(false, ("Obsession", 2025), &obsession).await;
    let steps = discs.search().await;
    assert!(discs.added().is_empty(), "{steps:#?}");
    for name in [OBSESSION_DISC, OBSESSION_UNTOUCHED] {
        let step = judged(&steps, name);
        assert_eq!(step["reason"], DISC_REFUSED, "{name}: {step:#}");
    }
}

/// #2887: with `engine.take_files_it_cannot_check` on, a disc image is judged by its size like any
/// Release, and the nearer target wins.
/// Mutation: `reject_disc` ignores the setting: the disc is ruled out.
#[tokio::test(start_paused = true)]
async fn a_disc_image_is_judged_by_size_once_take_files_it_cannot_check_is_on() {
    let odyssey = [(ODYSSEY_DISC, 33.8), (ODYSSEY_REMUX, 30.8)];
    let discs = Discs::new(true, ("The Odyssey", 2026), &odyssey).await;
    let steps = discs.search().await;
    let step = judged(&steps, ODYSSEY_DISC);
    assert!(step["detail"]["ruled_out"].is_null(), "{step:#}");
    assert_eq!(discs.added().len(), 1, "{steps:#?}");
}

/// #2887: a pick of a disc image is refused before any fetch while placement would refuse
/// it, with the search's words.
/// Mutation: `not_pickable` allows `reject_disc`: the disc is fetched.
#[tokio::test(start_paused = true)]
async fn a_picked_disc_image_is_refused_before_fetch_while_take_files_it_cannot_check_is_off() {
    let discs = Discs::new(false, ("Obsession", 2025), &[(OBSESSION_DISC, 36.5)]).await;
    let listed = (discs
        .call("release_list", json!({ "title_id": discs.title_id }))
        .await)
        .unwrap();
    let row = &listed["releases"][0];
    assert_eq!(
        (
            &row["name"],
            &row["ruled_out"],
            &row["pickable"],
            &row["reason"]
        ),
        (
            &json!(OBSESSION_DISC),
            &json!("Disc image"),
            &json!(false),
            &json!(DISC_REFUSED)
        ),
        "{listed:#}"
    );
    let input = json!({ "title_id": discs.title_id, "release_name": OBSESSION_DISC });
    let refused = discs.call("want_search", input).await.unwrap_err();
    assert_eq!(refused.kind, ErrorKind::Conflict, "{refused:?}");
    assert!(refused.message.contains(DISC_REFUSED), "{refused:?}");
    for _ in 0..3 {
        discs.engine.tick_at(now()).await.unwrap();
    }
    assert!(discs.added().is_empty());
}
