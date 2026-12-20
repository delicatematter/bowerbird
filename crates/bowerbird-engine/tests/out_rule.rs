//! BEHAVIORS.md 6.6: one rule says whether a Part is out (#1577). `title_lookup`,
//! `release_list` and `title_get` answer the same for a stored Part, an undated one, one
//! airing today and a special.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

mod common;

use std::sync::Arc;

use bowerbird_core::fake::{FakeFeed, FakeMetadataSource};
use bowerbird_core::id::{TitleId, UserId};
use bowerbird_core::plugin::{PartMetadata, ReleaseDates, TitleMetadata};
use bowerbird_core::{CallContext, Caller, ExternalIds, Kind, PartState, Registry, date};
use bowerbird_engine::Plugins;
use bowerbird_library::media_path_storage;
use bowerbird_rules::Profiles;
use bowerbird_wants::want;
use common::World;
use serde_json::{Value, json};

const SHOW: u64 = 710_001;

fn profiles() -> Profiles {
    common::profiles(json!({"hd": {"levels": [{ "resolution": "1080p" }]}}))
}

/// Marrowby, in source order: S01E01 aired long ago, S01E02 undated, S01E03 airs
/// today, and the special S00E01 undated.
fn marrowby() -> TitleMetadata {
    let episode = |season, number, air: Option<String>| PartMetadata {
        absolute: None,
        running_minutes: None,
        season: Some(season),
        number: Some(number),
        name: None,
        release_dates: ReleaseDates {
            air,
            ..ReleaseDates::default()
        },
        tvdb_id: None,
    };
    TitleMetadata {
        kind: Kind::Show,
        status: None,
        name: "Marrowby".into(),
        year: Some(2021),
        ids: ExternalIds {
            tmdb_id: Some(SHOW),
            ..ExternalIds::default()
        },
        parts: vec![
            episode(1, 1, Some("2021-01-01".into())),
            episode(1, 2, None),
            episode(1, 3, Some(date::today())),
            episode(0, 1, None),
        ],
        poster: None,
        aliases: Vec::new(),
        original_name: None,
        overview: None,
        facts: Default::default(),
        orders: Vec::new(),
        language_names: Vec::new(),
    }
}

struct Harness {
    world: World,
    registry: Registry,
}

impl Harness {
    fn new() -> Self {
        let world = World::new();
        let tracker = FakeFeed::new(true);
        let metadata_source = Arc::new(FakeMetadataSource {
            titles: vec![marrowby()],
        });
        let plugins = Plugins {
            metadata_source: metadata_source.clone(),
            indexers: common::indexers(vec![("tracker", tracker)]),
            profiles: profiles(),
            ..world.plugins()
        };
        let engine = world.engine(world.settings(), plugins);
        let mut registry = world.registry_with(&profiles(), &engine);
        let served = want::Served {
            unplaceable_of: media_path_storage::unplaceable_of(
                world.library_config.clone(),
                world.mode,
            ),
            has_indexer: Arc::new(|_| true),
            judged_of: bowerbird_engine::judged_of(
                profiles(),
                bowerbird_settings::Live::fixed(bowerbird_engine::EngineSettings::default()),
            ),
        };
        bowerbird_metadata::register(
            &mut registry,
            &(metadata_source as Arc<dyn bowerbird_core::plugin::MetadataSource>),
            &world.store,
            &world.bus,
            &world.library_config,
            &bowerbird_cache::Caches::new(world.path("cache")),
            &served,
            world.mode,
            &bowerbird_wants::testing::no_refresh_queue(),
        )
        .unwrap();
        Self { world, registry }
    }

    async fn call(&self, name: &str, input: Value) -> Value {
        let context = CallContext {
            caller: Caller::User(UserId::generate()),
        };
        self.registry.call(context, name, input).await.unwrap()
    }

    /// `title_lookup`'s `out`, in source order.
    async fn looked_up(&self) -> Value {
        let looked = self
            .call("title_lookup", json!({"kind": "show", "tmdb_id": SHOW}))
            .await;
        looked["out"].clone()
    }

    /// `release_list`'s `out` for each episode, in source order.
    async fn listed(&self) -> Value {
        let mut out = Vec::new();
        for (season, episode) in [(1, 1), (1, 2), (1, 3), (0, 1)] {
            let input = json!({
                "kind": "show", "ids": {"tmdb_id": SHOW}, "profile_id": "hd",
                "season": season, "episode": episode,
            });
            out.push(self.call("release_list", input).await["out"].clone());
        }
        Value::Array(out)
    }

    /// `title_get`'s `out` for each episode, in source order.
    async fn counted(&self, title_id: &TitleId) -> Value {
        let got = self
            .call(
                "title_get",
                json!({"title_id": title_id, "seasons": [0, 1]}),
            )
            .await;
        let season = |n: u64| {
            got["seasons"]
                .as_array()
                .unwrap()
                .iter()
                .find(|season| season["season"] == n)
                .unwrap()
                .clone()
        };
        let (specials, first) = (season(0), season(1));
        let mut out: Vec<Value> = (first["parts"].as_array().unwrap().iter())
            .map(|part| part["out"].clone())
            .collect();
        out.push(specials["parts"][0]["out"].clone());
        Value::Array(out)
    }

    /// Adds Marrowby and matches it, as the worker would: its Parts are stored.
    async fn add(&self) -> TitleId {
        let input = json!({
            "kind": "show", "name": "Marrowby", "year": 2021, "ids": {"tmdb_id": SHOW},
            "profile_id": "hd",
        });
        let added = self.call("want_add", input).await;
        let input = json!({"want_id": added["id"], "tmdb_id": SHOW});
        self.call("want_match", input).await;
        serde_json::from_value(added["title"]["id"].clone()).unwrap()
    }

    async fn set(&self, title_id: &TitleId, season: u32, number: u32, state: PartState) {
        let title_id = title_id.clone();
        self.world
            .store
            .call(move |c| {
                let part = (want::parts(c, &title_id)?.into_iter())
                    .find(|part| part.season == Some(season) && part.number == Some(number))
                    .unwrap();
                want::set_part_state(c, &part.id, state)
            })
            .await
            .unwrap();
    }
}

/// Mutation: `title_lookup` reads the source's dates only (`ReleaseDates::out_day`): its
/// `out` stays `[true, false, false, false]` once held, and disagrees with `release_list`.
/// Mutation: `DatedPart::out` by dates only: `title_get` reads S01E02 and S01E03 not out.
#[tokio::test(start_paused = true)]
async fn a_part_held_or_on_its_way_is_out_on_every_page() {
    let h = Harness::new();
    let title_id = h.add().await;

    let by_dates = json!([true, false, false, false]);
    assert_eq!(h.looked_up().await, by_dates, "airs today: out tomorrow");
    assert_eq!(h.listed().await, by_dates);
    assert_eq!(h.counted(&title_id).await, by_dates);

    h.set(&title_id, 1, 2, PartState::Downloading).await;
    h.set(&title_id, 1, 3, PartState::Available).await;
    h.set(&title_id, 0, 1, PartState::Available).await;
    let all = json!([true, true, true, true]);
    assert_eq!(h.looked_up().await, all, "held or on its way");
    assert_eq!(h.listed().await, all);
    assert_eq!(h.counted(&title_id).await, all);
}

/// A Title Bowerbird does not have is out by its dates alone; a `missing` Part is out
/// whatever its dates, as the season's Pick button counts it.
/// Mutation: `is_out` takes `Missing` as not out: S01E02 reads not out.
#[tokio::test(start_paused = true)]
async fn a_title_not_added_goes_by_its_dates_and_a_missing_part_is_out() {
    let h = Harness::new();
    let by_dates = json!([true, false, false, false]);
    assert_eq!(h.looked_up().await, by_dates, "not added");
    assert_eq!(h.listed().await, by_dates);

    let title_id = h.add().await;
    h.set(&title_id, 1, 2, PartState::Missing).await;
    let missing = json!([true, true, false, false]);
    assert_eq!(h.looked_up().await, missing);
    assert_eq!(h.listed().await, missing);
    assert_eq!(h.counted(&title_id).await, missing);
}
