//! BEHAVIORS.md 1 and 4, Choose: a person lists what the Trackers have and
//! takes one Release, even one the Profile rules out. The pick reuses the list's answers,
//! is kept until the person asks again, and a refused one gives way to the next best.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

use crate::common;

use std::ops::Deref;
use std::path::PathBuf;
use std::sync::Arc;

use bowerbird_core::fake::{FakeFeed, FakeMetadataSource};
use bowerbird_core::id::TitleId;
use bowerbird_core::plugin::{ClientDownloadId, DownloadFile, ReleaseDates, TitleMetadata};
use bowerbird_core::{
    CallContext, ErrorKind, ExternalIds, Kind, Mode, OperationError, PartState, Release,
};
use bowerbird_profiles::Profiles;
use bowerbird_wants::want;
use common::{DAY, Rig, World, agent, levels, now, unsized_release as release, user};
use serde_json::{Value, json};

const MINUTE: i64 = 60;
const TMDB: u64 = 700_001;
const SHOW: u64 = 700_002;
const OUT: &str = "2020-05-01";
const NOT_OUT: &str = "2099-05-01";
const BEST: &str = "Larkspur.2020.1080p.WEB-DL-GROUP";
/// Meets no Level of `hd`.
const LOW: &str = "Larkspur.2020.720p.WEB-DL-GROUP";
const OTHER: &str = "Brightwater.2020.1080p.WEB-DL-GROUP";

/// `hd` takes 1080p only, at once; `any` takes 720p too.
fn profiles() -> Value {
    json!({ "hd": levels(&["1080p"]), "any": levels(&["1080p", "720p"]) })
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
    rig: Rig,
    tracker: Arc<FakeFeed>,
}

impl Deref for Harness {
    type Target = Rig;

    fn deref(&self) -> &Rig {
        &self.rig
    }
}

impl Harness {
    fn new() -> Self {
        Self::with(OUT, vec![release(BEST), release(LOW), release(OTHER)])
    }

    /// Larkspur out on `digital`, and the tracker finding `found`.
    fn with(digital: &str, found: Vec<Release>) -> Self {
        Self::over(World::new(), digital, found)
    }

    fn over(world: World, digital: &str, found: Vec<Release>) -> Self {
        let tracker = FakeFeed::new(true);
        tracker.find(found);
        let rig = Rig::with(world, profiles(), |plugins| {
            plugins.metadata_source = larkspur(digital);
            plugins.indexers = common::indexers(vec![("tracker", tracker.clone())]);
        });
        Self { rig, tracker }
    }

    async fn list(&self) -> Value {
        let input = json!({"kind": "film", "ids": {"tmdb_id": TMDB}, "profile_id": "hd"});
        self.call("title_list_releases", input).await
    }

    async fn add(&self, release_name: &str) -> Result<Value, OperationError> {
        self.add_as(user(), release_name).await
    }

    async fn add_as(
        &self,
        caller: CallContext,
        release_name: &str,
    ) -> Result<Value, OperationError> {
        let input = json!({
            "kind": "film", "name": "Larkspur", "year": 2020, "ids": {"tmdb_id": TMDB},
            "profile_id": "hd", "release_name": release_name,
        });
        self.registry().call(caller, "title_create", input).await
    }

    /// Larkspur wanted under `profile`, Bowerbird to choose.
    async fn add_best(&self, profile: &str) -> Value {
        let input = json!({
            "kind": "film", "name": "Larkspur", "year": 2020, "ids": {"tmdb_id": TMDB},
            "profile_id": profile,
        });
        self.call("title_create", input).await
    }

    async fn add_show(&self, release_name: &str) -> Result<Value, OperationError> {
        let input = json!({
            "kind": "show", "name": "Tidewater", "year": 2021, "ids": {"tmdb_id": SHOW},
            "profile_id": "hd", "release_name": release_name,
        });
        self.try_call("title_create", input).await
    }

    /// Rounds at each of `minutes` after `start`.
    async fn minutes(&self, start: i64, minutes: std::ops::RangeInclusive<i64>) {
        for minute in minutes {
            self.run(start + minute * MINUTE).await;
        }
    }

    /// Download `n` (from 1) completes with one video named for its Release.
    async fn finish(&self, n: usize, at: i64) {
        let name = &self.taken()[n - 1];
        let file = DownloadFile {
            path: PathBuf::from(format!("/downloads/{name}/{name}.mkv")),
            bytes: 1000,
        };
        let id = ClientDownloadId::new(format!("fake-{n}"));
        self.client.complete(&id, vec![file]);
        for _ in 0..3 {
            self.engine.tick_at(at).await.unwrap();
        }
    }

    async fn want(&self, want_id: &Value) -> Value {
        self.call("title_read", json!({ "want_id": want_id })).await
    }

    async fn cancel_download(&self) {
        let job_id: String = (self.store)
            .call(|c| {
                Ok(c.query_row(
                    "SELECT id FROM job WHERE json_extract(body, '$.state') = 'running'",
                    [],
                    |row| row.get(0),
                )?)
            })
            .await
            .unwrap();
        self.call("title_cancel_download", json!({ "job_id": job_id }))
            .await;
    }

    /// What the last `title.profile_updated` says the change did.
    async fn last_change(&self) -> String {
        self.store
            .call(|c| {
                Ok(c.query_row(
                    "SELECT json_extract(payload, '$.change') FROM event
                     WHERE name = 'title.profile_updated' ORDER BY seq DESC LIMIT 1",
                    [],
                    |r| r.get(0),
                )?)
            })
            .await
            .unwrap()
    }
}

fn row<'a>(listed: &'a Value, name: &str) -> &'a Value {
    (listed["releases"].as_array().unwrap().iter())
        .find(|row| row["name"] == name)
        .unwrap_or_else(|| panic!("{name} not listed: {listed:#}"))
}

/// The film's list, a pick from it of a Release the Profile rules out, its Download placed,
/// a day in which nothing replaces it, and Search now, which forgets the pick.
#[tokio::test(start_paused = true)]
async fn a_ruled_out_release_is_listed_picked_placed_and_kept_until_search_now() {
    let h = Harness::new();
    let listed = h.list().await;
    let first = &listed["releases"][0];
    assert_eq!(first["name"], BEST, "listed, best first: {listed:#}");
    assert_eq!(first["best"], true, "listed");
    assert_eq!(first["ruled_out"], Value::Null, "listed");
    assert_eq!(first["indexer_id"], "tracker", "listed");
    assert_eq!(first["seeders"], 5, "listed");
    let low = row(&listed, LOW);
    assert_eq!(
        (&low["ruled_out"], &low["pickable"], &low["best"]),
        (&json!("Outside the profile"), &json!(true), &json!(false)),
        "listed"
    );
    assert_eq!(low["rule"], Value::Null, "listed: the profile is no rule");
    let other = row(&listed, OTHER);
    assert_eq!(
        (&other["ruled_out"], &other["pickable"]),
        (&json!("Other title"), &json!(true)),
        "listed: a person may know better"
    );
    assert_eq!(h.tracker.searches(), 1, "listed");
    assert!(h.taken().is_empty(), "a list starts nothing");

    let start = now();
    let added = h.add(LOW).await.unwrap();
    assert_eq!(added["picked"], true, "picked: {added:#}");
    h.run(start).await;
    assert_eq!(
        h.tracker.searches(),
        1,
        "picked: the list's answers, no second search"
    );
    assert_eq!(h.taken(), [LOW], "picked");

    h.finish(1, start).await;
    let want_id = &added["id"];
    let got = h.want(want_id).await;
    assert_eq!(got["want"]["progress"]["available"], 1, "placed: {got:#}");
    assert_eq!(
        got["want"]["picked"].as_array().unwrap().len(),
        1,
        "placed: the person's choice"
    );

    h.tracker.publish(vec![release(BEST)]);
    for at in (MINUTE..DAY).step_by(common::LOOK) {
        h.run(start + at).await;
    }
    assert_eq!(h.taken(), [LOW], "kept: a better release replaces no pick");
    assert_eq!(h.tracker.searches(), 1, "kept: a done want is not searched");

    h.call("title_search", json!({ "title_id": added["title"]["id"] }))
        .await;
    h.run(start + DAY).await;
    assert_eq!(h.taken(), [LOW, BEST], "Search now forgets the pick");
    let got = h.want(want_id).await;
    assert_eq!(got["want"]["picked"], json!([]), "Search now");
}

/// The list words a Rule's reject as `RuledOut::short` does, but names the audio language.
#[tokio::test(start_paused = true)]
async fn the_list_words_a_rule_as_the_rest_of_bowerbird_does() {
    const SUBBED: &str = "Larkspur.2020.1080p.WEB-DL.HC-GROUP";
    const FRENCH: &str = "Larkspur.2020.1080p.WEB-DL.FRENCH-GROUP";
    let h = Harness::with(OUT, vec![release(SUBBED), release(FRENCH)]);
    let listed = h.list().await;
    // `rule` names the Rule, so a page tells a reason with a number from one without.
    for (name, ruled_out, rule) in [
        (SUBBED, "Hardcoded subs", "reject_hardcoded_subs"),
        (FRENCH, "French audio", "languages"),
    ] {
        let row = row(&listed, name);
        assert_eq!(row["ruled_out"], ruled_out, "{name}: {listed:#}");
        assert_eq!(row["rule"], rule, "{name}: {listed:#}");
    }
}

/// Add lists, and refuses a pick, as the Title would be written: without an
/// Automation's Tag taken off there. A language Tag counts as the film's own.
#[tokio::test(start_paused = true)]
async fn a_tag_taken_off_in_add_judges_no_release() {
    const FRENCH: &str = "Larkspur.2020.1080p.WEB-DL.FRENCH-GROUP";
    let tracker = FakeFeed::new(true);
    tracker.find(vec![release(FRENCH)]);
    let rig = Rig::with(World::new(), profiles(), |plugins| {
        let mut film = larkspur_film(OUT);
        film.facts.original_language = None;
        plugins.metadata_source = Arc::new(FakeMetadataSource { titles: vec![film] });
        plugins.indexers = common::indexers(vec![("tracker", tracker.clone())]);
    });
    let french = json!({"name": "French", "triggers": ["title.metadata_refreshed"], "actions": {"tag_add": ["french"]}});
    rig.automate("french", french).await;
    let asked = |removed: Value| json!({"kind": "film", "ids": {"tmdb_id": TMDB}, "profile_id": "hd", "tags_removed": removed});
    let mut ruled_out = Vec::new();
    for removed in [json!([]), json!(["french"])] {
        let listed = rig.call("title_list_releases", asked(removed)).await;
        ruled_out.push(row(&listed, FRENCH)["rule"].clone());
    }
    assert_eq!(ruled_out, [json!(null), json!("languages")]);
}

/// A 3D Release of the plain one's Level, with more seeders, is never Best; the list
/// says 3D and a pick takes it.
#[tokio::test(start_paused = true)]
async fn a_3d_release_is_never_best_and_a_pick_takes_it() {
    const THREE_D: &str = "Larkspur.2020.1080p.WEB-DL.3D.HSBS-GROUP";
    let three_d = Release {
        seeders: Some(500),
        ..release(THREE_D)
    };
    let h = Harness::with(OUT, vec![three_d, release(BEST)]);
    let listed = h.list().await;
    assert_eq!(listed["releases"][0]["name"], BEST, "{listed:#}");
    assert_eq!(listed["releases"][0]["best"], true);
    let row = row(&listed, THREE_D);
    assert_eq!(
        (&row["ruled_out"], &row["pickable"], &row["best"]),
        (&json!("3D"), &json!(true), &json!(false))
    );

    let added = h.add(THREE_D).await.unwrap();
    assert_eq!(added["picked"], true, "{added:#}");
    h.run(now()).await;
    assert_eq!(h.taken(), [THREE_D]);
}

/// A group's name is never read for burned-in subtitles, so its only Release is taken.
#[tokio::test(start_paused = true)]
async fn a_wanted_film_whose_only_release_is_from_a_group_ending_in_subs_is_taken() {
    const NORDSUBS: &str = "Larkspur.2020.1080p.WEB-DL.DDP5.1.H.264-NORDSUBS";
    let h = Harness::with(OUT, vec![release(NORDSUBS)]);
    h.add_best("hd").await;
    h.run(now()).await;
    assert_eq!(h.taken(), [NORDSUBS]);
}

#[tokio::test(start_paused = true)]
async fn a_pick_the_client_refuses_gives_way_to_the_next_best() {
    let h = Harness::new();
    h.client.fail_adds_of(
        LOW,
        OperationError::new(ErrorKind::InvalidInput, "not a torrent"),
    );
    let added = h.add(LOW).await.unwrap();
    h.minutes(now(), 1..=30).await;
    let got = h.want(&added["id"]).await;
    let part = &got["seasons"][0]["parts"][0];
    assert_eq!(part["state"], "downloading", "{got:#}");
    assert_eq!(h.taken(), [LOW, BEST], "the refused add, then the best");
    assert_eq!(got["want"]["picked"], json!([]), "{got:#}");
}

#[tokio::test(start_paused = true)]
async fn a_pick_of_no_release_one_not_listed_or_an_agents_of_another_film_is_refused_before_adding()
{
    let h = Harness::new();
    for (caller, name, kind, says) in [
        (user(), " ", ErrorKind::InvalidInput, ""),
        (
            user(),
            "Larkspur.2020.2160p.WEB-DL-NOBODY",
            ErrorKind::NotFound,
            "",
        ),
        (agent(), OTHER, ErrorKind::Conflict, "Other title"),
    ] {
        let refused = h.add_as(caller, name).await.unwrap_err();
        assert_eq!(refused.kind, kind, "{name:?}: {refused:?}");
        assert!(refused.message.contains(says), "{name:?}: {refused:?}");
        let listed = h.call("title_list_wanted", json!({})).await;
        assert_eq!(listed["total"], 0, "{name:?}: nothing written: {listed}");
        h.run(now() + MINUTE).await;
        assert!(h.taken().is_empty(), "{name:?}: no fallback to Best");
    }
}

/// The worker, woken by the new Want, matches it and starts its search before the pick.
#[tokio::test(start_paused = true)]
async fn a_pick_wins_over_the_search_its_add_started() {
    let h = Harness::new();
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
        described: real.described.clone(),
    };
    let registry = h.registry_picking(&h.profiles, &h.engine, &pick_of);
    let input = json!({
        "kind": "film", "name": "Larkspur", "year": 2020, "ids": {"tmdb_id": TMDB},
        "profile_id": "hd", "release_name": LOW,
    });
    common::call(&registry, "title_create", input).await;
    let canceled = "SELECT count(*) FROM job WHERE json_extract(body, '$.state') = 'canceled'";
    assert_eq!(
        h.count(canceled).await,
        1,
        "the worker's search started, then gave way"
    );
    h.run(now()).await;
    assert_eq!(h.taken(), [LOW]);
}

#[tokio::test(start_paused = true)]
async fn in_shadow_a_picked_release_is_recorded_and_nothing_is_added() {
    let mut world = World::new();
    world.mode = Mode::Shadow;
    let h = Harness::over(world, OUT, vec![release(BEST), release(LOW)]);
    h.add(LOW).await.unwrap();
    h.run(now() + MINUTE).await;
    assert!(h.taken().is_empty());
    let shadowed = (h.store)
        .call(|c| {
            Ok(c.query_row(
                "SELECT json_extract(payload, '$.release_name') FROM event
                 WHERE name = 'title.shadow_matched'",
                [],
                |r| r.get::<_, String>(0),
            )?)
        })
        .await
        .unwrap();
    assert_eq!(shadowed, LOW);
}

/// A person's pick may take another film's Release, so it is not nothing to pick.
#[tokio::test(start_paused = true)]
async fn a_person_adds_a_film_with_another_films_release() {
    let h = Harness::with(OUT, vec![release(OTHER)]);
    let unlisted = h.add("Larkspur.2020.2160p.WEB-DL-NOBODY").await;
    assert_eq!(unlisted.unwrap_err().kind, ErrorKind::NotFound);
    let added = h.add(OTHER).await.unwrap();
    assert_eq!(added["picked"], true, "{added:#}");
    h.run(now() + MINUTE).await;
    assert_eq!(h.taken(), [OTHER]);
}

#[tokio::test(start_paused = true)]
async fn with_nothing_to_pick_a_named_release_is_added_on_best_release() {
    for (caller, found) in [(user(), vec![]), (agent(), vec![release(OTHER)])] {
        let h = Harness::with(OUT, found);
        let name = "Larkspur.2020.2160p.WEB-DL-NOBODY";
        let added = h.add_as(caller, name).await.unwrap();
        assert_eq!(added["picked"], false, "{added:#}");
        h.tracker.find(vec![release(BEST)]);
        h.minutes(now(), 1..=3).await;
        assert_eq!(h.taken(), [BEST], "Bowerbird chooses");
    }
}

#[tokio::test(start_paused = true)]
async fn a_film_not_out_lists_nothing_and_is_added_on_best_release() {
    let h = Harness::with(NOT_OUT, vec![release(BEST)]);
    let listed = h.list().await;
    assert_eq!(listed["releases"], json!([]), "{listed:#}");
    assert_eq!(listed["out"], false);
    let added = h.add(BEST).await.unwrap();
    assert_eq!(added["picked"], false, "{added:#}");
    h.minutes(now(), 1..=3).await;
    assert_eq!(h.want(&added["id"]).await["want"]["state"], "unreleased");
    assert_eq!(h.tracker.searches(), 0, "nothing out, nothing searched");
    assert!(h.taken().is_empty());
}

/// A season the source lists nothing of lists nothing, a name for a season or
/// episode the show lacks is refused, and once the show is wanted `title_search` refuses it too.
#[tokio::test(start_paused = true)]
async fn what_a_show_lacks_lists_nothing_and_is_refused_by_name_with_no_search() {
    let h = Harness::with(OUT, Vec::new());
    let input = json!({"kind": "show", "ids": {"tmdb_id": SHOW}, "profile_id": "hd", "season": 2});
    let listed = h.call("title_list_releases", input).await;
    assert_eq!(listed["releases"], json!([]), "season 2: {listed:#}");
    assert_eq!(listed["out"], false, "season 2");

    for (name, says) in [
        ("Tidewater.S07.1080p.WEB-DL-GROUP", "Tidewater"),
        ("Tidewater.S01E09.1080p.WEB-DL-GROUP", "Tidewater"),
        ("Tidewater - 07 [1080p]", "names no season"),
    ] {
        let refused = h.add_show(name).await.unwrap_err();
        assert_eq!(refused.kind, ErrorKind::NotFound, "{name}: {refused:?}");
        assert!(refused.message.contains(says), "{name}: {refused:?}");
    }
    let listed = h.call("title_list_wanted", json!({})).await;
    assert_eq!(listed["total"], 0, "refused: nothing written: {listed}");
    assert_eq!(h.tracker.searches(), 0, "listed and refused");

    let input = json!({
        "kind": "show", "name": "Tidewater", "year": 2021, "ids": {"tmdb_id": SHOW},
        "profile_id": "hd",
    });
    let added = h.call("title_create", input).await;
    h.minutes(now(), 1..=3).await;
    let searched = h.tracker.searches();
    let input = json!({"title_id": added["title"]["id"], "release_name": "Tidewater.S07.1080p.WEB-DL-GROUP"});
    let refused = h.try_call("title_set_pick", input).await.unwrap_err();
    assert_eq!(
        refused.kind,
        ErrorKind::NotFound,
        "title_set_pick: {refused:?}"
    );
    assert_eq!(h.tracker.searches(), searched, "title_set_pick");
}

/// An absolute number names its one episode, as `S01E03` does.
#[tokio::test(start_paused = true)]
async fn a_name_for_an_episode_not_out_yet_is_added_on_best_release() {
    for name in [
        "Tidewater.S01E03.1080p.WEB-DL-GROUP",
        "Tidewater - 03 [1080p]",
    ] {
        let h = Harness::new();
        let added = h.add_show(name).await.unwrap();
        assert_eq!(added["picked"], false, "{name}: {added:#}");
        assert_eq!(h.tracker.searches(), 0, "{name}: nothing out");
    }
}

/// BEHAVIORS.md 5.15: no Feed or search by hand takes a canceled Download's
/// Release again. The list says why, and a pick takes it. Forgotten, Bowerbird may choose it.
#[tokio::test(start_paused = true)]
async fn a_canceled_downloads_release_is_taken_again_only_by_a_pick_or_once_forgotten() {
    let h = Harness::with(OUT, vec![release(BEST)]);
    let start = now();
    let added = h.add_best("hd").await;
    h.run(start).await;
    assert_eq!(h.taken(), [BEST], "wanted");

    h.cancel_download().await;
    h.minutes(start, 1..=3).await;
    assert_eq!(
        h.client.removed(),
        [ClientDownloadId::new("fake-1")],
        "canceled"
    );
    let got = h.want(&added["id"]).await;
    assert_eq!(got["want"]["state"], "missing", "canceled: {got:#}");
    let jobs = h.call("job_list", json!({})).await;
    let job = &jobs["items"][0];
    assert_eq!(job["state"], "failed", "canceled: {jobs:#}");
    assert!(job["canceled"].is_object(), "who canceled: {jobs:#}");

    // With an id of its own, so the Feed reads it as new.
    h.tracker.publish([Release {
        id: common::release_from("tracker", "posted again").id,
        ..release(BEST)
    }]);
    for at in (0..2 * DAY).step_by(common::LOOK) {
        h.run(start + 4 * MINUTE + at).await;
    }
    assert_eq!(h.taken(), [BEST], "the feed");
    let search = json!({ "title_id": added["title"]["id"] });
    h.call("title_search", search.clone()).await;
    let start = start + 2 * DAY;
    h.minutes(start, 5..=7).await;
    assert_eq!(h.taken(), [BEST], "a search by hand");

    let listed = h.list().await;
    let best = row(&listed, BEST);
    assert_eq!(
        (&best["ruled_out"], &best["best"], &best["pickable"]),
        (&json!("Blocked"), &json!(false), &json!(true)),
        "{listed:#}"
    );
    let why = best["reason"].as_str().unwrap();
    assert!(why.contains("canceled · "), "{why}");
    let pick = json!({ "title_id": added["title"]["id"], "release_name": BEST });
    h.call("title_set_pick", pick).await;
    h.minutes(start, 8..=9).await;
    assert_eq!(h.taken(), [BEST; 2], "a pick");

    h.cancel_download().await;
    h.minutes(start, 10..=11).await;
    h.call("title_clear_refusals", search).await;
    h.minutes(start, 12..=13).await;
    assert_eq!(h.taken(), [BEST; 3], "forgotten");
}

/// A canceled pick is no longer the person's choice: their Best takes the best, and
/// its file is not marked picked.
#[tokio::test(start_paused = true)]
async fn a_canceled_pick_goes_on_to_best_release() {
    let h = Harness::new();
    let start = now();
    let added = h.add(LOW).await.unwrap();
    h.run(start).await;
    assert_eq!(h.taken(), [LOW]);

    h.cancel_download().await;
    h.minutes(start, 1..=3).await;
    assert_eq!(h.taken(), [LOW], "nothing in its place by itself");
    h.call("title_search", json!({ "title_id": added["title"]["id"] }))
        .await;
    h.run(start + 4 * MINUTE).await;
    assert_eq!(h.taken(), [LOW, BEST]);
    h.finish(2, start + 4 * MINUTE).await;
    let got = h.want(&added["id"]).await;
    assert_eq!(got["want"]["progress"]["available"], 1, "{got:#}");
    assert_eq!(got["want"]["picked"], json!([]), "{got:#}");
}

/// BEHAVIORS.md 5.15: canceling a held film's upgrade keeps the held file, and a Feed's same
/// upgrade is not taken again.
#[tokio::test(start_paused = true)]
async fn a_canceled_upgrade_keeps_the_held_file_and_is_not_taken_again() {
    let h = Harness::with(OUT, vec![release(LOW)]);
    let start = now();
    let added = h.add_best("any").await;
    h.run(start).await;
    h.finish(1, start + MINUTE).await;
    h.tracker.publish(vec![release(BEST)]);
    h.minutes(start, 2..=4).await;
    assert_eq!(h.taken(), [LOW, BEST], "the upgrade");
    h.cancel_download().await;
    h.minutes(start, 5..=7).await;
    assert_eq!(h.client.removed(), [ClientDownloadId::new("fake-2")]);
    let got = h.want(&added["id"]).await;
    assert_eq!(got["want"]["progress"]["available"], 1, "{got:#}");

    // Posted again, so the Feed reads it as new.
    let again = Release {
        id: common::release_from("tracker", "posted again").id,
        ..release(BEST)
    };
    h.tracker.publish(vec![again]);
    for at in (0..DAY / 2).step_by(common::LOOK) {
        h.run(start + 8 * MINUTE + at).await;
    }
    assert_eq!(h.taken(), [LOW, BEST]);
}

/// BEHAVIORS.md 1.24: a list for what a running Download holds lists what the Trackers have,
/// that Download's Release marked Running. A pick of another replaces it: the Download goes,
/// its Release is blocked, and the pick downloads in its place.
#[tokio::test(start_paused = true)]
async fn a_pick_replaces_the_running_download() {
    let h = Harness::new();
    let start = now();
    let added = h.add_best("hd").await;
    h.run(start).await;
    assert_eq!(h.taken(), [BEST]);

    let listed = h.list().await;
    assert_eq!(listed["running_release"], BEST, "{listed:#}");
    let best = row(&listed, BEST);
    assert_eq!(
        (&best["ruled_out"], &best["pickable"]),
        (&json!("Running"), &json!(false)),
        "{listed:#}"
    );
    assert_eq!(row(&listed, LOW)["pickable"], true, "{listed:#}");

    let input = json!({ "title_id": added["title"]["id"], "release_name": BEST });
    let same = h.try_call("title_set_pick", input).await.unwrap_err();
    assert_eq!(same.kind, ErrorKind::Conflict, "{same:?}");

    let input = json!({ "title_id": added["title"]["id"], "release_name": LOW });
    let answer = h.call("title_set_pick", input).await;
    let job = &answer["jobs"][0];
    assert_eq!(
        (&job["release_name"], &job["picked"]),
        (&json!(LOW), &json!(true)),
        "the job as the pick leaves it: {answer:#}"
    );
    h.minutes(start, 1..=3).await;
    assert_eq!(h.client.removed(), [ClientDownloadId::new("fake-1")]);
    assert_eq!(h.taken(), [BEST, LOW], "the pick, not the next best");
    h.finish(2, start + 4 * MINUTE).await;
    let got = h.want(&added["id"]).await;
    assert_eq!(got["want"]["progress"]["available"], 1, "{got:#}");
    let picked = got["want"]["picked"].as_array().unwrap();
    assert_eq!(picked.len(), 1, "{got:#}");

    let listed = h.list().await;
    assert_eq!(row(&listed, BEST)["ruled_out"], "Blocked", "{listed:#}");
}

/// BEHAVIORS.md 4.9: Search now and a Profile change each keep a running pick's mark,
/// which its Job sets again when it places. The Profile change says so.
#[tokio::test(start_paused = true)]
async fn search_now_and_a_profile_change_keep_a_running_pick() {
    let h = Harness::new();
    let start = now();
    let added = h.add(LOW).await.unwrap();
    h.run(start).await;
    assert_eq!(h.taken(), [LOW], "picked");
    let got = h.want(&added["id"]).await;
    let picked = got["want"]["picked"].clone();
    assert_eq!(picked.as_array().map(Vec::len), Some(1), "{picked}");

    h.call("title_search", json!({ "title_id": added["title"]["id"] }))
        .await;
    let after = h.want(&added["id"]).await["want"]["picked"].clone();
    assert_eq!(after, picked, "Search now");
    h.run(start + MINUTE).await;
    assert_eq!(h.taken(), [LOW], "Search now replaced nothing");

    let input = json!({ "title_id": got["want"]["title"]["id"], "profile_id": "any" });
    h.call("title_set_profile", input).await;
    let after = h.want(&added["id"]).await["want"]["picked"].clone();
    assert_eq!(after, picked, "the profile change");
    let change = h.last_change().await;
    assert!(change.contains("1 downloading, pick kept"), "{change}");

    h.finish(1, start + 2 * MINUTE).await;
    let got = h.want(&added["id"]).await;
    assert_eq!(got["want"]["progress"]["available"], 1, "placed: {got:#}");
    assert_eq!(got["want"]["picked"], picked, "placed: the same pick");
    assert_eq!(h.taken(), [LOW], "placed: nothing replaced it");
}

/// BEHAVIORS.md 2.13: an edit to the Profile's Levels judges no running pick again.
#[tokio::test(start_paused = true)]
async fn a_profile_edit_keeps_a_running_pick() {
    let read_from = |saved: Value| Arc::new(serde_json::from_value(saved).unwrap());
    let (save, read) = tokio::sync::watch::channel(read_from(common::hd()));
    let mut h = Harness::new();
    h.rig.plugins.profiles = Profiles::new(read);
    h.rig.restart();
    let start = now();
    h.add(LOW).await.unwrap();
    h.run(start).await;
    assert_eq!(h.taken(), [LOW]);

    let edited = json!({
        "hd": { "levels": [{ "resolution": "1080p", "prefer_hdr": true }] },
    });
    save.send(read_from(edited)).unwrap();
    h.run(start + MINUTE).await;
    h.run(start + 2 * DAY).await;
    assert_eq!(h.taken(), [LOW], "nothing replaced it");
}

/// uhd-bluray's Levels, choosing at once.
fn bluray() -> Value {
    json!({"uhd-bluray": {
        "levels": [
            {"resolution": "2160p", "min": "18GB/h", "max": "45GB/h", "target": "30GB/h",
             "prefer_hdr": true},
            {"resolution": "2160p", "min": "4GB/h", "max": "18GB/h", "target": "10GB/h",
             "prefer_hdr": true},
            {"resolution": "1080p", "min": "1GB/h", "max": "11GB/h", "target": "8GB/h"},
        ],
    }})
}

const ODYSSEY_DISC: &str = "The.Odyssey.2026.COMPLETE.UHD.BLURAY-SURCODE";
const ODYSSEY_BD50: &str = "The.Odyssey.2026.BD50.AVC.DTSHD.HUN-TRiNiTY";
const ODYSSEY_REMUX: &str =
    "The Odyssey 2026 2160p UHD Blu-ray Remux HDR HEVC DTS-HD MA 5 1-playBD";
const OBSESSION_DISC: &str = "Obsession 2025 COMPLETE UHD BLURAY-SURCODE";
const OBSESSION_UNTOUCHED: &str = "Obsession 2025 COMPLETE BLURAY-UNTOUCHED";
const DISC_REFUSED: &str = "disc image, not placed";

/// A two-hour film under `uhd-bluray`, out, with `storage.allow_unchecked_files` as given, its one
/// Tracker finding each name at its GB/h.
struct Discs {
    rig: Rig,
    title_id: TitleId,
}

impl Deref for Discs {
    type Target = Rig;

    fn deref(&self) -> &Rig {
        &self.rig
    }
}

impl Discs {
    async fn new(
        allow_unchecked_files: bool,
        (name, year): (&str, u16),
        found: &[(&str, f64)],
    ) -> Self {
        let mut world = World::new();
        world.storage.allow_unchecked_files = allow_unchecked_files;
        let found = (found.iter())
            .map(|(name, per_hour)| Release {
                bytes: Some((per_hour * 2.0 * 1e9) as u64),
                seeders: Some(10),
                ..common::release_from("tracker", name)
            })
            .collect();
        let rig = Rig::with(world, bluray(), |plugins| {
            plugins.indexers = common::indexers(vec![("tracker", FakeFeed::finding(found))]);
        });
        let (want, part_id) = rig
            .matched_film(name, year, "uhd-bluray", PartState::Missing, Some(120))
            .await;
        rig.store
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
            rig,
            title_id: want.title.id,
        }
    }

    /// One search and its Fetch: each name's judged step.
    async fn search(&self) -> Vec<Value> {
        let jobs = (self.engine.search_title(self.title_id.clone()).await).unwrap();
        for _ in 0..3 {
            self.engine.tick_at(now()).await.unwrap();
        }
        let steps = self.job_output(&self.engine, &jobs[0]).await["steps"].clone();
        (steps.as_array().unwrap().iter())
            .filter(|step| step["detail"]["name"] == "judged")
            .cloned()
            .collect()
    }
}

fn judged<'a>(steps: &'a [Value], name: &str) -> &'a Value {
    (steps.iter())
        .find(|step| step["release_name"] == name)
        .unwrap_or_else(|| panic!("{name} not judged: {steps:#?}"))
}

/// BEHAVIORS.md 4.1 and 5.4: placement refuses a disc image while
/// `storage.allow_unchecked_files` is off, so Decide never fetches one, whatever its
/// resolution, and a pick of one is refused before any fetch, with the search's words.
#[tokio::test(start_paused = true)]
async fn a_disc_image_is_never_chosen_or_picked_while_allow_unchecked_files_is_off() {
    let odyssey = [
        (ODYSSEY_DISC, 33.8),
        (ODYSSEY_REMUX, 30.8),
        (ODYSSEY_BD50, 33.8),
    ];
    let discs = Discs::new(false, ("The Odyssey", 2026), &odyssey).await;
    let steps = discs.search().await;
    assert_eq!(discs.taken(), [ODYSSEY_REMUX], "{steps:#?}");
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
    assert!(discs.taken().is_empty(), "{steps:#?}");
    for name in [OBSESSION_DISC, OBSESSION_UNTOUCHED] {
        let step = judged(&steps, name);
        assert_eq!(step["reason"], DISC_REFUSED, "{name}: {step:#}");
    }

    let input = json!({ "title_id": discs.title_id });
    let listed = discs.call("title_list_releases", input).await;
    let row = row(&listed, OBSESSION_DISC);
    assert_eq!(
        (&row["ruled_out"], &row["pickable"], &row["reason"]),
        (&json!("Disc image"), &json!(false), &json!(DISC_REFUSED)),
        "listed: {listed:#}"
    );
    let input = json!({ "title_id": discs.title_id, "release_name": OBSESSION_DISC });
    let refused = discs.try_call("title_set_pick", input).await.unwrap_err();
    assert_eq!(refused.kind, ErrorKind::Conflict, "picked: {refused:?}");
    assert!(
        refused.message.contains(DISC_REFUSED),
        "picked: {refused:?}"
    );
    for _ in 0..3 {
        discs.engine.tick_at(now()).await.unwrap();
    }
    assert!(discs.taken().is_empty(), "picked");
}

/// With `storage.allow_unchecked_files` on, a disc image is judged by its size like any
/// Release, and the nearer target wins.
#[tokio::test(start_paused = true)]
async fn a_disc_image_is_judged_by_size_once_allow_unchecked_files_is_on() {
    let odyssey = [(ODYSSEY_DISC, 33.8), (ODYSSEY_REMUX, 30.8)];
    let discs = Discs::new(true, ("The Odyssey", 2026), &odyssey).await;
    let steps = discs.search().await;
    let step = judged(&steps, ODYSSEY_DISC);
    assert!(step["detail"]["ruled_out"].is_null(), "{step:#}");
    assert_eq!(discs.taken().len(), 1, "{steps:#?}");
}
