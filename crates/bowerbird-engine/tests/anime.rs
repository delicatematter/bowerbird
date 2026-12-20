//! A show tagged `anime` missing several episodes of a season (#465, #961): one Job asks
//! by name, takes a batch named by Absolute number, and places each file on its episode.
//! One missing episode is asked for by its Absolute number, then as `SxxEyy` when that
//! finds nothing that holds it (#1422).
#![allow(clippy::unwrap_used, reason = "tests")]

mod common;

use std::path::PathBuf;
use std::sync::Arc;

use bowerbird_core::fake::{FakeFeed, FakeMetadataSource};
use bowerbird_core::id::ProfileId;
use bowerbird_core::plugin::{
    ClientDownloadId, DownloadFile, FeedPage, FetchedLink, IndexerProtocol, PageToken,
    PartMetadata, ReleaseDates, SearchQuery, TitleMetadata,
};
use bowerbird_core::{
    ExternalIds, Kind, OperationError, PartNumber, PartState, Release, Scope, Selection, Tag,
    TagOrigin, Title, Want, WantState,
};
use bowerbird_engine::{Engine, Plugins};
use bowerbird_wants::want::{self, NewWant};
use common::World;
use futures::future::BoxFuture;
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
        tvdb_id: None,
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
        orders: Vec::new(),
        language_names: Vec::new(),
    }
}

fn release(name: &str) -> Release {
    Release {
        bytes: None,
        ..common::release_from("tracker", name)
    }
}

/// A Want of season 2 of a show tagged `anime`, its three episodes missing, and a Tracker
/// that finds `names` whatever it is asked.
async fn season_two_wanted(names: &[&str]) -> (World, Engine, Arc<FakeFeed>, Want) {
    let indexer = FakeFeed::finding(names.iter().map(|name| release(name)).collect());
    let (world, engine, want) = anime_wanted(season(2), indexer.clone()).await;
    (world, engine, indexer, want)
}

fn season(season: u32) -> Selection {
    Selection::Chosen {
        seasons: [season].into_iter().collect(),
        parts: std::iter::empty::<PartNumber>().collect(),
        seasonless: false,
    }
}

fn episode(season: u32, number: u32) -> Selection {
    Selection::Chosen {
        seasons: std::iter::empty().collect(),
        parts: [PartNumber { season, number }].into_iter().collect(),
        seasonless: false,
    }
}

/// A Want of `selection` of the show tagged `anime`, searched on `indexer`.
async fn anime_wanted(
    selection: Selection,
    indexer: Arc<dyn IndexerProtocol>,
) -> (World, Engine, Want) {
    let world = World::with_media_paths(|dir| vec![("shows", dir.join("shows"))]);
    let plugins = Plugins {
        metadata_source: Arc::new(FakeMetadataSource {
            titles: vec![metadata()],
        }),
        indexers: common::indexers(vec![("tracker", indexer)]),
        profiles: common::profiles(json!({"hd": {
            "levels": [{ "resolution": "1080p" }],
            "choose_after": "0s",
        }})),
        ..world.plugins()
    };
    let engine = world.engine(world.settings(), plugins);
    let scope = Scope {
        selection,
        future: false,
        specials: false,
    };
    let input = NewWant {
        kind: Kind::Show,
        name: "Hollow Lantern".into(),
        year: Some(2023),
        ids: ExternalIds::default(),
        scope,
        profile_id: ProfileId::new("hd"),
    };
    let bus = world.bus.clone();
    let want = (world.store)
        .call(move |c| {
            let want = want::add(c, &bus, input, "local")?;
            let anime = Tag::new("anime").unwrap();
            bowerbird_wants::tag::set(c, &want.title.id, &anime, TagOrigin::Added)?;
            Ok(want)
        })
        .await
        .unwrap();
    engine.pace_at(common::now()).await;
    (world, engine, want)
}

/// `(number, state)` of each Part of season 2, and the Want's state.
async fn season_two(world: &World, want: &Want) -> (Vec<(u32, PartState)>, WantState) {
    let title_id = want.title.id.clone();
    let id = want.id.clone();
    world
        .store
        .call(move |c| {
            let states = want::parts(c, &title_id)?
                .into_iter()
                .filter(|p| p.season == Some(2))
                .map(|p| (p.number.unwrap(), p.state))
                .collect();
            Ok((states, want::get(c, &id)?.state))
        })
        .await
        .unwrap()
}

#[tokio::test]
async fn a_season_of_an_anime_is_found_by_name_and_placed_by_absolute_number() {
    let batch = "[Group] Hollow Lantern (04-06) (1080p) [Batch]";
    let (world, engine, indexer, want) = season_two_wanted(&[batch]).await;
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

    let (states, state) = season_two(&world, &want).await;
    assert_eq!(
        states,
        [
            (1, PartState::Available),
            (2, PartState::Available),
            (3, PartState::Available),
        ],
    );
    assert_eq!(state, WantState::MayReturn, "season 2 is the last listed");
}

/// The season search finds only single episodes, named both ways: each is taken, not
/// just the best one.
#[tokio::test]
async fn a_season_of_single_episodes_takes_each_from_one_search() {
    // Sorted, as `added` is below.
    let names = [
        "Hollow.Lantern.S02E03.1080p.WEB-DL.x264-Grp",
        "[Group] Hollow Lantern - 04 (1080p)",
        "[Group] Hollow Lantern - 05 (1080p)",
    ];
    let (world, engine, indexer, want) = season_two_wanted(&names).await;
    for _ in 0..6 {
        engine.tick().await.unwrap();
    }
    assert_eq!(indexer.searches(), 1, "one search for the season");
    let mut added: Vec<String> = (world.client.added().into_iter())
        .map(|release| release.name)
        .collect();
    added.sort();
    assert_eq!(added, names, "one Download per episode");

    for n in 1..=3 {
        let file = DownloadFile {
            path: PathBuf::from(format!("/downloads/{n}/episode.mkv")),
            bytes: 1000,
        };
        world
            .client
            .complete(&ClientDownloadId::new(format!("fake-{n}")), vec![file]);
    }
    for _ in 0..3 {
        engine.tick().await.unwrap();
    }
    let (states, state) = season_two(&world, &want).await;
    assert_eq!(
        states,
        [
            (1, PartState::Available),
            (2, PartState::Available),
            (3, PartState::Available),
        ],
    );
    assert_eq!(state, WantState::MayReturn);
}

/// A site's word search, asked as an Adapter asks with `episode_tag`: the Absolute number
/// when the query has one, else `SxxEyy`, else the name alone. It finds a Release when a
/// word of its name is that tag. A tag shorter than `shortest` is dropped, as some sites'
/// full-text search does, so the name alone is searched.
struct WordSearch {
    feed: Arc<FakeFeed>,
    shortest: usize,
}

impl WordSearch {
    fn offering(names: &[&str], shortest: usize) -> Arc<Self> {
        let feed = FakeFeed::finding(names.iter().map(|name| release(name)).collect());
        Arc::new(Self { feed, shortest })
    }

    /// `(season, number, absolute)` of each search.
    fn asked(&self) -> Vec<(Option<u32>, Option<u32>, Option<u32>)> {
        (self.feed.queries().into_iter())
            .map(|q| (q.season, q.number, q.absolute))
            .collect()
    }
}

impl IndexerProtocol for WordSearch {
    fn search<'a>(
        &'a self,
        query: &'a SearchQuery,
    ) -> BoxFuture<'a, Result<Vec<Release>, OperationError>> {
        let tag = match (query.absolute, query.season, query.number) {
            (Some(absolute), _, _) => Some(format!("{absolute:02}")),
            (None, Some(season), Some(number)) => Some(format!("S{season:02}E{number:02}")),
            _ => None,
        };
        let tag = tag.filter(|tag| tag.len() >= self.shortest);
        let has_tag = move |release: &Release| {
            tag.as_ref().is_none_or(|tag| {
                (release.name.split(|c: char| !c.is_ascii_alphanumeric()))
                    .any(|word| word.eq_ignore_ascii_case(tag))
            })
        };
        let search = self.feed.search(query);
        Box::pin(async move {
            let found = search.await?;
            Ok(found.into_iter().filter(has_tag).collect())
        })
    }

    fn has_feed(&self) -> bool {
        false
    }

    fn priority(&self) -> Option<u32> {
        None
    }

    fn used_for(&self, _: &Title) -> bool {
        true
    }

    fn points(&self, _: Kind) -> i64 {
        0
    }

    fn feed_page<'a>(
        &'a self,
        next: Option<&'a PageToken>,
    ) -> BoxFuture<'a, Result<FeedPage, OperationError>> {
        self.feed.feed_page(next)
    }

    fn fetch_link<'a>(
        &'a self,
        release: &'a Release,
    ) -> BoxFuture<'a, Result<FetchedLink, OperationError>> {
        self.feed.fetch_link(release)
    }
}

type Asked = Vec<(Option<u32>, Option<u32>, Option<u32>)>;

/// What a Want of `selection` asked `site`, and the Releases it sent to the client, sorted.
async fn searched(selection: Selection, site: Arc<WordSearch>) -> (Asked, Vec<String>) {
    let (world, engine, _want) = anime_wanted(selection, site.clone()).await;
    for _ in 0..6 {
        engine.tick().await.unwrap();
    }
    let mut added: Vec<String> = (world.client.added().into_iter())
        .map(|release| release.name)
        .collect();
    added.sort();
    (site.asked(), added)
}

// Season 1 has three episodes, so S02E02 is Absolute number 5.
const AS_EPISODE: &str = "Hollow.Lantern.S02E02.1080p.WEB.H264-Grp";
const AS_ABSOLUTE: &str = "[Group] Hollow Lantern - 05 (1080p)";

#[tokio::test(start_paused = true)]
async fn one_episode_named_sxxeyy_is_asked_for_again_as_sxxeyy() {
    let site = WordSearch::offering(&[AS_EPISODE], 1);
    let (asked, added) = searched(episode(2, 2), site).await;
    assert_eq!(
        asked,
        [(Some(2), Some(2), Some(5)), (Some(2), Some(2), None)],
        "by Absolute number, then as S02E02"
    );
    assert_eq!(added, [AS_EPISODE]);
}

#[tokio::test(start_paused = true)]
async fn one_episode_named_by_absolute_number_is_asked_for_once() {
    let site = WordSearch::offering(&[AS_ABSOLUTE], 1);
    let (asked, added) = searched(episode(2, 2), site).await;
    assert_eq!(asked, [(Some(2), Some(2), Some(5))]);
    assert_eq!(added, [AS_ABSOLUTE]);
}

/// The site drops the short tag `05` and answers by name: what it finds holds other
/// episodes only, so the engine asks again as S02E02.
#[tokio::test(start_paused = true)]
async fn one_episode_is_asked_for_again_when_the_first_answer_holds_only_others() {
    let other = "[Group] Hollow Lantern - 04 (1080p)";
    let (asked, added) = searched(episode(2, 2), WordSearch::offering(&[other], 3)).await;
    assert_eq!(
        asked,
        [(Some(2), Some(2), Some(5)), (Some(2), Some(2), None)]
    );
    assert!(added.is_empty(), "{added:?}");

    let site = WordSearch::offering(&[other, AS_EPISODE], 3);
    let (asked, added) = searched(episode(2, 2), site).await;
    assert_eq!(
        asked,
        [(Some(2), Some(2), Some(5))],
        "the name search held it"
    );
    assert_eq!(added, [AS_EPISODE]);
}

#[tokio::test(start_paused = true)]
async fn several_episodes_are_one_search_by_name_whichever_way_they_are_named() {
    for names in [
        [
            "Hollow.Lantern.S02E01.1080p.WEB-Grp",
            "Hollow.Lantern.S02E02.1080p.WEB-Grp",
        ],
        [
            "[Group] Hollow Lantern - 04 (1080p)",
            "[Group] Hollow Lantern - 05 (1080p)",
        ],
    ] {
        let (asked, added) = searched(season(2), WordSearch::offering(&names, 1)).await;
        assert_eq!(asked, [(None, None, None)], "one search by name: {names:?}");
        assert_eq!(added, names);
    }
}

/// #465 as filed, through `want_add` as the add dialog calls it: a show added tagged
/// `anime`, wanting two episodes of a season but not the one between, finds both in one
/// search by name and takes neither the unwanted episode nor a pack.
#[tokio::test(start_paused = true)]
async fn want_add_tagged_anime_finds_several_missing_episodes_of_a_season() {
    // Season 1 has three episodes, so 04 is S02E01 and 06 is S02E03.
    let wanted = [
        "[Group] Hollow Lantern - 04 (1080p)",
        "[Group] Hollow Lantern - 06 (1080p)",
    ];
    let offered = [
        wanted[0],
        "[Group] Hollow Lantern - 05 (1080p)",
        wanted[1],
        "[Group] Hollow Lantern (01-06) (1080p) [Batch]",
    ];
    let world = World::with_media_paths(|dir| vec![("shows", dir.join("shows"))]);
    let indexer = FakeFeed::finding(offered.iter().map(|name| release(name)).collect());
    let profiles = common::profiles(json!({"hd": {
        "levels": [{ "resolution": "1080p" }],
        "choose_after": "0s",
    }}));
    let plugins = Plugins {
        metadata_source: Arc::new(FakeMetadataSource {
            titles: vec![metadata()],
        }),
        indexers: common::indexers(vec![("tracker", indexer.clone())]),
        profiles: profiles.clone(),
        ..world.plugins()
    };
    let engine = world.engine(world.settings(), plugins);
    let registry = world.registry_with(&profiles, &engine);
    let context = bowerbird_core::CallContext {
        caller: bowerbird_core::Caller::User(bowerbird_core::id::UserId::generate()),
    };
    let input = json!({
        "kind": "show", "name": "Hollow Lantern", "year": 2023, "profile_id": "hd",
        "tags": ["anime"],
        "scope": {
            "selection": {"parts": [{"season": 2, "number": 1}, {"season": 2, "number": 3}]},
            "future": false,
        },
    });
    registry.call(context, "want_add", input).await.unwrap();
    engine.pace_at(common::now()).await;
    for _ in 0..6 {
        engine.tick().await.unwrap();
    }

    assert_eq!(indexer.searches(), 1, "one search for both episodes");
    let asked: Vec<_> = (indexer.queries().into_iter())
        .map(|q| (q.name, q.season, q.number, q.absolute))
        .collect();
    assert_eq!(asked, [("Hollow Lantern".to_owned(), None, None, None)]);
    let mut added: Vec<String> = (world.client.added().into_iter())
        .map(|release| release.name)
        .collect();
    added.sort();
    assert_eq!(added, wanted);
}

/// Design #926: the Classifier never adds `anime`; a person or agent does. A show the
/// source calls Anime, added with no Tag, is searched by season and episode (#1433).
#[tokio::test]
async fn a_show_the_source_calls_anime_is_searched_by_season_and_episode() {
    let world = World::with_media_paths(|dir| vec![("shows", dir.join("shows"))]);
    let indexer = FakeFeed::finding(Vec::new());
    let mut anime = metadata();
    anime.facts.genres = vec!["Animation".into(), "Anime".into()];
    let plugins = Plugins {
        metadata_source: Arc::new(FakeMetadataSource {
            titles: vec![anime],
        }),
        indexers: common::indexers(vec![("tracker", indexer.clone())]),
        profiles: common::profiles(json!({"hd": {"levels": [{ "resolution": "1080p" }]}})),
        ..world.plugins()
    };
    let engine = world.engine(world.settings(), plugins);
    let input = NewWant {
        kind: Kind::Show,
        name: "Hollow Lantern".into(),
        year: Some(2023),
        ids: ExternalIds::default(),
        scope: Scope {
            selection: Selection::Chosen {
                seasons: std::iter::empty().collect(),
                parts: [PartNumber {
                    season: 2,
                    number: 2,
                }]
                .into_iter()
                .collect(),
                seasonless: false,
            },
            future: false,
            specials: false,
        },
        profile_id: ProfileId::new("hd"),
    };
    let bus = world.bus.clone();
    let want = (world.store)
        .call(move |c| want::add(c, &bus, input, "local"))
        .await
        .unwrap();
    engine.pace_at(common::now()).await;
    for _ in 0..3 {
        engine.tick().await.unwrap();
    }

    let title_id = want.title.id.clone();
    let tags = (world.store)
        .call(move |c| bowerbird_wants::tag::list(c, &title_id))
        .await
        .unwrap();
    let words: Vec<&str> = tags.iter().map(|t| t.tag.as_str()).collect();
    assert!(words.contains(&"animation"), "matched: {words:?}");
    assert!(!words.contains(&"anime"), "{words:?}");
    let asked: Vec<_> = indexer
        .queries()
        .into_iter()
        .map(|q| (q.name, q.season, q.number, q.absolute))
        .collect();
    // Finding nothing, the episode is then asked as its season, as any show's is (#2784).
    assert_eq!(
        asked,
        [
            ("Hollow Lantern".to_owned(), Some(2), Some(2), None),
            ("Hollow Lantern".to_owned(), Some(2), None, None),
        ]
    );
}
