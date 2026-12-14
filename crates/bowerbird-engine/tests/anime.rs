//! A show tagged `anime` missing several episodes of a season (#465, #961): one Job asks
//! by name, takes a batch named by Absolute number, and places each file on its episode.
#![allow(clippy::unwrap_used, reason = "tests")]

mod common;

use std::path::PathBuf;
use std::sync::Arc;

use bowerbird_core::fake::{FakeFeed, FakeMetadataSource};
use bowerbird_core::id::{IndexerId, ProfileId, ReleaseId};
use bowerbird_core::plugin::{
    ClientDownloadId, DownloadFile, PartMetadata, ReleaseDates, TitleMetadata,
};
use bowerbird_core::{
    DownloadLink, ExternalIds, Kind, PartNumber, PartState, Release, Scope, Selection, Tag,
    TagOrigin, WantState,
};
use bowerbird_engine::Plugins;
use bowerbird_store::want::{self, NewWant};
use common::World;
use serde_json::json;

fn metadata() -> TitleMetadata {
    let episode = |season, number| PartMetadata {
        absolute: None,
        running_minutes: None,
        season: Some(season),
        number: Some(number),
        name: None,
        release_dates: ReleaseDates {
            air: Some(format!("2024-0{season}-0{number}")),
            ..ReleaseDates::default()
        },
    };
    TitleMetadata {
        kind: Kind::Show,
        status: None,
        name: "Hollow Lantern".into(),
        year: Some(2023),
        ids: ExternalIds {
            tmdb_id: Some(123_456),
            ..ExternalIds::default()
        },
        parts: (1..=3)
            .map(|n| episode(1, n))
            .chain((1..=3).map(|n| episode(2, n)))
            .collect(),
        poster: None,
        aliases: Vec::new(),
        original_name: None,
        overview: None,
        facts: Default::default(),
    }
}

fn release(name: &str) -> Release {
    let indexer = IndexerId::new("tracker");
    Release {
        id: ReleaseId::of(&indexer, name),
        indexer_id: indexer,
        name: name.to_owned(),
        link: DownloadLink::marked(
            "magnet:?xt=urn:btih:secret",
            &bowerbird_core::Access::default(),
        ),
        bytes: None,
        seeders: Some(5),
        peers: None,
        published_at: None,
        ids: ExternalIds::default(),
        info_url: None,
        info_hash: None,
        seed_rule: None,
    }
}

#[tokio::test]
async fn a_season_of_an_anime_is_found_by_name_and_placed_by_absolute_number() {
    let world = World::with_media_paths(|dir| vec![("shows", dir.join("shows"))]);
    let batch = "[Group] Hollow Lantern (04-06) (1080p) [Batch]";
    let indexer = FakeFeed::finding(vec![release(batch)]);
    let plugins = Plugins {
        metadata_source: Arc::new(FakeMetadataSource {
            titles: vec![metadata()],
        }),
        indexers: common::indexers(vec![("tracker", indexer.clone())]),
        profiles: common::profiles(json!({"hd": {
            "levels": [{ "resolution": "1080p" }],
            "choose_after_hours": 0,
        }})),
        ..world.plugins()
    };
    let engine = world.engine(world.settings(), plugins);
    let season_two = Scope {
        selection: Selection::Chosen {
            seasons: [2].into_iter().collect(),
            parts: std::iter::empty::<PartNumber>().collect(),
        },
        future: false,
        specials: false,
    };
    let input = NewWant {
        kind: Kind::Show,
        name: "Hollow Lantern".into(),
        year: Some(2023),
        ids: ExternalIds::default(),
        scope: season_two,
        profile_id: ProfileId::new("hd"),
    };
    let bus = world.bus.clone();
    let want = (world.store)
        .call(move |c| {
            let want = want::add(c, &bus, input, "local")?;
            let anime = Tag::new("anime").unwrap();
            bowerbird_store::tag::set(c, &want.title.id, &anime, TagOrigin::Added)?;
            Ok(want)
        })
        .await
        .unwrap();

    engine.pace_at(common::now()).await;
    for _ in 0..3 {
        engine.tick().await.unwrap();
    }
    let asked: Vec<_> = indexer
        .queries()
        .into_iter()
        .map(|q| (q.name, q.season, q.number, q.absolute))
        .collect();
    assert_eq!(
        asked,
        [("Hollow Lantern".to_owned(), None, None, None)],
        "one Job for the season, by name"
    );
    let added = world.client.added();
    assert_eq!(
        added.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(),
        [batch]
    );

    let files = (4..=6)
        .map(|n| DownloadFile {
            path: PathBuf::from(format!(
                "/downloads/{batch}/[Group] Hollow Lantern - {n:02} (1080p).mkv"
            )),
            bytes: 1000,
        })
        .collect();
    world
        .client
        .complete(&ClientDownloadId::new("fake-1"), files);
    for _ in 0..3 {
        engine.tick().await.unwrap();
    }

    let title_id = want.title.id.clone();
    let id = want.id.clone();
    let (states, state) = world
        .store
        .call(move |c| {
            let states: Vec<(Option<u32>, Option<u32>, PartState)> = want::parts(c, &title_id)?
                .into_iter()
                .map(|p| (p.season, p.number, p.state))
                .collect();
            Ok((states, want::get(c, &id)?.state))
        })
        .await
        .unwrap();
    let season_two: Vec<_> = states.iter().filter(|(s, ..)| *s == Some(2)).collect();
    assert_eq!(
        season_two,
        [
            &(Some(2), Some(1), PartState::Available),
            &(Some(2), Some(2), PartState::Available),
            &(Some(2), Some(3), PartState::Available),
        ],
        "{states:?}"
    );
    assert_eq!(state, WantState::MayReturn, "season 2 is the last listed");
}
