//! A repeated `want_add` widens the Title's one Want and changes only what it names (#860,
//! #1061).
#![allow(clippy::unwrap_used, reason = "tests")]

mod common;

use std::sync::Arc;

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::{PartId, WantId};
use bowerbird_core::plugin::{PartMetadata, ReleaseDates, ShowStatus, TitleMetadata};
use bowerbird_core::{CallContext, Caller, ExternalIds, Kind, Registry, date};
use bowerbird_engine::{Engine, Plugins};
use bowerbird_rules::Profiles;
use bowerbird_wants::want;
use common::World;
use serde_json::{Value, json};

fn profiles() -> Profiles {
    common::profiles(json!({
        "hd": {"levels": [{"resolution": "1080p"}]},
        "uhd": {"levels": [{"resolution": "2160p"}, {"resolution": "1080p"}]},
    }))
}

async fn call(registry: &Registry, name: &str, input: Value) -> Value {
    let caller = Caller::User(bowerbird_core::id::UserId::generate());
    registry
        .call(CallContext { caller }, name, input)
        .await
        .unwrap()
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
    let world = World::new();
    let plugins = Plugins {
        profiles: profiles(),
        ..world.plugins()
    };
    let engine = world.engine(world.settings(), plugins);
    let registry = world.registry_with(&profiles(), &engine);
    let dune = json!({"kind": "film", "name": "Dune", "year": 2021});
    let mut first = dune.clone();
    first["profile_id"] = json!("hd");
    let added = call(&registry, "want_add", first).await;
    assert_eq!(added["existed"], false);
    let set = json!({"want_id": added["id"], "profile_id": "uhd"});
    call(&registry, "want_set", set).await;
    let logged = events(&world).await;

    let again = call(&registry, "want_add", dune.clone()).await;
    assert_eq!(again["id"], added["id"]);
    assert_eq!(again["existed"], true);
    assert_eq!(again["change"], Value::Null, "{again}");
    assert_eq!(
        again["title"]["profile_id"], "uhd",
        "want_set's Profile stands"
    );
    assert_eq!(
        events(&world).await,
        logged,
        "nothing changed, nothing logged"
    );

    let mut named = dune;
    named["profile_id"] = json!("hd");
    let changed = call(&registry, "want_add", named).await;
    assert_eq!(changed["title"]["profile_id"], "hd");
    let change = changed["change"].as_str().unwrap();
    assert!(change.starts_with("profile uhd → hd"), "{change}");
    let fresh = &events(&world).await[logged.len()..];
    assert_eq!(
        fresh,
        [("want_changed".to_owned(), Some(change.to_owned()))],
        "logged as want_set logs it"
    );
}

#[tokio::test]
async fn asking_again_keeps_a_shows_scope_unless_it_names_another() {
    let world = World::new();
    let registry = world.registry(&profiles());
    let severance = json!({"kind": "show", "name": "Severance", "year": 2022, "profile_id": "hd"});
    let mut first = severance.clone();
    let seasons = json!({"selection": {"seasons": [1]}, "future": false});
    first["scope"] = seasons.clone();
    let added = call(&registry, "want_add", first).await;
    let logged = events(&world).await;

    let again = call(&registry, "want_add", severance.clone()).await;
    assert_eq!(again["scope"], added["scope"], "{again}");
    assert_eq!(again["change"], Value::Null);
    assert_eq!(events(&world).await, logged);

    let mut every = severance;
    every["scope"] = json!({"selection": "all", "future": true});
    let rescoped = call(&registry, "want_add", every).await;
    assert_eq!(rescoped["scope"]["selection"], "all", "{rescoped}");
    assert_eq!(rescoped["change"], "scope changed");
    let fresh = &events(&world).await[logged.len()..];
    assert_eq!(fresh, [("want_rescoped".to_owned(), None)]);

    let logged = events(&world).await;
    let same = json!({"want_id": added["id"], "scope": {"selection": "all", "future": true}});
    let rescoped = call(&registry, "want_rescope", same).await;
    assert_eq!(
        rescoped["change"],
        Value::Null,
        "the Scope it has: {rescoped}"
    );
    assert_eq!(events(&world).await, logged, "no Event");
}

/// #2428: the Want page's preview reads a plan's `change`; New episodes moves no Part.
#[tokio::test]
async fn a_plan_answers_the_change_saving_would_log() {
    let world = World::new();
    let registry = world.registry(&profiles());
    let scope = json!({"selection": {"seasons": [], "parts": [{"season": 1, "number": 1}]}, "future": true});
    let show = json!({"kind": "show", "name": "Lantern Bay", "year": 2023, "profile_id": "hd", "scope": scope});
    let added = call(&registry, "want_add", show).await;
    let logged = events(&world).await;

    let mut off = scope.clone();
    off["future"] = json!(false);
    let plan = json!({"want_id": added["id"], "scope": off, "plan": true});
    let planned = call(&registry, "want_rescope", plan).await;
    assert_eq!(planned["change"], "scope changed", "{planned}");
    assert_eq!(planned["applied"], false);
    assert_eq!(planned["want"]["scope"]["future"], false);

    let same = json!({"want_id": added["id"], "scope": scope, "plan": true});
    let planned = call(&registry, "want_rescope", same).await;
    assert_eq!(
        planned["change"],
        Value::Null,
        "the Scope it has: {planned}"
    );
    assert_eq!(events(&world).await, logged, "a plan logs nothing");
    let got = call(&registry, "want_get", json!({"want_id": added["id"]})).await;
    assert_eq!(got["want"]["scope"]["future"], true, "a plan saves nothing");
}

#[tokio::test]
async fn a_removed_kind_is_refused() {
    let world = World::new();
    let engine = world.engine(world.settings(), world.plugins());
    let registry = world.registry_with(&profiles(), &engine);
    let caller = Caller::User(bowerbird_core::id::UserId::generate());
    let input = json!({"kind": "anime", "name": "Ember Blade", "profile_id": "hd"});
    let error = registry
        .call(CallContext { caller }, "want_add", input)
        .await
        .unwrap_err();
    assert_eq!(error.kind, bowerbird_core::ErrorKind::InvalidInput);
}

async fn try_call(
    registry: &Registry,
    name: &str,
    input: Value,
) -> Result<Value, bowerbird_core::OperationError> {
    let caller = Caller::User(bowerbird_core::id::UserId::generate());
    registry.call(CallContext { caller }, name, input).await
}

const HARBOUR_LIGHTS: &str = "Harbour Lights";

fn harbour_lights(scope: Value, profile_id: &str) -> Value {
    json!({"kind": "show", "name": HARBOUR_LIGHTS, "year": 2023, "scope": scope,
           "profile_id": profile_id})
}

fn seasons(seasons: &[u32]) -> Value {
    json!({"selection": {"seasons": seasons, "parts": []}, "future": false})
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
        kind: Kind::Show,
        status: Some(ShowStatus::Continuing),
        name: HARBOUR_LIGHTS.into(),
        year: Some(2023),
        ids: ExternalIds {
            tmdb_id: Some(900_001),
            ..ExternalIds::default()
        },
        parts: vec![episode(1), episode(2)],
        poster: None,
        aliases: Vec::new(),
        original_name: None,
        overview: None,
        facts: Default::default(),
        orders: Vec::new(),
        language_names: Vec::new(),
    }
}

/// Over `hd` (1080p) and `uhd` (2160p, then 1080p), with the engine's operations.
fn shows(world: &World) -> (Engine, Registry) {
    let engine = world.engine(
        world.settings(),
        Plugins {
            profiles: profiles(),
            ..world.plugins()
        },
    );
    let registry = world.registry_with(&profiles(), &engine);
    (engine, registry)
}

/// Season 1 asked for at `hd`, matched, and held at 1080p: done, since season 2 is listed.
async fn done_season_1(world: &World, registry: &Registry) -> Value {
    let added = call(registry, "want_add", harbour_lights(seasons(&[1]), "hd")).await;
    let (bus, id) = (
        world.bus.clone(),
        serde_json::from_value::<WantId>(added["id"].clone()).unwrap(),
    );
    let held = world.path("films/Harbour Lights/S01E01.mkv");
    std::fs::create_dir_all(held.parent().unwrap()).unwrap();
    std::fs::write(&held, b"").unwrap();
    world
        .store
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
            let quality = json!({"source": "web_dl", "resolution": "1080p"}).to_string();
            let path = "Harbour Lights/S01E01.mkv";
            common::hold(c, &s01e01, "films", path, 2_000_000_000, &quality)?;
            want::fulfill_all(c, &bus)?;
            Ok(())
        })
        .await
        .unwrap();
    let got = call(registry, "want_get", json!({"want_id": added["id"]})).await;
    assert_eq!(got["want"]["state"], "available", "{got}");
    got["want"].clone()
}

#[tokio::test]
async fn asking_for_another_season_widens_the_done_want_and_reopens_it() {
    let world = World::new();
    let (_engine, registry) = shows(&world);
    let done = done_season_1(&world, &registry).await;

    let widened = call(&registry, "want_add", harbour_lights(seasons(&[2]), "hd")).await;
    assert_eq!(widened["id"], done["id"]);
    assert_eq!(widened["existed"], true);
    assert_eq!(widened["scope"], seasons(&[1, 2]), "{widened}");
    assert_eq!(widened["state"], "missing");
}

/// A show's page: a season switched on calls `want_add` with that season alone and no
/// Profile, switched off `want_rescope` with the rest (#1065).
#[tokio::test(start_paused = true)]
async fn a_season_clicked_on_a_done_shows_page_reopens_it_and_off_closes_it() {
    let world = World::new();
    let (_engine, registry) = shows(&world);
    let done = done_season_1(&world, &registry).await;
    let title = &done["title"];
    let click = json!({"kind": title["kind"], "name": title["name"], "year": title["year"],
                       "ids": title["ids"], "scope": seasons(&[2])});
    let listed = |states: Value| {
        let registry = &registry;
        async move {
            let listed = call(registry, "want_list", json!({"states": states})).await;
            listed["items"]
                .as_array()
                .unwrap()
                .iter()
                .map(|want| want["id"].clone())
                .collect::<Vec<_>>()
        }
    };
    assert_eq!(
        listed(Value::Null).await,
        Vec::<Value>::new(),
        "Done is hidden"
    );
    assert_eq!(listed(json!(["available"])).await, [done["id"].clone()]);

    let on = call(&registry, "want_add", click).await;
    assert_eq!(on["id"], done["id"]);
    assert_eq!(on["state"], "missing");
    assert_eq!(on["title"]["profile_id"], "hd", "its own Profile");
    assert_eq!(listed(Value::Null).await, [done["id"].clone()]);

    let off = json!({"want_id": done["id"], "scope": seasons(&[1])});
    let off = call(&registry, "want_rescope", off).await;
    assert_eq!(off["want"]["id"], done["id"]);
    assert_eq!(off["want"]["state"], "available");
    assert_eq!(listed(Value::Null).await, Vec::<Value>::new());
}

/// #1950.
#[tokio::test]
async fn a_scope_that_asks_for_nothing_is_refused() {
    let world = World::new();
    let (_engine, registry) = shows(&world);
    let done = done_season_1(&world, &registry).await;
    let logged = events(&world).await;

    let added = try_call(&registry, "want_add", harbour_lights(seasons(&[]), "hd")).await;
    let fresh = json!({"kind": "show", "name": "Quiet Harbor", "scope": seasons(&[])});
    let fresh = try_call(&registry, "want_add", fresh).await;
    for plan in [false, true] {
        let nothing = json!({"want_id": done["id"], "scope": seasons(&[]), "plan": plan});
        let rescoped = try_call(&registry, "want_rescope", nothing).await;
        assert_eq!(
            rescoped.unwrap_err().kind,
            bowerbird_core::ErrorKind::InvalidInput,
            "plan {plan}"
        );
    }
    for refused in [added, fresh] {
        assert_eq!(
            refused.unwrap_err().kind,
            bowerbird_core::ErrorKind::InvalidInput
        );
    }
    assert_eq!(events(&world).await, logged, "nothing written");
    let got = call(&registry, "want_get", json!({"want_id": done["id"]})).await;
    assert_eq!(got["want"]["scope"], seasons(&[1]));

    let future = json!({"selection": {"seasons": [], "parts": []}, "future": true});
    let only_new = json!({"want_id": done["id"], "scope": future});
    let only_new = call(&registry, "want_rescope", only_new).await;
    assert_eq!(
        only_new["want"]["scope"]["future"], true,
        "new episodes ask"
    );
}

/// Done does not read the files' quality (#1057); below the new Profile's top, a Feed may
/// still move its files up a Level.
#[tokio::test]
async fn asking_with_another_profile_keeps_a_done_want_done() {
    let world = World::new();
    let (_engine, registry) = shows(&world);
    let done = done_season_1(&world, &registry).await;
    let better = || async {
        let listed = call(&registry, "title_list", json!({"wants_better": true})).await;
        listed["total"].clone()
    };
    assert_eq!(better().await, 0, "1080p is hd's top");

    let mut uhd = harbour_lights(Value::Null, "uhd");
    uhd.as_object_mut().unwrap().remove("scope");
    let changed = call(&registry, "want_add", uhd).await;
    assert_eq!(changed["id"], done["id"]);
    assert_eq!(changed["title"]["profile_id"], "uhd");
    assert_eq!(
        changed["scope"], done["scope"],
        "no scope named, none changed"
    );
    assert_eq!(changed["state"], "available");
    assert_eq!(better().await, 1, "below uhd");
}

#[tokio::test]
async fn asking_after_a_cancel_widens_the_same_want_back() {
    let world = World::new();
    let (_engine, registry) = shows(&world);
    let done = done_season_1(&world, &registry).await;

    let canceled = call(&registry, "want_cancel", json!({"want_id": done["id"]})).await;
    assert_eq!(canceled["state"], "canceled");
    assert_eq!(canceled["scope"], seasons(&[]));
    let listed = call(&registry, "want_list", json!({})).await;
    assert_eq!(listed["total"], 0, "a canceled Want is not listed");

    let again = call(&registry, "want_add", harbour_lights(seasons(&[2]), "hd")).await;
    assert_eq!(again["id"], done["id"]);
    assert_eq!(again["scope"], seasons(&[2]), "as asked");
    assert_eq!(again["state"], "missing");
}

#[tokio::test]
async fn a_canceled_film_asked_again_takes_the_default_scope() {
    let world = World::new();
    let registry = world.registry(&profiles());
    let dune = json!({"kind": "film", "name": "Dune", "year": 2021, "profile_id": "hd"});
    let added = call(&registry, "want_add", dune.clone()).await;
    let canceled = call(&registry, "want_cancel", json!({"want_id": added["id"]})).await;
    assert_eq!(canceled["state"], "canceled", "not Not matched");
    let again = call(&registry, "want_add", dune).await;
    assert_eq!(again["id"], added["id"]);
    assert_eq!(again["scope"]["selection"], "all");
    assert_eq!(again["state"], "not_matched");
}

/// A Want deleted when canceled, before Wants stayed, reads as its last snapshot.
#[tokio::test]
async fn want_get_of_a_deleted_want_answers_its_last_snapshot() {
    let world = World::new();
    let registry = world.registry(&profiles());
    let dune = json!({"kind": "film", "name": "Dune", "year": 2021, "profile_id": "hd"});
    let added = call(&registry, "want_add", dune).await;
    call(&registry, "want_cancel", json!({"want_id": added["id"]})).await;
    let id = serde_json::from_value::<WantId>(added["id"].clone()).unwrap();
    world
        .store
        .call(move |c| {
            c.execute("DELETE FROM want WHERE id = ?1", [&id])?;
            Ok(())
        })
        .await
        .unwrap();

    let got = call(&registry, "want_get", json!({"want_id": added["id"]})).await;
    assert_eq!(got["want"]["id"], added["id"]);
    assert_eq!(got["want"]["title"]["id"], added["title"]["id"]);
    assert_eq!(got["want"]["state"], "canceled");
    assert_eq!(got["seasons"], json!([]));
    let never = try_call(
        &registry,
        "want_get",
        json!({"want_id": WantId::generate()}),
    )
    .await;
    assert_eq!(never.unwrap_err().kind, bowerbird_core::ErrorKind::NotFound);
}

#[tokio::test]
async fn title_set_refuses_a_profile_for_a_title_with_no_want_and_no_file() {
    let world = World::new();
    let (_engine, registry) = shows(&world);
    let title_id = world
        .store
        .call(|c| {
            let heat = want::title_for(c, Kind::Film, "Heat", Some(1995), &ExternalIds::default());
            Ok(heat?.unwrap().0)
        })
        .await
        .unwrap();
    let set = json!({"title_id": title_id, "profile_id": "hd"});
    let refused = try_call(&registry, "title_set", set).await.unwrap_err();
    assert_eq!(refused.kind, bowerbird_core::ErrorKind::Conflict);
    assert!(refused.message.contains("want_add"), "{}", refused.message);
}

#[tokio::test]
async fn asking_again_for_a_removed_title_brings_it_back() {
    let world = World::new();
    let (_engine, registry) = shows(&world);
    let heat = json!({"kind": "film", "name": "Heat", "year": 1995, "profile_id": "hd"});
    let added = call(&registry, "want_add", heat.clone()).await;
    let title_id = added["title"]["id"].clone();
    call(&registry, "title_remove", json!({"title_id": title_id})).await;
    let removed = call(&registry, "title_get", json!({"title_id": title_id})).await;
    assert_eq!(removed["title"]["removed"], true, "{removed}");
    let again = call(&registry, "want_add", heat).await;
    assert_eq!(again["id"], added["id"]);
    let state = again["state"].as_str().unwrap();
    assert!(["missing", "not_matched"].contains(&state), "{again}");
    let got = call(&registry, "title_get", json!({"title_id": title_id})).await;
    assert_eq!(got["title"]["removed"], false, "{got}");
}

/// Harbour Lights with two episodes in each of two seasons, searched by an Indexer that
/// finds nothing, so each search Job ends with nothing taken.
struct Searching {
    indexer: Arc<FakeFeed>,
    engine: Engine,
    registry: Registry,
    want_id: Value,
    title_id: Value,
    _world: World,
}

impl Searching {
    async fn new() -> Self {
        let world = World::new();
        let indexer = FakeFeed::new(false);
        let plugins = Plugins {
            indexers: common::indexers(vec![("tracker", indexer.clone())]),
            profiles: profiles(),
            ..world.plugins()
        };
        let engine = world.engine(world.settings(), plugins);
        let registry = world.registry_with(&profiles(), &engine);
        let episodes = [(1, 1), (1, 2), (2, 1), (2, 2)];
        let want = world
            .matched_show(HARBOUR_LIGHTS, 2023, "hd", &episodes, Some(45))
            .await;
        Self {
            indexer,
            engine,
            registry,
            want_id: json!(want.id),
            title_id: json!(want.title.id),
            _world: world,
        }
    }

    /// The worker at `now`, then a minute later, so every Job it started ends.
    async fn run(&self, now: i64) {
        for at in [now, now + 60] {
            self.engine.pace_at(at).await;
            self.engine.tick_at(at).await.unwrap();
        }
    }

    async fn call(&self, name: &str, input: Value) -> Value {
        call(&self.registry, name, input).await
    }
}

const HOUR: i64 = 3600;

/// #1232: asked again an hour after a cancel, a season searched before is searched at once,
/// not when the backlog search comes back to it a day later.
#[tokio::test(start_paused = true)]
async fn a_canceled_want_asked_again_is_searched_at_once() {
    let s = Searching::new().await;
    let start = common::now();
    s.run(start).await;
    assert_eq!(s.indexer.searches(), 2, "a search per season");
    s.call("want_cancel", json!({"want_id": s.want_id})).await;
    s.run(start + HOUR).await;
    assert_eq!(s.indexer.searches(), 2, "nothing for a canceled Want");

    s.call("want_add", harbour_lights(seasons(&[1]), "hd"))
        .await;
    s.run(start + HOUR + 1).await;
    assert_eq!(s.indexer.searches(), 3, "season 1, at once");
    s.run(start + 2 * HOUR).await;
    assert_eq!(
        s.indexer.searches(),
        3,
        "once, then the backlog search's pace"
    );
}

/// #1863: a canceled Want offers the Scope it had, and setting it asks for that again.
/// Only Cancel empties a Scope (#1950).
#[tokio::test(start_paused = true)]
async fn ask_again_offers_the_scope_a_canceled_want_had() {
    let s = Searching::new().await;
    let get = || s.call("want_get", json!({"want_id": s.want_id}));
    let season_one = seasons(&[1]);
    s.call(
        "want_rescope",
        json!({"want_id": s.want_id, "scope": season_one}),
    )
    .await;
    assert_eq!(get().await["want"].get("ask_again"), None, "open");

    s.call("want_cancel", json!({"want_id": s.want_id})).await;
    let canceled = get().await;
    assert_eq!(canceled["want"]["state"], "canceled");
    let asked = canceled["want"]["ask_again"].clone();
    assert_eq!(asked["selection"], season_one["selection"], "{canceled}");

    s.call(
        "want_rescope",
        json!({"want_id": s.want_id, "scope": asked}),
    )
    .await;
    let back = get().await;
    assert_eq!(back["want"]["state"], "missing", "{back}");
    assert_eq!(back["want"]["progress"]["parts"], 2, "season 1 alone");

    s.call("want_cancel", json!({"want_id": s.want_id})).await;
    let again = get().await;
    assert_eq!(again["want"]["ask_again"], asked, "{again}");
}

/// #1902: a search asked of a canceled Want starts nothing and says so, and its last search
/// still reads.
#[tokio::test(start_paused = true)]
async fn a_canceled_want_says_why_it_is_not_searched() {
    let s = Searching::new().await;
    s.run(common::now()).await;
    s.call("want_cancel", json!({"want_id": s.want_id})).await;
    let searches = s.indexer.searches();

    for plan in [false, true] {
        let asked = json!({"want_id": s.want_id, "plan": plan});
        let answer = s.call("want_search", asked).await;
        assert_eq!(answer["not_searched"], "canceled", "{answer}");
        assert_eq!(answer["jobs"], json!([]));
    }
    s.run(common::now() + HOUR).await;
    assert_eq!(s.indexer.searches(), searches, "nothing searched");

    let got = s.call("want_get", json!({"want_id": s.want_id})).await;
    assert!(got["want"]["searched_at"].is_string(), "{got}");
}

/// #1232: the same for a removed Title asked for again.
#[tokio::test(start_paused = true)]
async fn a_removed_title_asked_again_is_searched_at_once() {
    let s = Searching::new().await;
    let start = common::now();
    s.run(start).await;
    assert_eq!(s.indexer.searches(), 2);
    s.call("title_remove", json!({"title_id": s.title_id}))
        .await;

    s.call("want_add", harbour_lights(seasons(&[1, 2]), "hd"))
        .await;
    s.run(start + HOUR).await;
    assert_eq!(s.indexer.searches(), 4, "both seasons, at once");
}

/// A season added to an open Want is searched at once; the season it had waits for the
/// backlog search.
#[tokio::test(start_paused = true)]
async fn a_season_added_to_a_want_is_searched_at_once_and_the_rest_waits() {
    let s = Searching::new().await;
    let start = common::now();
    let first = json!({"want_id": s.want_id, "scope": seasons(&[1])});
    s.call("want_rescope", first).await;
    s.run(start).await;
    assert_eq!(s.indexer.searches(), 1, "season 1");

    s.call("want_add", harbour_lights(seasons(&[2]), "hd"))
        .await;
    s.run(start + HOUR).await;
    let queries = s.indexer.queries();
    assert_eq!(queries.len(), 2, "season 2 alone: {queries:#?}");
    assert_eq!(queries[1].season, Some(2), "{queries:#?}");
}
