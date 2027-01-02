//! A repeated `title_create` widens the Title's one Want and changes only what it names.
#![allow(clippy::unwrap_used, reason = "tests")]

use crate::common;

use std::ops::Deref;
use std::sync::Arc;

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::{PartId, WantId};
use bowerbird_core::plugin::{PartMetadata, ReleaseDates, ShowStatus, TitleMetadata};
use bowerbird_core::{ErrorKind, ExternalIds, Kind, date};
use bowerbird_wants::want;
use common::{Rig, World, levels};
use serde_json::{Value, json};

/// `hd` (1080p) and `uhd` (2160p, then 1080p).
fn profiles() -> Value {
    json!({ "hd": levels(&["1080p"]), "uhd": levels(&["2160p", "1080p"]) })
}

/// An Engine with no Tracker.
fn idle() -> Rig {
    Rig::with(World::new(), profiles(), |_| {})
}

async fn events(world: &World) -> Vec<(String, Option<String>)> {
    world
        .store
        .call(|c| {
            let mut statement = c.prepare(
                "SELECT name, json_extract(payload, '$.change') FROM event ORDER BY seq",
            )?;
            let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        })
        .await
        .unwrap()
}

#[tokio::test]
async fn asking_again_keeps_the_profile_unless_it_names_another() {
    let rig = idle();
    let dune = json!({"kind": "film", "name": "Dune", "year": 2021});
    let mut first = dune.clone();
    first["profile_id"] = json!("hd");
    let added = rig.call("title_create", first).await;
    assert_eq!(added["existed"], false);
    let set = json!({"title_id": added["title"]["id"], "profile_id": "uhd"});
    rig.call("title_set_profile", set).await;
    let logged = events(&rig).await;

    let again = rig.call("title_create", dune.clone()).await;
    assert_eq!(again["id"], added["id"]);
    assert_eq!(again["existed"], true);
    assert_eq!(again["change"], Value::Null, "{again}");
    assert_eq!(
        again["title"]["profile_id"], "uhd",
        "title_set_profile's profile stands"
    );
    assert_eq!(events(&rig).await, logged, "nothing changed or logged");

    let mut named = dune;
    named["profile_id"] = json!("hd");
    let changed = rig.call("title_create", named).await;
    assert_eq!(changed["title"]["profile_id"], "hd");
    let change = changed["change"].as_str().unwrap();
    assert!(change.starts_with("profile uhd → hd"), "{change}");
    let fresh = &events(&rig).await[logged.len()..];
    assert_eq!(
        fresh,
        [("title.profile_updated".to_owned(), Some(change.to_owned()))],
        "logged as title_set_profile logs it"
    );
}

/// Asked again with no Scope a show keeps the one it has; with another it takes that. A plan
/// answers the change saving would log and saves nothing: the Want page's preview reads it, and
/// New episodes moves no Part.
#[tokio::test]
async fn asking_again_keeps_a_shows_scope_unless_it_names_another() {
    let rig = idle();
    let severance = json!({"kind": "show", "name": "Severance", "year": 2022, "profile_id": "hd"});
    let mut first = severance.clone();
    first["scope"] = seasons(&[1]);
    let added = rig.call("title_create", first).await;
    let logged = events(&rig).await;

    let again = rig.call("title_create", severance.clone()).await;
    assert_eq!(again["scope"], added["scope"], "no scope named: {again}");
    assert_eq!(again["change"], Value::Null, "no scope named");
    assert_eq!(events(&rig).await, logged, "no scope named");

    let scope = json!({"selection": "all", "future": true});
    let mut every = severance;
    every["scope"] = scope.clone();
    let rescoped = rig.call("title_create", every).await;
    assert_eq!(rescoped["scope"]["selection"], "all", "another: {rescoped}");
    assert_eq!(rescoped["change"], "scope changed", "another");
    let fresh = &events(&rig).await[logged.len()..];
    assert_eq!(fresh, [("title.scope_updated".to_owned(), None)], "another");

    let logged = events(&rig).await;
    let title_id = &added["title"]["id"];
    let plan = json!({"title_id": title_id, "new_episodes": false, "plan": true});
    let planned = rig.call("title_update", plan).await;
    assert_eq!(planned["new_episodes"], false, "planned: {planned}");
    assert_eq!(planned["applied"], false, "planned");
    let got = rig
        .call("title_read", json!({"want_id": added["id"]}))
        .await;
    assert_eq!(got["want"]["scope"]["future"], true, "a plan saves nothing");

    for plan in [true, false] {
        let same = json!({"title_id": title_id, "new_episodes": true, "plan": plan});
        let same = rig.call("title_update", same).await;
        assert_eq!(same["change"], Value::Null, "the scope it has: {same}");
    }
    assert_eq!(events(&rig).await, logged, "neither logs");
}

const HARBOUR_LIGHTS: &str = "Harbour Lights";

fn harbour_lights(scope: Value, profile_id: &str) -> Value {
    json!({"kind": "show", "name": HARBOUR_LIGHTS, "year": 2023, "scope": scope,
           "profile_id": profile_id})
}

fn seasons(seasons: &[u32]) -> Value {
    json!({"selection": {"seasons": seasons}, "future": false})
}

/// A running show with two aired seasons of one episode each.
fn listed() -> TitleMetadata {
    let episode = |season| PartMetadata {
        season: Some(season),
        number: Some(1),
        release_dates: ReleaseDates {
            air: Some("2024-03-01".into()),
            ..ReleaseDates::default()
        },
        ..PartMetadata::default()
    };
    TitleMetadata {
        status: Some(ShowStatus::Continuing),
        ids: ExternalIds {
            tmdb_id: Some(900_001),
            ..ExternalIds::default()
        },
        parts: vec![episode(1), episode(2)],
        ..TitleMetadata::new(Kind::Show, HARBOUR_LIGHTS, Some(2023))
    }
}

/// Season 1 asked for at `hd`, matched, and held at 1080p: done, since season 2 is listed.
async fn done_season_1(rig: &Rig) -> Value {
    let added = rig
        .call("title_create", harbour_lights(seasons(&[1]), "hd"))
        .await;
    let (bus, id) = (
        rig.bus.clone(),
        serde_json::from_value::<WantId>(added["id"].clone()).unwrap(),
    );
    let held = rig.path("films/Harbour Lights/S01E01.mkv");
    std::fs::create_dir_all(held.parent().unwrap()).unwrap();
    std::fs::write(&held, b"").unwrap();
    rig.store
        .call(move |c| {
            let want = want::match_title(
                c,
                &bus,
                &id,
                &listed(),
                None,
                &date::today(),
                bowerbird_core::date::now_seconds(),
                &want::adopts_nothing(),
                None,
            )?;
            let s01e01: PartId = want::parts(c, &want.title.id)?[0].id.clone();
            want::set_part_state(c, &s01e01, bowerbird_core::PartState::Available)?;
            let quality = json!({"source": "web_dl", "resolution": "1080p", "three_d": false, "interlaced": false}).to_string();
            let path = "Harbour Lights/S01E01.mkv";
            common::hold(c, &s01e01, "films", path, 2_000_000_000, &quality)?;
            want::fulfill_all(c, &bus)?;
            Ok(())
        })
        .await
        .unwrap();
    let got = rig
        .call("title_read", json!({"want_id": added["id"]}))
        .await;
    assert_eq!(got["want"]["state"], "available", "{got}");
    got["want"].clone()
}

/// The ids `title_list_wanted` serves for `states`.
async fn wants_listed(rig: &Rig, states: Value) -> Vec<Value> {
    let listed = rig
        .call("title_list_wanted", json!({ "states": states }))
        .await;
    let items = listed["items"].as_array().unwrap().iter();
    items.map(|want| want["id"].clone()).collect()
}

/// One Want through it all. On a show's page a season switched on calls `title_create` with that
/// season alone and no Profile, switched off `title_update` with that season. Asked for by
/// name, the season widens the done Want; asked after a cancel, it is all the Want asks for.
#[tokio::test(start_paused = true)]
async fn asking_for_another_season_reopens_a_done_want_and_a_canceled_one() {
    let rig = idle();
    let done = done_season_1(&rig).await;
    let title = &done["title"];
    let click = json!({"kind": title["kind"], "name": title["name"], "year": title["year"],
                       "ids": title["ids"], "scope": seasons(&[2])});
    let none = Vec::<Value>::new();
    assert_eq!(
        wants_listed(&rig, Value::Null).await,
        none,
        "Done is hidden"
    );
    let available = wants_listed(&rig, json!(["available"])).await;
    assert_eq!(available, [done["id"].clone()], "Done, asked for");

    let on = rig.call("title_create", click).await;
    assert_eq!(on["id"], done["id"], "clicked on");
    assert_eq!(on["state"], "missing", "clicked on");
    assert_eq!(on["title"]["profile_id"], "hd", "its own profile");
    let open = wants_listed(&rig, Value::Null).await;
    assert_eq!(open, [done["id"].clone()], "clicked on");

    let off = json!({"title_id": done["title"]["id"], "seasons_unwanted": [2]});
    rig.call("title_update", off).await;
    let off = rig.call("title_read", json!({"want_id": done["id"]})).await;
    assert_eq!(off["want"]["state"], "available", "clicked off");
    assert_eq!(wants_listed(&rig, Value::Null).await, none, "clicked off");

    let season_2 = harbour_lights(seasons(&[2]), "hd");
    let widened = rig.call("title_create", season_2.clone()).await;
    assert_eq!(widened["id"], done["id"], "asked by name");
    assert_eq!(widened["existed"], true, "asked by name");
    assert_eq!(widened["scope"], seasons(&[1, 2]), "{widened}");
    assert_eq!(widened["state"], "missing", "asked by name");

    let cancel = json!({"title_id": done["title"]["id"]});
    let canceled = rig.call("title_cancel", cancel.clone()).await;
    assert_eq!(canceled["state"], "canceled");
    assert_eq!(canceled["change"], "canceled");
    let repeated = rig.call("title_cancel", cancel).await;
    assert_eq!(repeated["change"], Value::Null, "canceled already");
    assert_eq!(canceled["scope"], seasons(&[]), "canceled");
    assert_eq!(wants_listed(&rig, Value::Null).await, none, "canceled");

    let again = rig.call("title_create", season_2).await;
    assert_eq!(again["id"], done["id"], "asked after a cancel");
    assert_eq!(again["scope"], seasons(&[2]), "asked after a cancel");
    assert_eq!(again["state"], "missing", "asked after a cancel");
}

/// A Scope that asks for nothing, and a Kind Bowerbird no longer has, are refused and
/// write nothing. New episodes alone ask for something.
#[tokio::test]
async fn an_ask_for_nothing_or_of_a_removed_kind_is_refused() {
    let rig = idle();
    let done = done_season_1(&rig).await;
    let logged = events(&rig).await;

    for (operation, input) in [
        ("title_create", harbour_lights(seasons(&[]), "hd")),
        (
            "title_create",
            json!({"kind": "show", "name": "Quiet Harbor", "scope": seasons(&[])}),
        ),
        (
            "title_create",
            json!({"kind": "anime", "name": "Ember Blade", "profile_id": "hd"}),
        ),
    ] {
        let refused = rig.try_call(operation, input.clone()).await.unwrap_err();
        assert_eq!(refused.kind, ErrorKind::InvalidInput, "{operation} {input}");
    }
    assert_eq!(events(&rig).await, logged, "nothing written");
    let got = rig.call("title_read", json!({"want_id": done["id"]})).await;
    assert_eq!(got["want"]["scope"], seasons(&[1]));

    let only_new = json!({"title_id": done["title"]["id"], "seasons_unwanted": [1],
                          "new_episodes": true});
    rig.call("title_update", only_new).await;
    let got = rig.call("title_read", json!({"want_id": done["id"]})).await;
    let future = json!({"selection": {"seasons": []}, "future": true});
    assert_eq!(got["want"]["scope"], future, "new episodes ask");
}

/// Done does not read the files' quality; below the new Profile's top, a Feed may
/// still move its files up a Level.
#[tokio::test]
async fn asking_with_another_profile_keeps_a_done_want_done() {
    let rig = idle();
    let done = done_season_1(&rig).await;
    let better = || async {
        let listed = rig.call("title_list", json!({"wants_better": true})).await;
        listed["total"].clone()
    };
    assert_eq!(better().await, 0, "1080p is hd's top");

    let mut uhd = harbour_lights(Value::Null, "uhd");
    uhd.as_object_mut().unwrap().remove("scope");
    let changed = rig.call("title_create", uhd).await;
    assert_eq!(changed["id"], done["id"]);
    assert_eq!(changed["title"]["profile_id"], "uhd");
    assert_eq!(
        changed["scope"], done["scope"],
        "no scope named, none changed"
    );
    assert_eq!(changed["state"], "available");
    assert_eq!(better().await, 1, "below uhd");
}

/// A canceled film asked for again with a show's Scope: nothing else the call names is written,
/// whether the film is in the Library or removed.
#[tokio::test]
async fn a_refused_ask_again_changes_nothing() {
    let rig = idle();
    let dune = json!({"kind": "film", "name": "Dune", "year": 2021, "profile_id": "hd"});
    let added = rig.call("title_create", dune.clone()).await;
    let title = json!({"title_id": added["title"]["id"]});
    let mut asked = dune;
    asked["scope"] = seasons(&[3]);
    asked["profile_id"] = json!("uhd");
    asked["tags"] = json!(["kids"]);
    for (case, stop) in [("canceled", "title_cancel"), ("removed", "title_delete")] {
        let mut ends = title.clone();
        if stop == "title_delete" {
            ends["deletes_files"] = json!(true);
        }
        rig.call(stop, ends).await;
        let before = rig.call("title_read", title.clone()).await;
        let logged = events(&rig).await;
        let refused = rig.try_call("title_create", asked.clone()).await;
        assert_eq!(refused.unwrap_err().kind, ErrorKind::Conflict, "{case}");
        let after = rig.call("title_read", title.clone()).await;
        assert_eq!(after, before, "{case}");
        assert_eq!(events(&rig).await, logged, "{case}");
    }
}

/// A removed show asked for again on another Profile, one season held and one missing: the held
/// one is searched under that Profile too, which with no Tracker reads `not searched`.
#[tokio::test]
async fn a_removed_show_back_on_another_profile_is_searched_whole() {
    let rig = idle();
    let done = done_season_1(&rig).await;
    let removal = json!({"title_id": done["title"]["id"], "deletes_files": true});
    rig.call("title_delete", removal).await;

    let asked = harbour_lights(seasons(&[1, 2]), "uhd");
    let back = rig.call("title_create", asked).await;
    assert_eq!(back["title"]["profile_id"], "uhd", "{back}");
    let change = back["change"].as_str().unwrap();
    assert!(change.contains("profile hd → uhd"), "{change}");
    assert!(change.contains("not searched"), "{change}");
}

/// A film's one Want, canceled and asked again with the default Scope; its Title removed and
/// brought back by asking. The id of a Want deleted when canceled, before Wants stayed, still finds
/// its Title.
#[tokio::test]
async fn a_canceled_or_removed_film_asked_again_comes_back_on_its_want() {
    let rig = idle();
    let dune = json!({"kind": "film", "name": "Dune", "year": 2021, "profile_id": "hd"});
    let added = rig.call("title_create", dune.clone()).await;
    let want = json!({"title_id": added["title"]["id"]});
    let canceled = rig.call("title_cancel", want.clone()).await;
    assert_eq!(canceled["state"], "canceled", "not Not matched");
    let again = rig.call("title_create", dune.clone()).await;
    assert_eq!(again["id"], added["id"], "after a cancel");
    assert_eq!(again["scope"]["selection"], "all", "after a cancel");
    assert_eq!(again["state"], "not_matched", "after a cancel");

    let title = json!({"title_id": added["title"]["id"]});
    let removal = json!({"title_id": added["title"]["id"], "deletes_files": true});
    rig.call("title_delete", removal).await;
    let removed = rig.call("title_read", title.clone()).await;
    assert_eq!(removed["title"]["removed"], true, "{removed}");
    let again = rig.call("title_create", dune).await;
    assert_eq!(again["id"], added["id"], "after a removal");
    let state = again["state"].as_str().unwrap();
    assert!(["missing", "not_matched"].contains(&state), "{again}");
    let got = rig.call("title_read", title).await;
    assert_eq!(got["title"]["removed"], false, "after a removal: {got}");

    rig.call("title_cancel", want.clone()).await;
    let id = serde_json::from_value::<WantId>(added["id"].clone()).unwrap();
    rig.store
        .call(move |c| Ok(c.execute("DELETE FROM want WHERE id = ?1", [&id])?))
        .await
        .unwrap();
    let got = rig
        .call("title_read", json!({"want_id": added["id"]}))
        .await;
    assert_eq!(got["title"]["id"], added["title"]["id"], "deleted");
    assert_eq!(got["want"], Value::Null, "deleted");
    let never = json!({"want_id": WantId::generate()});
    let never = rig.try_call("title_read", never).await.unwrap_err();
    assert_eq!(never.kind, ErrorKind::NotFound, "never one");
}

#[tokio::test]
async fn title_set_profile_refuses_a_profile_for_a_title_with_no_want_and_no_file() {
    let rig = idle();
    let title_id = rig
        .store
        .call(|c| {
            let heat = want::title_for(c, Kind::Film, "Heat", Some(1995), &ExternalIds::default());
            Ok(heat?.unwrap().0)
        })
        .await
        .unwrap();
    let set = json!({"title_id": title_id, "profile_id": "hd"});
    let refused = rig.try_call("title_set_profile", set).await.unwrap_err();
    assert_eq!(refused.kind, ErrorKind::Conflict);
    assert!(
        refused.message.contains("title_create"),
        "{}",
        refused.message
    );
}

/// Harbour Lights with two episodes in each of two seasons, searched by an Indexer that
/// finds nothing, so each search Job ends with nothing taken.
struct Searching {
    rig: Rig,
    indexer: Arc<FakeFeed>,
    want_id: Value,
    title_id: Value,
}

impl Deref for Searching {
    type Target = Rig;

    fn deref(&self) -> &Rig {
        &self.rig
    }
}

impl Searching {
    async fn new() -> Self {
        let indexer = FakeFeed::new(false);
        let rig = Rig::new(profiles(), &indexer);
        let episodes = [(1, 1), (1, 2), (2, 1), (2, 2)];
        let want = rig
            .matched_show(HARBOUR_LIGHTS, 2023, "hd", &episodes, Some(45))
            .await;
        Self {
            rig,
            indexer,
            want_id: json!(want.id),
            title_id: json!(want.title.id),
        }
    }

    /// The worker at `now`, then a minute later, so every Job it started ends.
    async fn run(&self, now: i64) {
        self.pace(now).await;
        self.pace(now + 60).await;
    }
}

const HOUR: i64 = 3600;

/// What a person newly asks for is searched at once, and only once; what was asked before waits
/// for a Feed. So for a season added to an open Want, a canceled
/// Want asked again and a removed Title asked again, both searched before. A search
/// asked of a canceled Want starts nothing and says so, and its last search still reads.
#[tokio::test(start_paused = true)]
async fn a_season_asked_for_is_searched_at_once_and_the_rest_waits() {
    let s = Searching::new().await;
    let start = common::now();
    let first = json!({"title_id": s.title_id, "seasons_unwanted": [2], "new_episodes": false});
    s.call("title_update", first).await;
    s.run(start).await;
    assert_eq!(s.indexer.searches(), 1, "season 1");

    s.call("title_create", harbour_lights(seasons(&[2]), "hd"))
        .await;
    s.run(start + HOUR).await;
    let queries = s.indexer.queries();
    assert_eq!(queries.len(), 2, "season 2 alone: {queries:#?}");
    assert_eq!(queries[1].season, Some(2), "{queries:#?}");

    s.call("title_cancel", json!({"title_id": s.title_id}))
        .await;
    for plan in [false, true] {
        let asked = json!({"title_id": s.title_id, "plan": plan});
        let answer = s.call("title_search", asked).await;
        assert_eq!(answer["not_searched"], "canceled", "{answer}");
        assert_eq!(answer["jobs"], json!([]), "canceled");
    }
    s.run(start + 2 * HOUR).await;
    assert_eq!(s.indexer.searches(), 2, "nothing for a canceled want");
    let got = s.call("title_read", json!({"want_id": s.want_id})).await;
    assert!(got["want"]["searched_at"].is_string(), "canceled: {got}");

    s.call("title_create", harbour_lights(seasons(&[1]), "hd"))
        .await;
    s.run(start + 2 * HOUR + 61).await;
    assert_eq!(s.indexer.searches(), 3, "asked after a cancel: season 1");
    s.run(start + 3 * HOUR).await;
    assert_eq!(s.indexer.searches(), 3, "asked after a cancel: once");

    s.call(
        "title_delete",
        json!({"title_id": s.title_id, "deletes_files": true}),
    )
    .await;
    s.call("title_create", harbour_lights(seasons(&[1, 2]), "hd"))
        .await;
    s.run(start + 4 * HOUR).await;
    assert_eq!(s.indexer.searches(), 5, "asked after a removal: both");
}

/// A canceled Want offers the Scope it had, and `title_create` with it asks for that again.
/// Only Cancel empties a Scope.
#[tokio::test(start_paused = true)]
async fn ask_again_offers_the_scope_a_canceled_want_had() {
    let s = Searching::new().await;
    let get = || s.call("title_read", json!({"want_id": s.want_id}));
    let season_one = seasons(&[1]);
    let narrowed = json!({"title_id": s.title_id, "seasons_unwanted": [2], "new_episodes": false});
    s.call("title_update", narrowed).await;
    assert_eq!(get().await["want"].get("ask_again"), None, "open");

    s.call("title_cancel", json!({"title_id": s.title_id}))
        .await;
    let canceled = get().await;
    assert_eq!(canceled["want"]["state"], "canceled");
    let asked = canceled["want"]["ask_again"].clone();
    assert_eq!(asked["selection"], season_one["selection"], "{canceled}");

    let mut again = harbour_lights(asked.clone(), "hd");
    again.as_object_mut().unwrap().remove("profile_id");
    s.call("title_create", again).await;
    let back = get().await;
    assert_eq!(back["want"]["state"], "missing", "{back}");
    assert_eq!(back["want"]["progress"]["parts"], 2, "season 1 alone");

    s.call("title_cancel", json!({"title_id": s.title_id}))
        .await;
    let again = get().await;
    assert_eq!(again["want"]["ask_again"], asked, "{again}");
}
