//! BEHAVIORS.md 6.6: one rule says whether a Part is out. `metadata_lookup`,
//! `title_list_releases` and `title_read` answer the same for a stored Part, an undated one, one
//! airing today and a special.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

use crate::common;

use std::sync::Arc;

use bowerbird_core::fake::{FakeFeed, FakeMetadataSource};
use bowerbird_core::id::TitleId;
use bowerbird_core::plugin::{PartMetadata, ReleaseDates, TitleMetadata};
use bowerbird_core::{ExternalIds, Kind, PartState, Registry, date};
use bowerbird_library::media_path_storage;
use bowerbird_wants::want;
use common::{Rig, World, hd};
use serde_json::{Value, json};

const SHOW: u64 = 710_001;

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
        ..TitleMetadata::new(Kind::Show, "Marrowby", Some(2021))
    }
}

struct Harness {
    rig: Rig,
    registry: Registry,
}

impl Harness {
    fn new() -> Self {
        let metadata_source = Arc::new(FakeMetadataSource {
            titles: vec![marrowby()],
        });
        let rig = Rig::with(World::new(), hd(), |plugins| {
            plugins.metadata_source = metadata_source.clone();
            plugins.indexers = common::indexers(vec![("tracker", FakeFeed::new(true))]);
        });
        let mut registry = rig.registry();
        let served = want::Served {
            unplaceable_of: media_path_storage::unplaceable_of(
                rig.library_config.clone(),
                rig.mode,
            ),
            has_indexer: Arc::new(|_| true),
            is_searched: Arc::new(|_| true),
            judged_of: bowerbird_engine::judged_of(rig.profiles.clone()),
        };
        bowerbird_metadata::register(
            &mut registry,
            &(metadata_source as Arc<dyn bowerbird_core::plugin::MetadataSource>),
            &rig.store,
            &rig.bus,
            &rig.library_config,
            &bowerbird_http::cache::Caches::new(rig.path("cache")),
            &served,
            rig.mode,
            &bowerbird_wants::testing::no_refresh_queue(),
        )
        .unwrap();
        Self { rig, registry }
    }

    async fn call(&self, name: &str, input: Value) -> Value {
        common::call(&self.registry, name, input).await
    }

    /// `metadata_lookup`'s `out`, in source order.
    async fn looked_up(&self) -> Value {
        let looked = self
            .call("metadata_lookup", json!({"kind": "show", "tmdb_id": SHOW}))
            .await;
        looked["out"].clone()
    }

    /// `title_list_releases`'s `out` for each episode, in source order.
    async fn listed(&self) -> Value {
        let mut out = Vec::new();
        for (season, episode) in [(1, 1), (1, 2), (1, 3), (0, 1)] {
            let input = json!({
                "kind": "show", "ids": {"tmdb_id": SHOW}, "profile_id": "hd",
                "season": season, "episode": episode,
            });
            out.push(self.call("title_list_releases", input).await["out"].clone());
        }
        Value::Array(out)
    }

    /// `title_read`'s `out` for each episode, in source order.
    async fn counted(&self, title_id: &TitleId) -> Value {
        let got = self
            .call(
                "title_read",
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

    /// The three readers, each in source order.
    async fn read(&self, title_id: &TitleId) -> [Value; 3] {
        [
            self.looked_up().await,
            self.listed().await,
            self.counted(title_id).await,
        ]
    }

    /// Adds Marrowby and matches it, as the worker would: its Parts are stored.
    async fn add(&self) -> TitleId {
        let input = json!({
            "kind": "show", "name": "Marrowby", "year": 2021, "ids": {"tmdb_id": SHOW},
            "profile_id": "hd",
        });
        let added = self.call("title_create", input).await;
        let input = json!({"title_id": added["title"]["id"], "match_ids": {"tmdb_id": SHOW}});
        self.call("title_update", input).await;
        serde_json::from_value(added["title"]["id"].clone()).unwrap()
    }

    async fn set(&self, title_id: &TitleId, season: u32, number: u32, state: PartState) {
        let title_id = title_id.clone();
        self.rig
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

/// A Title Bowerbird does not have is out by its dates alone, and so is one just added. A
/// `missing` Part is out whatever its dates, as the season's Pick button counts it, and so is
/// one held or on its way.
#[tokio::test(start_paused = true)]
async fn a_part_is_out_by_its_dates_or_its_state_on_every_page() {
    let h = Harness::new();
    let by_dates = json!([true, false, false, false]);
    assert_eq!(h.looked_up().await, by_dates, "not added");
    assert_eq!(h.listed().await, by_dates, "not added");

    let title_id = h.add().await;
    let all_read = |out: &Value| [(); 3].map(|()| out.clone());
    let read = h.read(&title_id).await;
    assert_eq!(read, all_read(&by_dates), "added; airs today: out tomorrow");

    h.set(&title_id, 1, 2, PartState::Missing).await;
    let missing = json!([true, true, false, false]);
    assert_eq!(h.read(&title_id).await, all_read(&missing), "missing");

    h.set(&title_id, 1, 2, PartState::Downloading).await;
    h.set(&title_id, 1, 3, PartState::Available).await;
    h.set(&title_id, 0, 1, PartState::Available).await;
    let all = json!([true, true, true, true]);
    assert_eq!(
        h.read(&title_id).await,
        all_read(&all),
        "held or on its way"
    );
}
