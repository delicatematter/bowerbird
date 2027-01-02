//! Choose on an episode of a later season (BEHAVIORS.md 1.13).
#![allow(clippy::unwrap_used, reason = "tests")]

use crate::common;

use std::ops::Deref;
use std::sync::Arc;

use bowerbird_core::fake::{FakeFeed, FakeMetadataSource};
use bowerbird_core::plugin::{
    EpisodeOrder, EpisodeOrderName, OrderedEpisode, ShowStatus, TitleMetadata,
};
use common::{Rig, World, now, release_from};
use serde_json::{Value, json};

const MINUTE: i64 = 60;
const SHOW: u64 = 700_102;
const PACK: &str = "Fernhollow.S02.1080p.WEB-DL-GRP";
const PACK_S4: &str = "Fernhollow.S04.1080p.WEB-DL-GRP";
const E1: &str = "Fernhollow.S02E01.1080p.WEB-DL-GRP";
const E1_OTHER: &str = "Fernhollow.S02E01.1080p.WEB-DL-OTHER";

/// Two seasons of two episodes, all out.
fn fernhollow() -> TitleMetadata {
    let episodes = [
        (1, 1, "2021-03-01"),
        (1, 2, "2021-03-02"),
        (2, 1, "2022-03-01"),
        (2, 2, "2022-03-02"),
    ];
    TitleMetadata {
        status: None,
        year: Some(2021),
        ..common::show("Fernhollow", SHOW, ShowStatus::Continuing, &episodes)
    }
}

/// `alternate` calls aired season 2 its season 4, a number no aired season has.
fn fernhollow_with_s4() -> TitleMetadata {
    let mut show = fernhollow();
    let mut episodes = Vec::new();
    for (tvdb_id, part) in (1..).zip(&mut show.parts) {
        part.tvdb_id = Some(tvdb_id);
        if let (Some(2), Some(number)) = (part.season, part.number) {
            episodes.push(OrderedEpisode {
                tvdb_id,
                season: 4,
                number,
            });
        }
    }
    show.orders = vec![EpisodeOrder {
        order: EpisodeOrderName::Alternate,
        episodes,
    }];
    show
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
        Self::of(fernhollow())
    }

    fn of(show: TitleMetadata) -> Self {
        let tracker = Arc::new(FakeFeed {
            has_feed: true,
            terms: Some("Fernhollow S02E01".into()),
            ..FakeFeed::default()
        });
        let rig = Rig::with(World::new(), common::hd(), |plugins| {
            plugins.metadata_source = Arc::new(FakeMetadataSource { titles: vec![show] });
            plugins.indexers = common::indexers(vec![("tracker", tracker.clone())]);
        });
        Self { rig, tracker }
    }

    fn find(&self, names: &[&str]) {
        let found = names.iter().map(|name| release_from("tracker", name));
        self.tracker.find(found.collect());
    }

    async fn minutes(&self, start: i64, minutes: std::ops::RangeInclusive<i64>) {
        for minute in minutes {
            self.run(start + minute * MINUTE).await;
        }
    }

    /// Fernhollow wanted under `hd`, matched and searched: its `title_read` answer.
    async fn wanted(&self) -> Value {
        let input = json!({
            "kind": "show", "name": "Fernhollow", "year": 2021, "ids": {"tmdb_id": SHOW},
            "profile_id": "hd",
        });
        let added = self.call("title_create", input).await;
        // Behind the wall clock, so a match stamped by the wall clock and not by the round's
        // `now` hides the round's own search.
        self.minutes(now() - 10 * MINUTE, 0..=2).await;
        self.call("title_read", json!({"want_id": added["id"]}))
            .await
    }

    async fn pick(&self, title_id: &Value, name: &str) -> Value {
        let input = json!({"title_id": title_id, "release_name": name});
        self.call("title_set_pick", input).await
    }

    /// `title_list_releases` for season 2, or its `episode`, and what the Tracker was asked for it.
    async fn list(&self, title_id: &Value, episode: Option<u32>) -> (Value, Vec<Asked>) {
        let before = self.asked().len();
        let input = json!({"title_id": title_id, "season": 2, "episode": episode});
        let listed = self.call("title_list_releases", input).await;
        (listed, self.asked().split_off(before))
    }

    fn asked(&self) -> Vec<Asked> {
        let queries = self.tracker.queries().into_iter();
        queries.map(|asked| (asked.season, asked.number)).collect()
    }
}

/// A search's season and episode.
type Asked = (Option<u32>, Option<u32>);

/// Each search says what each Tracker was asked and how many Releases it brought: a Want's
/// that found nothing, and a list's. A list asks for the episode or season it
/// is for, though season 1 is still missing.
#[tokio::test(start_paused = true)]
async fn each_search_says_what_it_asked_and_a_list_asks_for_what_it_is_for() {
    let h = Harness::new();
    let got = h.wanted().await;
    let terms =
        |found| json!({"indexer_id": "tracker", "terms": "Fernhollow S02E01", "releases": found});
    let missed = got["want"]["missed"].as_array().unwrap();
    assert!(!missed.is_empty(), "the want: {got}");
    for one in missed {
        assert_eq!(one["lead"], "Nothing found", "the want: {one}");
        assert_eq!(one["terms"], json!([terms(0)]), "the want: {one}");
    }

    let title_id = &got["want"]["title"]["id"];
    let (listed, asked) = h.list(title_id, Some(1)).await;
    // Finding nothing, it asks the season too.
    let episode_then_season = [(Some(2), Some(1)), (Some(2), None)];
    assert_eq!(asked, episode_then_season, "episode 1");
    assert_eq!(listed["terms"], json!([terms(0), terms(0)]), "episode 1");

    let (_, asked) = h.list(title_id, None).await;
    assert_eq!(asked.last(), Some(&(Some(2), None)), "season 2");

    h.find(&["Fernhollow.S02E02.1080p.WEB-DL-GRP"]);
    let (listed, _) = h.list(title_id, Some(2)).await;
    assert_eq!(listed["terms"], json!([terms(1)]), "episode 2, found");
}

/// The add dialog lists a show's season before the show is added. A pack of that list is taken
/// once the show is there, picked with the add or after it, also when the request leaves its
/// season out (BEHAVIORS.md 4.8).
#[tokio::test(start_paused = true)]
async fn a_pack_listed_before_the_show_was_added_is_picked() {
    for (case, pack, seasons, with_add, relist) in [
        ("with the add", PACK, json!([2]), true, false),
        ("after it", PACK, json!([2]), false, false),
        ("after it, listed again", PACK, json!([2]), false, true),
        ("its season left out", PACK, json!([1]), false, false),
        (
            "another order's, with the add",
            PACK_S4,
            json!([2]),
            true,
            false,
        ),
        (
            "another order's, after it",
            PACK_S4,
            json!([2]),
            false,
            false,
        ),
    ] {
        let h = Harness::of(fernhollow_with_s4());
        h.find(&[pack]);
        let ids = json!({"tmdb_id": SHOW});
        let input = json!({"kind": "show", "ids": ids, "profile_id": "hd", "season": 2});
        let listed = h.call("title_list_releases", input).await;
        assert_eq!(listed["releases"][0]["pickable"], true, "{case}: {listed}");

        // Nothing for its own search to choose.
        h.find(&[]);
        let mut input = json!({
            "kind": "show", "name": "Fernhollow", "year": 2021, "ids": ids, "profile_id": "hd",
            "scope": {"selection": {"seasons": seasons}, "future": false},
        });
        if with_add {
            input["release_name"] = json!(pack);
        }
        let added = h.call("title_create", input).await;
        h.minutes(now(), 0..=1).await;
        let title_id = &added["title"]["id"];
        if relist {
            h.list(title_id, None).await;
        }
        if !with_add {
            let picked = h.pick(title_id, pack).await;
            let parts = picked["jobs"][0]["part_ids"].as_array().unwrap();
            assert_eq!(parts.len(), 2, "{case}: {picked}");
            h.minutes(now(), 2..=3).await;
        }
        assert_eq!(h.taken(), [pack], "{case}");
    }
}

/// A show removed, or canceled, and asked for again with a pack of two seasons: the pack, listed
/// for the first season, is taken as it is for a show never added. Until it is asked for, its
/// list leaves no episode out by hand (BEHAVIORS.md 1.7, 4.8).
#[tokio::test(start_paused = true)]
async fn a_pack_of_two_seasons_is_picked_for_a_show_asked_for_again() {
    const BOTH: &str = "Fernhollow.S01-S02.1080p.WEB-DL-GRP";
    for (case, ended_by, scope) in [
        ("never added", None, Some(json!([1, 2]))),
        ("removed", Some("title_delete"), Some(json!([1, 2]))),
        (
            "removed, the whole show asked for",
            Some("title_delete"),
            None,
        ),
        ("canceled", Some("title_cancel"), Some(json!([1, 2]))),
    ] {
        let h = Harness::new();
        let ids = json!({"tmdb_id": SHOW});
        if let Some(end) = ended_by {
            let title = h.wanted().await["want"]["title"]["id"].clone();
            let mut input = json!({ "title_id": title });
            if end == "title_delete" {
                input["deletes_files"] = json!(true);
            }
            h.call(end, input).await;
        }
        h.find(&[BOTH]);
        let input = json!({"kind": "show", "ids": ids, "profile_id": "hd", "season": 1});
        let listed = h.call("title_list_releases", input).await;
        let row = &listed["releases"][0];
        if ended_by != Some("title_cancel") {
            assert_eq!(
                row["reason"], "also holds S02E01, which is skipped",
                "{case}"
            );
        }

        h.find(&[]);
        let mut input = json!({
            "kind": "show", "name": "Fernhollow", "year": 2021, "ids": ids, "profile_id": "hd",
            "release_name": BOTH,
        });
        if let Some(seasons) = scope {
            input["scope"] = json!({"selection": {"seasons": seasons}, "future": false});
        }
        let added = h.call("title_create", input).await;
        assert_eq!(added["picked"], true, "{case}: {added:#}");
        h.minutes(now(), 0..=1).await;
        assert_eq!(h.taken(), [BOTH], "{case}");
    }
}

/// A pick by name with no list kept searches the episode its name gives, and takes it. A list
/// for that episode then reads the running Job's Release Running (BEHAVIORS.md 1.24).
#[tokio::test(start_paused = true)]
async fn a_pick_with_no_kept_list_searches_its_episode_and_is_then_listed_running() {
    let h = Harness::new();
    let title_id = h.wanted().await["want"]["title"]["id"].clone();
    h.find(&[E1, E1_OTHER]);
    let picked = h.pick(&title_id, E1).await;
    assert_eq!(h.asked().last(), Some(&(Some(2), Some(1))), "picked");
    assert_eq!(
        picked["jobs"].as_array().unwrap().len(),
        1,
        "picked: {picked}"
    );

    h.run(now()).await;
    let (listed, _) = h.list(&title_id, Some(1)).await;
    assert_eq!(listed["running_release"], E1, "listed: {listed:#}");
    let rows = listed["releases"].as_array().unwrap();
    let row = |name: &str| rows.iter().find(|row| row["name"] == name).unwrap();
    assert_eq!(row(E1)["ruled_out"], "Running", "listed: {listed:#}");
    assert_eq!(row(E1)["pickable"], false, "listed: {listed:#}");
    assert_eq!(row(E1_OTHER)["pickable"], true, "listed: {listed:#}");
}

/// BEHAVIORS.md 1.24: a pick of one episode out of a running season pack, itself a pick or
/// Decide's choice, takes that episode alone, and the pack goes on for the other. A restart
/// judges the shrunk pack no more: its Profile never changed, so it keeps downloading even once
/// a single for its last episode turns up.
#[tokio::test(start_paused = true)]
async fn a_pick_out_of_a_running_pack_leaves_it_the_rest_across_a_restart() {
    for pack_picked in [true, false] {
        let mut h = Harness::new();
        let case = format!("pack picked: {pack_picked}");
        if !pack_picked {
            h.find(&[PACK]);
        }
        let title_id = h.wanted().await["want"]["title"]["id"].clone();
        h.find(&[PACK, E1_OTHER]);
        let start = now();
        if pack_picked {
            h.pick(&title_id, PACK).await;
            h.run(start).await;
        }
        assert_eq!(h.taken(), [PACK], "{case}");
        let (listed, _) = h.list(&title_id, Some(1)).await;
        assert_eq!(listed["running_release"], PACK, "{case}: {listed:#}");

        h.pick(&title_id, E1_OTHER).await;
        h.minutes(start, 1..=3).await;
        assert_eq!(h.taken(), [PACK, E1_OTHER], "{case}: one episode picked");
        assert_eq!(h.client.removed(), [], "{case}: the pack goes on");
        let got = h.call("title_read", json!({"title_id": title_id})).await;
        let jobs: Vec<(&str, usize)> = (got["jobs"].as_array().unwrap().iter())
            .map(|job| {
                let parts = job["part_ids"].as_array().unwrap().len();
                (job["release_name"].as_str().unwrap_or(""), parts)
            })
            .collect();
        for name in [PACK, E1_OTHER] {
            assert!(jobs.contains(&(name, 1)), "{case}: {name}: {jobs:?}");
        }

        h.rig.restart();
        let last = "Fernhollow.S02E02.1080p.WEB-DL-OTHER";
        h.tracker.publish([release_from("tracker", last)]);
        h.minutes(start, 4..=6).await;
        assert_eq!(h.client.removed(), [], "{case}: restarted");
        assert_eq!(h.taken(), [PACK, E1_OTHER], "{case}: restarted");
        let input = json!({"title_id": title_id});
        let refusals = h.call("title_list_refusals", input).await;
        assert_eq!(refusals["refusals"], json!([]), "{case}: {refusals:#}");
    }
}
