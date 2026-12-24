//! A Title no Media path's placement rules take: refused when added, never searched or placed,
//! and one `no_media_path` Warning for films and one for shows until a rule takes them.
//! With both defaults set, it goes to its Kind's default instead.
#![allow(clippy::unwrap_used, reason = "tests")]

use crate::common;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use bowerbird_core::fake::{FakeContainerReader, FakeFeed};
use bowerbird_core::id::{LibraryId, MediaPathId};
use bowerbird_core::plugin::{ClientDownloadId, DownloadFile};
use bowerbird_core::{
    ErrorKind, Event, Kind, Library, PartState, PlacementRule, Registry, Tag, TagOrigin,
};
use bowerbird_core::{Want, WarningKind};
use bowerbird_library::LibraryConfig;
use common::{Rig, World, call, hd, now, profiles, release_from};
use serde_json::{Value, json};
use tokio::sync::watch;

type LibrarySender = watch::Sender<Arc<BTreeMap<LibraryId, Library>>>;

/// One Media path, `films`, whose rules take `kinds`; the sender changes them.
fn world_taking(kinds: &[Kind]) -> (World, LibrarySender) {
    let mut world = World::new();
    let (config, receiver) = watch::channel(taking(&world, kinds));
    world.library_config = LibraryConfig::new(receiver);
    (world, config)
}

fn taking(world: &World, kinds: &[Kind]) -> Arc<BTreeMap<LibraryId, Library>> {
    let mut items = (*common::library(&[("films", world.path("films"))])).clone();
    for library in items.values_mut() {
        library.media_paths[0].placement = kinds.iter().map(|&kind| every(kind)).collect();
    }
    Arc::new(items)
}

fn every(kind: Kind) -> PlacementRule {
    PlacementRule {
        kind,
        tags: Vec::new(),
    }
}

/// [`world_taking`] with a Tracker that finds nothing.
fn rig_taking(kinds: &[Kind]) -> (Rig, Arc<FakeFeed>, LibrarySender) {
    let (world, config) = world_taking(kinds);
    let tracker = FakeFeed::new(false);
    let rig = Rig::with(world, hd(), |plugins| {
        plugins.indexers = common::indexers(vec![("tracker", tracker.clone())]);
    });
    (rig, tracker, config)
}

/// How many `no_media_path` Warnings are open.
async fn warned(world: &World) -> usize {
    world.open_warnings(WarningKind::NoMediaPath).await.len()
}

/// With no Library, then a Library of no Media path, title_create is refused. With one whose
/// rules take only shows, a show is added, and a film only when the Media path is picked.
#[tokio::test(start_paused = true)]
async fn title_create_is_refused_while_no_media_path_takes_the_title() {
    let mut world = World::new();
    let (config, receiver) = watch::channel(Arc::new(BTreeMap::new()));
    world.library_config = LibraryConfig::new(receiver);
    let rig = Rig::with(world, hd(), |_| {});
    let show = json!({"kind": "show", "name": "Severance"});
    for (step, library) in [
        ("no Library", Arc::new(BTreeMap::new())),
        ("no Media path", common::library(&[])),
    ] {
        config.send_replace(library);
        let refused = rig
            .try_call("title_create", show.clone())
            .await
            .unwrap_err();
        assert_eq!(
            (refused.kind, refused.message.as_str()),
            (
                ErrorKind::Conflict,
                "the Library has no Media path: add one in Settings > Storage"
            ),
            "{step}"
        );
    }

    config.send_replace(taking(&rig, &[Kind::Show]));
    rig.call("title_create", show).await;
    let film = json!({"kind": "film", "name": "Dune"});
    let refused = rig.try_call("title_create", film).await.unwrap_err();
    assert_eq!(refused.kind, ErrorKind::Conflict, "a film no rule takes");
    assert_eq!(
        refused.message,
        "no Media path takes this film: add a placement rule in Settings > Storage, or give \
         title_create a media_path_id",
        "a film no rule takes"
    );
    let picked = json!({"kind": "film", "name": "Dune", "media_path_id": "films"});
    rig.call("title_create", picked).await;
}

/// Two films whose rule is removed: nothing is searched and one Warning names both, until the
/// rule is back. A page shows `not_searched` as the Want state, so it names no place,
/// never read-only.
#[tokio::test(start_paused = true)]
async fn a_film_whose_rule_is_removed_is_not_searched_and_warned_once_until_the_rule_is_back() {
    let (rig, tracker, config) = rig_taking(&[Kind::Film, Kind::Show]);
    let missing = PartState::Missing;
    let (want, _) = rig.matched_film("Dune", 2021, "hd", missing, None).await;
    rig.matched_film("Arrival", 2016, "hd", missing, None).await;
    config.send_replace(taking(&rig, &[Kind::Show]));

    let mut events = rig.bus.subscribe();
    rig.pace(now()).await;
    assert_eq!(tracker.searches(), 0, "rule gone: nothing searched");
    let raised = rig.open_warnings(WarningKind::NoMediaPath).await;
    assert_eq!(raised.len(), 1, "one per cause, not per Title: {raised:?}");
    assert_eq!(
        raised[0].message,
        "no Media path takes these films: Dune, Arrival"
    );
    assert!(raised[0].answers.is_empty(), "rule gone");
    let names: Vec<&str> = raised[0].titles.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names, ["Dune", "Arrival"], "rule gone");

    let title = json!({"title_id": want.title.id});
    let searched = rig.call("title_search", title).await;
    assert_eq!(searched["not_searched"], "no_place", "asked: {searched}");
    let got = rig.call("title_read", json!({"want_id": want.id})).await;
    assert_eq!(got["want"]["not_searched"], "no_place", "asked: {got}");
    assert_eq!(got["want"]["state"], "no_place", "asked: {got}");
    assert_eq!(rig.jobs_made().await, 0, "asked: no Job");

    while events.try_recv().is_ok() {}
    rig.engine.pace_at(now()).await;
    assert_eq!(warned(&rig).await, 1, "a second pass raises no second one");
    assert!(events.try_recv().is_err(), "a second pass logs nothing");

    config.send_replace(taking(&rig, &[Kind::Film, Kind::Show]));
    rig.engine.pace_at(now()).await;
    assert_eq!(warned(&rig).await, 0, "rule back");
    let closed = std::iter::from_fn(|| events.try_recv().ok())
        .filter(|logged| {
            matches!(&logged.event, Event::WarningClosed { warning } if warning.kind == WarningKind::NoMediaPath)
        })
        .count();
    assert_eq!(closed, 1, "rule back");
    rig.engine.tick().await.unwrap();
    assert!(tracker.searches() > 0, "rule back: searched");
}

#[tokio::test(start_paused = true)]
async fn a_film_with_files_in_a_media_path_raises_no_warning_whatever_the_rules_say() {
    let (rig, _, config) = rig_taking(&[Kind::Film]);
    let (_, part) = rig
        .matched_film("Dune", 2021, "hd", PartState::Available, None)
        .await;
    let quality = r#"{"resolution": "720p"}"#;
    rig.store
        .call(move |c| common::hold(c, &part, "films", "Dune (2021)/Dune.mkv", 1, quality))
        .await
        .unwrap();
    config.send_replace(taking(&rig, &[]));

    rig.engine.pace_at(now()).await;
    assert_eq!(warned(&rig).await, 0);
}

/// A finished Download for a film whose rule went since.
async fn finished_with_no_media_path() -> (Rig, LibrarySender, Want) {
    let (rig, tracker, config) = rig_taking(&[Kind::Film]);
    tracker.find(vec![release_from(
        "tracker",
        "Dune.2021.1080p.WEB-DL.x264-GRP",
    )]);
    let (want, _) = rig
        .matched_film("Dune", 2021, "hd", PartState::Missing, None)
        .await;
    rig.engine.search(want.id.clone()).await.unwrap();
    rig.engine.tick().await.unwrap();
    assert_eq!(rig.taken().len(), 1, "grabbed");

    config.send_replace(taking(&rig, &[Kind::Show]));
    let path = PathBuf::from("/downloads/Dune.2021.1080p.WEB-DL.x264-GRP.mkv");
    let file = DownloadFile { path, bytes: 1 };
    (rig.client).complete(&ClientDownloadId::new("fake-1"), vec![file]);
    rig.engine.tick().await.unwrap();
    rig.engine.tick().await.unwrap();
    assert!(rig.world.placer.destinations().is_empty(), "nothing placed");
    assert_eq!(rig.jobs_made().await, 1, "still its one Job");
    (rig, config, want)
}

#[tokio::test(start_paused = true)]
async fn a_download_finished_after_its_rule_went_waits_before_place() {
    let (rig, config, _) = finished_with_no_media_path().await;
    config.send_replace(taking(&rig, &[Kind::Film]));
    rig.engine.tick().await.unwrap();
    let placed = rig.world.placer.destinations();
    assert_eq!(placed.len(), 1, "placed once taken");
}

/// BEHAVIORS.md 5.15: it moves nowhere, so it reads why and can be canceled.
#[tokio::test(start_paused = true)]
async fn a_finished_download_no_media_path_takes_reads_no_place_and_can_be_canceled() {
    let (rig, _config, want) = finished_with_no_media_path().await;
    let got = rig.call("title_read", json!({ "want_id": want.id })).await;
    assert_eq!(got["want"]["state"], "no_place");
    let running = rig.call("job_list", json!({ "state": "running" })).await;
    let job_id = &running["items"][0]["id"];
    rig.call("title_cancel_download", json!({ "job_id": job_id }))
        .await;
    rig.engine.tick().await.unwrap();
    assert_eq!(rig.client.removed(), [ClientDownloadId::new("fake-1")]);
}

/// Media paths with their rules, and the two defaults. Each folder is made under the
/// World's temp folder.
fn defaulting(
    world: &World,
    media_paths: &[(&str, &[PlacementRule])],
    films: &str,
    shows: &str,
) -> Arc<BTreeMap<LibraryId, Library>> {
    let paths: Vec<(&str, PathBuf)> = media_paths
        .iter()
        .map(|(id, _)| {
            let path = world.path(id);
            std::fs::create_dir_all(&path).unwrap();
            (*id, path)
        })
        .collect();
    let mut items = (*common::library(&paths)).clone();
    for library in items.values_mut() {
        for (media_path, (_, rules)) in library.media_paths.iter_mut().zip(media_paths) {
            media_path.placement = rules.to_vec();
        }
        library.default_for_films = Some(MediaPathId::new(films));
        library.default_for_shows = Some(MediaPathId::new(shows));
    }
    Arc::new(items)
}

/// The store's and the Library's operations over `world`.
fn library_registry(world: &World) -> Registry {
    let mut registry = world.registry(&profiles(hd()));
    bowerbird_library::register(
        &mut registry,
        &world.store,
        &world.bus,
        &world.library_config,
        &profiles(hd()),
        &bowerbird_library::LibraryScan::new(
            world.store.clone(),
            world.bus.clone(),
            world.library_config.clone(),
            Arc::new(FakeContainerReader),
        ),
        &Default::default(),
        &bowerbird_wants::testing::no_remove_refused(),
        &(Arc::new(|_: &_, _: &_, _: &_| Ok(None)) as bowerbird_library::doctor::FactsOf),
    )
    .unwrap();
    registry
}

/// `(media_path_id, reason, rule)` of title_explain_placement's choice for the Title of a Want.
async fn explained(registry: &Registry, added: &Value) -> (Value, Value, Value) {
    let title_id = &added["title"]["id"];
    let explained = call(
        registry,
        "title_explain_placement",
        json!({"title_id": title_id}),
    )
    .await;
    let choice = &explained["choice"];
    (
        choice["media_path_id"].clone(),
        choice["reason"].clone(),
        choice["rule"].clone(),
    )
}

/// A film and a show no rule takes go to their Kind's default, one Media path as both too.
#[tokio::test(start_paused = true)]
async fn a_title_no_rule_takes_goes_to_its_kinds_default() {
    let anime = PlacementRule {
        kind: Kind::Show,
        tags: vec![Tag::new("anime").unwrap()],
    };
    let shows_and_films = [("shows", &[every(Kind::Show)][..]), ("films", &[])];
    let anime_and_media = [("anime", &[anime][..]), ("media", &[])];
    let default = |id: &str| (json!(id), json!("default"), Value::Null);
    for (media_paths, films, shows, kind) in [
        (&shows_and_films, "films", "shows", "film"),
        (&anime_and_media, "media", "media", "film"),
        (&anime_and_media, "media", "media", "show"),
    ] {
        let mut world = World::new();
        let library = defaulting(&world, media_paths, films, shows);
        world.library_config = LibraryConfig::new(watch::channel(library).1);
        let registry = library_registry(&world);
        let new = json!({"kind": kind, "name": "Paper Lanterns", "tags": ["stand-up"]});
        let added = call(&registry, "title_create", new).await;
        assert_eq!(
            explained(&registry, &added).await,
            default(films),
            "{kind} to {films}"
        );
    }
}

/// A Library written before the defaults places as before and warns. Once both are set, the
/// next pass closes the Warning and searches.
#[tokio::test(start_paused = true)]
async fn once_both_defaults_are_set_a_film_no_rule_takes_is_searched_and_its_warning_closes() {
    let (rig, tracker, config) = rig_taking(&[Kind::Show]);
    rig.matched_film("Paper Lanterns", 2019, "hd", PartState::Missing, None)
        .await;
    rig.pace(now()).await;
    assert_eq!((tracker.searches(), warned(&rig).await), (0, 1), "none");

    let both = defaulting(&rig, &[("films", &[every(Kind::Show)])], "films", "films");
    let mut one = (*both).clone();
    for library in one.values_mut() {
        library.default_for_shows = None;
    }
    config.send_replace(Arc::new(one));
    rig.pace(now()).await;
    assert_eq!((tracker.searches(), warned(&rig).await), (0, 1), "one");

    config.send_replace(both);
    rig.engine.pace_at(now()).await;
    assert_eq!(warned(&rig).await, 0, "both");
    rig.engine.tick().await.unwrap();
    assert!(tracker.searches() > 0, "both: searched");
}

/// Unfinished Onboarding (no Media path, not skipped) has not reached the Media paths: a matched
/// Want raises no `no_media_path` until a Media path ends it.
#[tokio::test(start_paused = true)]
async fn no_media_path_waits_for_onboarding_to_end() {
    let (rig, _, config) = rig_taking(&[Kind::Show]);
    config.send_replace(common::library(&[]));
    rig.matched_film("Dune", 2021, "hd", PartState::Missing, None)
        .await;
    rig.engine.pace_at(now()).await;
    assert_eq!(warned(&rig).await, 0, "Onboarding");

    config.send_replace(taking(&rig, &[Kind::Show]));
    rig.engine.pace_at(now()).await;
    assert_eq!(warned(&rig).await, 1, "ended");
}

/// By rules' Media paths for films, each asking for one Tag, then the default `films`.
fn tagged_columns(world: &World) -> Arc<BTreeMap<LibraryId, Library>> {
    let asking = |tag: &str| PlacementRule {
        kind: Kind::Film,
        tags: vec![Tag::new(tag).unwrap()],
    };
    defaulting(
        world,
        &[
            ("stand-up", &[asking("stand-up")]),
            ("documentaries", &[asking("documentary")]),
            ("films-4k", &[asking("4k")]),
            ("films", &[]),
            ("shows", &[every(Kind::Show)]),
        ],
        "films",
        "shows",
    )
}

/// A held film tagged `tag`, its file in Media path `held_in`; `title_explain_placement`'s answer.
async fn explained_held(held_in: &'static str, tag: &str) -> (World, Value) {
    let mut world = World::new();
    world.library_config = LibraryConfig::new(watch::channel(tagged_columns(&world)).1);
    let registry = library_registry(&world);
    let (want, part) = world
        .matched_film("Paper Lanterns", 2019, "hd", PartState::Available, None)
        .await;
    let title_id = json!(want.title.id);
    let (id, tag) = (want.title.id, Tag::new(tag).unwrap());
    world
        .store
        .call(move |c| {
            bowerbird_wants::tag::set(c, &id, &tag, TagOrigin::Added)?;
            common::hold(c, &part, held_in, "Paper Lanterns (2019)/a.mkv", 40, "{}")
        })
        .await
        .unwrap();
    let title = json!({"title_id": title_id});
    let explained = call(&registry, "title_explain_placement", title).await;
    (world, explained)
}

/// Each step as `(media_path_id, verdict, tags)`.
fn steps(by_rules: &Value) -> Vec<(String, String, Value)> {
    by_rules["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|step| {
            (
                step["media_path_id"].as_str().unwrap().to_owned(),
                step["verdict"].as_str().unwrap().to_owned(),
                step["tags"].clone(),
            )
        })
        .collect()
}

/// A stand-up film is taken by the first card of the films column, and nothing below it
/// is tried; a film with none of the Tags asked for misses every card, and the default takes it.
/// Where the files are is set aside: that is where it already is.
#[tokio::test(start_paused = true)]
async fn explain_traces_a_held_film_down_the_cards_to_the_default() {
    let step = |id: &str, verdict: &str, tags: Value| (id.to_owned(), verdict.to_owned(), tags);
    let first_card = [
        step("stand-up", "takes", json!(["stand-up"])),
        step("documentaries", "not_reached", json!([])),
        step("films-4k", "not_reached", json!([])),
    ];
    let no_card = [
        step("stand-up", "lacks", json!(["stand-up"])),
        step("documentaries", "lacks", json!(["documentary"])),
        step("films-4k", "lacks", json!(["4k"])),
    ];
    for (held_in, tag, cards, default, lands, by) in [
        (
            "documentaries",
            "stand-up",
            first_card,
            "not_reached",
            "stand-up",
            "tag",
        ),
        ("stand-up", "space", no_card, "takes", "films", "default"),
    ] {
        let (world, explained) = explained_held(held_in, tag).await;
        let choice = &explained["choice"];
        assert_eq!(
            (&choice["media_path_id"], &choice["reason"]),
            (&json!(held_in), &json!("already_there")),
            "{tag}"
        );
        let by_rules = &explained["by_rules"];
        assert_eq!(steps(by_rules), cards, "{tag}");
        assert_eq!(
            by_rules["default"],
            json!({"media_path_id": "films", "verdict": default, "tags": []}),
            "{tag}"
        );
        assert_eq!(
            by_rules["lands"],
            json!({"media_path_id": lands, "by": by}),
            "{tag}"
        );
        let folder = world.path(lands).join("Paper Lanterns (2019)");
        assert_eq!(by_rules["folder"], json!(folder), "{tag}");
    }
}
