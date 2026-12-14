//! `want_list` and `want_get` serve a Want's one word, worked out with what only they know:
//! the Indexers, the Media paths and the held files (#1064).
#![allow(clippy::unwrap_used, reason = "tests")]

mod common;

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::{IndexerId, WantId};
use bowerbird_core::plugin::IndexerProtocol;
use bowerbird_core::{CallContext, Caller, PartState, Registry};
use bowerbird_engine::Indexers;
use bowerbird_rules::Profiles;
use bowerbird_store::want;
use common::World;
use serde_json::{Value, json};

fn profiles() -> Profiles {
    common::profiles(json!({
        "hd": {"levels": [{"resolution": "1080p"}]},
        "up": {"levels": [{"resolution": "1080p"}, {"resolution": "720p"}]},
    }))
}

/// A file below the top Level and a cam want better; a kept file meeting no Level is off
/// profile. None keeps a Want open.
#[tokio::test]
async fn want_get_counts_held_files_a_better_release_would_replace() {
    let world = World::new();
    let registry = world.registry(&profiles());
    let show = world
        .matched_show(
            "Ferrowind",
            2021,
            "up",
            &[(1, 1), (1, 2), (1, 3), (1, 4)],
            None,
        )
        .await;
    set_state(&world, &show.id, PartState::Available).await;
    let title_id = show.title.id.clone();
    world
        .store
        .call(move |c| {
            let parts = want::parts(c, &title_id)?;
            for (part, source, resolution) in [
                (&parts[0], "web_dl", "1080p"),
                (&parts[1], "web_dl", "720p"),
                (&parts[2], "cam", "1080p"),
                (&parts[3], "web_dl", "480p"),
            ] {
                let quality = format!(
                    r#"{{"source":"{source}","resolution":"{resolution}","modifier":null}}"#
                );
                let path = format!("Ferrowind/{}.mkv", part.id);
                common::hold(c, &part.id, "films", &path, 4, &quality)?;
            }
            Ok(())
        })
        .await
        .unwrap();
    let got = call(&registry, "want_get", json!({"want_id": show.id})).await;
    let progress = &got["want"]["progress"];
    assert_eq!(progress["available"], 4, "{got}");
    assert_eq!(progress["wants_better"], 2, "{got}");
    assert_eq!(progress["off_profile"], 1, "{got}");
    assert_eq!(got["want"]["state"], "may_return", "{got}");
}

async fn call(registry: &Registry, name: &str, input: Value) -> Value {
    let caller = Caller::User(bowerbird_core::id::UserId::generate());
    registry
        .call(CallContext { caller }, name, input)
        .await
        .unwrap()
}

/// Each listed Want's name and state.
async fn listed(registry: &Registry, input: Value) -> Vec<(String, String)> {
    let answer = call(registry, "want_list", input).await;
    let items = answer["items"].as_array().unwrap();
    assert_eq!(answer["total"], items.len(), "{answer}");
    items
        .iter()
        .map(|want| {
            let name = want["title"]["name"].as_str().unwrap().to_owned();
            (name, want["state"].as_str().unwrap().to_owned())
        })
        .collect()
}

async fn set_state(world: &World, want_id: &WantId, state: PartState) {
    let want_id = want_id.clone();
    world
        .store
        .call(move |c| {
            let title_id = want::get(c, &want_id)?.title.id;
            for part in want::parts(c, &title_id)? {
                want::set_part_state(c, &part.id, state)?;
            }
            want::fulfil(c, &title_id)?;
            Ok(())
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn want_list_hides_done_and_cancelled_unless_named() {
    let world = World::new();
    let registry = world.registry(&profiles());
    let mut ids = Vec::new();
    for (name, state) in [
        ("Quillon", PartState::Missing),
        ("Brasswick", PartState::Unreleased),
        ("Tollmere", PartState::Missing),
        ("Ostrava Nine", PartState::Missing),
    ] {
        let (want, _) = world.matched_film(name, 2019, "hd", state, None).await;
        ids.push(want.id);
    }
    set_state(&world, &ids[2], PartState::Available).await;
    call(&registry, "want_cancel", json!({"want_id": ids[3]})).await;
    let show = world
        .matched_show("Ferrowind", 2021, "hd", &[(1, 1), (1, 2)], None)
        .await;
    set_state(&world, &show.id, PartState::Available).await;

    let open = [
        ("Quillon", "missing"),
        ("Brasswick", "unreleased"),
        ("Ferrowind", "may_return"),
    ];
    let owned = |pairs: &[(&str, &str)]| -> Vec<(String, String)> {
        let pairs = pairs.iter();
        pairs
            .map(|(a, b)| ((*a).to_owned(), (*b).to_owned()))
            .collect()
    };
    assert_eq!(listed(&registry, json!({})).await, owned(&open));
    let every =
        json!({"states": ["cancelled", "available", "may_return", "unreleased", "missing"]});
    let mut all = open.to_vec();
    all.extend([("Tollmere", "available"), ("Ostrava Nine", "cancelled")]);
    assert_eq!(
        listed(&registry, every).await,
        owned(&all),
        "the order of #1057"
    );
    let only = json!({"states": ["available"]});
    assert_eq!(
        listed(&registry, only).await,
        owned(&[("Tollmere", "available")])
    );
}

/// The Indexers in Config, the one fake taken away once `removed` is set.
fn removable(removed: Arc<AtomicBool>) -> Arc<Indexers> {
    let feed: Arc<dyn IndexerProtocol> = FakeFeed::finding(Vec::new());
    Arc::new(move || {
        let mut all = BTreeMap::new();
        if !removed.load(Ordering::SeqCst) {
            all.insert(IndexerId::new("fake"), Arc::clone(&feed));
        }
        all
    })
}

#[tokio::test]
async fn with_its_only_indexer_removed_a_want_reads_no_indexer_until_nothing_is_to_search() {
    let world = World::new();
    let removed = Arc::new(AtomicBool::new(false));
    let indexers = removable(Arc::clone(&removed));
    let mut registry = Registry::default();
    bowerbird_store::register(
        &mut registry,
        &world.store,
        &world.bus,
        &profiles(),
        world.library_config.config(),
        &bowerbird_library::media_path_storage::unplaceable_of(world.library_config.clone()),
        &bowerbird_engine::indexer_priorities_of(Arc::clone(&indexers)),
        &bowerbird_engine::has_indexer(indexers),
        &bowerbird_engine::judged_of(profiles()),
        bowerbird_auth::NEW_WANT_PROFILES,
        &bowerbird_store::testing::no_profile_change(),
        &bowerbird_store::testing::no_match_at(),
    )
    .unwrap();
    let show = world
        .matched_show("Ferrowind", 2021, "hd", &[(1, 1)], None)
        .await;
    let state = async || {
        let got = call(&registry, "want_get", json!({"want_id": show.id})).await;
        got["want"]["state"].as_str().unwrap().to_owned()
    };
    assert_eq!(state().await, "missing");
    removed.store(true, Ordering::SeqCst);
    assert_eq!(state().await, "no_indexer");
    set_state(&world, &show.id, PartState::Available).await;
    assert_eq!(state().await, "may_return", "nothing to search");
    let title_id = show.title.id.clone();
    world
        .store
        .call(move |c| {
            let part = &want::parts(c, &title_id)?[0];
            let quality = r#"{"source":"web_dl","resolution":"480p","modifier":null}"#;
            common::hold(c, &part.id, "films", "Ferrowind/e1.mkv", 4, quality)?;
            Ok(())
        })
        .await
        .unwrap();
    assert_eq!(
        state().await,
        "may_return",
        "a kept file is not searched for"
    );
}

/// One per Release name, any case, and only those refused for a missing Part.
#[tokio::test]
async fn refusals_counts_names_refused_for_missing_parts() {
    let world = World::new();
    let show = world
        .matched_show("Ferrowind", 2021, "hd", &[(1, 1), (1, 2)], None)
        .await;
    let title_id = show.title.id.clone();
    let refusals = world
        .store
        .call(move |c| {
            let parts = want::parts(c, &title_id)?;
            want::set_part_state(c, &parts[1].id, PartState::Available)?;
            c.execute(
                "INSERT INTO job (id, title_id, body) VALUES ('job_1', ?1, '{}')",
                [&title_id],
            )?;
            for (id, part, name) in [
                ("refusal_1", &parts[0].id, "Ferrowind.S01E01.1080p-GRP"),
                ("refusal_2", &parts[0].id, "ferrowind.s01e01.1080p-grp"),
                ("refusal_3", &parts[1].id, "Ferrowind.S01E02.1080p-GRP"),
            ] {
                let body = json!({ "release_name": name }).to_string();
                c.execute(
                    "INSERT INTO refusal (id, part_id, job_id, body) VALUES (?1, ?2, 'job_1', ?3)",
                    (id, part, body),
                )?;
            }
            let mut wants = [bowerbird_core::WantDetail::from(
                want::of_title(c, &title_id)?.unwrap(),
            )];
            want::with_refusals(c, &mut wants)?;
            Ok(wants[0].refusals)
        })
        .await
        .unwrap();
    assert_eq!(refusals, 1);
}
