//! A repeated `want_add` changes only what it names (#860).
#![allow(clippy::unwrap_used, reason = "tests")]

mod common;

use bowerbird_core::{CallContext, Caller, Registry};
use bowerbird_engine::Plugins;
use bowerbird_rules::Profiles;
use common::World;
use serde_json::{Value, json};

fn profiles() -> Profiles {
    common::profiles(json!({
        "hd": {"levels": [{"resolution": "1080p"}]},
        "uhd": {"levels": [{"resolution": "2160p"}]},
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
