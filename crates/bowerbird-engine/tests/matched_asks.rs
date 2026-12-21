//! BEHAVIORS.md 1.33 (#2016): asking for more of a matched Title does not match it again.
//! Its poster, genre and Tags stay, and the metadata source is not called. A Title with no
//! match, or an ask naming an episode its stored list lacks, is still matched.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]
#![allow(
    clippy::disallowed_methods,
    reason = "tests lay out their own Library files"
)]

mod common;

use std::sync::Arc;

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::{MediaPathId, TitleId, UserId};
use bowerbird_core::plugin::{MetadataSource, ShowStatus, TitleMetadata};
use bowerbird_core::store::event_log;
use bowerbird_core::{CallContext, Caller, ExternalIds, Kind};
use bowerbird_engine::{Engine, Plugins};
use bowerbird_rules::Profiles;
use bowerbird_wants::want;
use common::{ChangingSource, Uncached, WEEK, World, now};
use serde_json::{Value, json};

const TMDB: u64 = 9_202;

fn profiles() -> Profiles {
    common::profiles(json!({
        "hd": { "levels": [{ "resolution": "1080p" }], "choose_after": "0s" },
    }))
}

/// Ember Bay, season 1 out up to episode `last`, with a poster, a genre and a genre's Tag.
fn ember_bay(poster: &str, genre: &str, last: u32) -> TitleMetadata {
    let aired: Vec<_> = (1..=last)
        .map(|number| (number, format!("2024-01-{:02}", number * 2)))
        .collect();
    let episodes: Vec<_> = (aired.iter())
        .map(|(number, air)| (1, *number, air.as_str()))
        .collect();
    let mut metadata = common::show("Ember Bay", TMDB, ShowStatus::Ended, &episodes);
    metadata.poster = Some(poster.to_owned());
    metadata.facts.genres = vec![genre.to_owned()];
    metadata
}

struct Harness {
    world: World,
    source: Arc<ChangingSource>,
    counted: Arc<Uncached>,
    engine: Engine,
}

impl Harness {
    fn new() -> Self {
        let world = World::new();
        let source = Arc::new(ChangingSource::default());
        let counted = Arc::new(Uncached::new(source.clone()));
        let plugins = Plugins {
            metadata_source: counted.clone(),
            indexers: common::indexers(vec![("tracker", FakeFeed::new(true))]),
            profiles: profiles(),
            ..world.plugins()
        };
        let engine = world.engine(world.settings(), plugins);
        Self {
            world,
            source,
            counted,
            engine,
        }
    }

    fn calls(&self) -> u64 {
        self.counted.requests_sent()
    }

    async fn call(&self, operation: &str, input: Value) -> Value {
        let registry = self.world.registry_with(&profiles(), &self.engine);
        let context = CallContext {
            caller: Caller::User(UserId::generate()),
        };
        registry.call(context, operation, input).await.unwrap()
    }

    /// Ember Bay's first three episodes on disk, found by a scan and matched as the worker
    /// matches it while the source lists up to episode `listed`.
    async fn held_show(&self, listed: u32) -> TitleId {
        self.source.set(ember_bay("/first.jpg", "Drama", listed));
        for number in 1..=3 {
            let relative =
                format!("Ember Bay (2024)/Season 01/Ember.Bay.S01E0{number}.1080p.WEB-DL-GRP.mkv");
            let path = self.world.path("films").join(relative);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, b"video").unwrap();
        }
        let scanned = self.engine.scan_library().await.unwrap().unwrap();
        let films = &scanned.media_paths[&MediaPathId::new("films")];
        assert_eq!(films.adopted, 3, "{scanned:#?}");
        self.engine.match_adopted_at(now()).await.unwrap();
        self.title_id().await
    }

    /// `want_add` for one episode of Ember Bay alone.
    async fn ask_episode(&self, number: u32) -> Value {
        let ask = json!({
            "kind": "show",
            "name": "Ember Bay",
            "year": 2024,
            "ids": { "tmdb_id": TMDB },
            "scope": {
                "selection": { "seasons": [], "parts": [{ "season": 1, "number": number }] },
                "future": false,
            },
            "profile_id": "hd",
        });
        self.call("want_add", ask).await
    }

    /// A few of the worker's rounds, from `start`.
    async fn run(&self, start: i64) {
        for at in (0..3600).step_by(15 * 60) {
            self.engine.pace_at(start + at).await;
            self.engine.tick_at(start + at).await.unwrap();
        }
    }

    async fn title_id(&self) -> TitleId {
        self.world
            .store
            .call(|c| {
                let ids = ExternalIds {
                    tmdb_id: Some(TMDB),
                    ..ExternalIds::default()
                };
                Ok(want::find(c, Kind::Show, "-", None, &ids)?.unwrap().id)
            })
            .await
            .unwrap()
    }

    /// What the source fills on the Title: its poster, genre and Tags.
    async fn filled(&self, title_id: &TitleId) -> Value {
        let input = json!({ "title_id": title_id, "held_or_wanted": true });
        let title = self.call("title_get", input).await;
        let title = &title["title"];
        json!({ "poster": title["poster"], "genre": title["genre"], "tags": title["tags"] })
    }
}

/// Mutation: `ask_in` writing the new Want unmatched: the worker matches it again, calling
/// the source and taking its new poster, genre and Tags.
#[tokio::test(start_paused = true)]
async fn asking_one_more_episode_of_a_matched_show_keeps_its_match() {
    let h = Harness::new();
    let title_id = h.held_show(4).await;
    let before = h.filled(&title_id).await;
    assert_eq!(before["poster"], "/first.jpg", "matched: {before:#}");
    assert_eq!(before["genre"], "Drama", "matched: {before:#}");
    // What a second match would take.
    h.source.set(ember_bay("/second.jpg", "Mystery", 4));
    let calls = h.calls();

    let added = h.ask_episode(4).await;
    h.run(now()).await;

    let want_id = added["id"].as_str().unwrap();
    let got = h.call("want_get", json!({ "want_id": want_id })).await;
    assert_eq!(got["want"]["matched"], true, "{got:#}");
    assert_eq!(got["want"]["progress"]["parts"], 1, "{got:#}");
    assert_eq!(h.filled(&title_id).await, before);
    assert_eq!(h.calls(), calls, "no metadata call for the ask");
}

/// Mutation: `add_in` not fulfilling a new Want that took the Title's match: no
/// `want_fulfilled` until the worker's round.
#[tokio::test(start_paused = true)]
async fn asking_for_a_held_episode_of_a_matched_show_is_done_at_once() {
    let h = Harness::new();
    h.held_show(4).await;

    let added = h.ask_episode(2).await;

    assert_eq!(added["matched"], true, "{added:#}");
    assert_eq!(added["state"], "available", "{added:#}");
    let logged = h.world.store.call(|c| event_log::after(c, None, 1000));
    let names: Vec<_> = (logged.await.unwrap().into_iter())
        .map(|logged| logged.event.name())
        .filter(|name| name.starts_with("want_"))
        .collect();
    assert_eq!(names, ["want_added", "want_fulfilled"]);
}

/// An episode aired since the scan's match is not in the stored list: the worker matches
/// the Want, which lists and searches it. Mutation: `ask_in` without `scope_listed`: the
/// Want reads done with no Part and nothing ever fetches the episode.
#[tokio::test(start_paused = true)]
async fn asking_for_an_episode_the_stored_list_lacks_matches_it() {
    let h = Harness::new();
    let title_id = h.held_show(3).await;
    h.source.set(ember_bay("/first.jpg", "Drama", 5));

    let added = h.ask_episode(5).await;
    assert_eq!(added["matched"], false, "{added:#}");
    h.run(now()).await;

    let want_id = added["id"].as_str().unwrap();
    let got = h.call("want_get", json!({ "want_id": want_id })).await;
    assert_eq!(got["want"]["matched"], true, "{got:#}");
    assert_eq!(got["want"]["state"], "missing", "{got:#}");
    let input = json!({ "title_id": title_id, "held_or_wanted": true });
    let title = h.call("title_get", input).await;
    let fifth = (title["seasons"][0]["parts"].as_array().unwrap().iter())
        .find(|part| part["number"] == 5)
        .unwrap_or_else(|| panic!("E05 listed: {title:#}"));
    assert_eq!(fifth["state"], "missing", "{title:#}");
}

/// Mutation: `ask_in` taking every Title as matched: the Want never matches and the Title
/// keeps the asked name with no poster.
#[tokio::test(start_paused = true)]
async fn asking_for_an_unmatched_show_still_matches_it() {
    let h = Harness::new();
    h.source.set(ember_bay("/first.jpg", "Drama", 4));

    let added = h.ask_episode(4).await;
    assert_eq!(added["matched"], false, "{added:#}");
    h.run(now()).await;

    let want_id = added["id"].as_str().unwrap();
    let got = h.call("want_get", json!({ "want_id": want_id })).await;
    assert_eq!(got["want"]["matched"], true, "{got:#}");
    let filled = h.filled(&h.title_id().await).await;
    assert_eq!(filled["poster"], "/first.jpg", "{filled:#}");
    assert!(h.calls() > 0);
}

/// A Title stored before Titles kept a genre gains one at its next refresh.
/// Mutation: `fill_in` not setting `genre`.
#[tokio::test(start_paused = true)]
async fn a_title_stored_with_no_genre_gains_one_at_its_refresh() {
    let h = Harness::new();
    // Continuing, so the run looks it up (#2245).
    let metadata = TitleMetadata {
        status: Some(ShowStatus::Continuing),
        ..ember_bay("/first.jpg", "Drama", 4)
    };
    h.source.set(metadata.clone());
    let title_id = h.world.wanted_show(&metadata, "hd").await;
    let id = title_id.clone();
    h.world
        .store
        .call(move |c| {
            c.execute(
                "UPDATE title SET body = json_remove(body, '$.genre') WHERE id = ?1",
                [&id],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    assert_eq!(h.filled(&title_id).await["genre"], Value::Null);

    let start = now() + WEEK;
    assert_eq!(
        h.engine.refresh_titles_since(start, false).await.unwrap(),
        1
    );
    h.run(start).await;

    assert_eq!(h.filled(&title_id).await["genre"], "Drama");
}
