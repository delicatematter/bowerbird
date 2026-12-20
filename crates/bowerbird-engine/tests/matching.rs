//! A made-up Library holding every matching fault three scans of a real one found (#1031,
//! #1032, #1033, #1042, #1181 to #1184, #1194), scanned and matched by the worker. Each folder's
//! outcome is asserted together, so a change that fixes one by breaking another fails.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]
#![allow(
    clippy::disallowed_methods,
    reason = "the test lays out its own Library"
)]

mod common;

use std::sync::Arc;

use bowerbird_core::id::TitleId;
use bowerbird_core::plugin::{MetadataSource, PartMetadata, TitleMetadata, TitleQuery};
use bowerbird_core::title::{comparable, split_qualifier};
use bowerbird_core::{ErrorKind, ExternalIds, Kind, OperationError, Title, WarningKind};
use bowerbird_engine::Plugins;
use bowerbird_wants::{want, warning};
use common::{World, now};
use futures::future::{self, BoxFuture, FutureExt};

/// Answers a search with every Title of its Kind one of whose names contains the query,
/// whatever the year, as Skyhook does; looks up by TMDB id.
struct Catalog(Vec<TitleMetadata>);

impl MetadataSource for Catalog {
    fn search<'a>(
        &'a self,
        query: &'a TitleQuery,
    ) -> BoxFuture<'a, Result<Vec<TitleMetadata>, OperationError>> {
        let asked = comparable(&query.name);
        let found = (self.0.iter())
            .filter(|t| t.kind == query.kind)
            .filter(|t| {
                let bare = split_qualifier(&t.name).map(|(bare, _)| bare);
                let mut names = [Some(t.name.as_str()), bare]
                    .into_iter()
                    .flatten()
                    .chain(t.aliases.iter().map(String::as_str));
                names.any(|name| comparable(name).contains(&asked))
            })
            .map(|t| TitleMetadata {
                parts: Vec::new(),
                ..t.clone()
            })
            .collect();
        future::ready(Ok(found)).boxed()
    }

    fn lookup<'a>(
        &'a self,
        kind: Kind,
        ids: &'a ExternalIds,
    ) -> BoxFuture<'a, Result<TitleMetadata, OperationError>> {
        let found = (self.0.iter())
            .find(|t| t.kind == kind && t.ids.tmdb_id == ids.tmdb_id)
            .cloned()
            .ok_or_else(|| OperationError::new(ErrorKind::NotFound, "no such id"));
        future::ready(found).boxed()
    }

    fn requests_sent(&self) -> u64 {
        0
    }
}

fn film(name: &str, year: u16, tmdb_id: u64, aliases: &[&str]) -> TitleMetadata {
    TitleMetadata {
        kind: Kind::Film,
        status: None,
        name: name.into(),
        year: Some(year),
        ids: ExternalIds {
            tmdb_id: Some(tmdb_id),
            ..ExternalIds::default()
        },
        parts: vec![PartMetadata::default()],
        poster: None,
        aliases: aliases.iter().map(|&a| a.into()).collect(),
        original_name: None,
        overview: None,
        facts: Default::default(),
        orders: Vec::new(),
        language_names: Vec::new(),
    }
}

/// A show of `seasons` seasons of 24 episodes.
fn show(name: &str, year: u16, tmdb_id: u64, seasons: u32, aliases: &[&str]) -> TitleMetadata {
    let parts = (1..=seasons)
        .flat_map(|season| (1..=24).map(move |number| (season, number)))
        .map(|(season, number)| PartMetadata {
            season: Some(season),
            number: Some(number),
            ..PartMetadata::default()
        })
        .collect();
    TitleMetadata {
        kind: Kind::Show,
        parts,
        ..film(name, year, tmdb_id, aliases)
    }
}

fn catalog() -> Catalog {
    Catalog(vec![
        // #1031: the suffixed namesake holds the files.
        show("Copper Street (2005)", 2005, 1, 13, &[]),
        show("Copper Street", 1963, 2, 2, &[]),
        // #1031: both hold the files: a question, never the plain name.
        show("Copper Lane (2009)", 2009, 22, 2, &[]),
        show("Copper Lane", 1975, 23, 2, &[]),
        // #1032: the folder drops "The".
        show("The Lantern Files", 2016, 3, 2, &[]),
        // #1033: a year off; an alias.
        film("Glass Harbour", 2015, 4, &[]),
        film("The Lake Lady", 2005, 5, &["Lady of the Lake"]),
        // #1042: an exact tie takes the source's first.
        film("Halloween", 2007, 6, &[]),
        film("Halloween", 2007, 7, &[]),
        // #1181: an alias never ties with an exact name and year.
        film("Velocity", 1994, 8, &[]),
        film("Iron Tide", 1994, 9, &["Velocity"]),
        show("Lantern", 2019, 10, 1, &[]),
        show("Lantern: Motion Comic", 2008, 11, 1, &["Lantern"]),
        // #1182: one show per country.
        show("Late Hour Live", 1975, 12, 50, &[]),
        show("Late Hour Live (FR)", 2017, 13, 3, &[]),
        show("Late Hour Live (FI)", 2016, 14, 3, &[]),
        show("Late Hour Live (JP)", 2012, 15, 3, &[]),
        show("Late Hour Live (DE)", 2018, 16, 3, &[]),
        // #1183: the folder agrees only by a suffix or an alias; the files name another.
        show("Q-Files (2027)", 2027, 17, 1, &[]),
        show("The Q-Files", 1993, 18, 11, &[]),
        show("Four-Body", 2023, 19, 1, &["Four-Body Problem"]),
        show("4 Body Problem", 2024, 20, 1, &[]),
        // #1184: a far-future number is part of the name.
        show("Glass City 2099", 2024, 21, 1, &[]),
        // #1194: the source files season 8 under a separate show.
        show("Brass Avenue (2005)", 2005, 24, 7, &[]),
    ])
}

/// Each folder, a file in it, and the TMDB id it must match (`None`: needs a match).
const LIBRARY: &[(&str, &[&str], Option<u64>)] = &[
    (
        "Copper Street",
        &[
            "Season 07/Copper Street - S07E03.mkv",
            "Season 13/Copper Street - S13E12.mkv",
        ],
        Some(1),
    ),
    ("Copper Lane", &["Season 01/Copper Lane - S01E01.mkv"], None),
    (
        "Lantern Files",
        &["The Lantern Files - S01E01 - Pilot.mkv"],
        Some(3),
    ),
    (
        "Glass Harbour (2014)",
        &["Glass Harbour (2014).mkv"],
        Some(4),
    ),
    (
        "Lady of the Lake (2005)",
        &["Lady of the Lake (2005).mkv"],
        Some(5),
    ),
    ("Halloween (2007)", &["Halloween (2007).mkv"], Some(6)),
    ("Velocity (1994)", &["Velocity (1994).mkv"], Some(8)),
    (
        "Lantern",
        &[
            "Season 01/Lantern - S01E01.mkv",
            "Season 01/Lantern - S01E09.mkv",
        ],
        Some(10),
    ),
    (
        "Late Hour Live",
        &[
            "Season 49/Late Hour Live - S49E03.mkv",
            "Season 50/Late Hour Live - S50E02.mkv",
        ],
        Some(12),
    ),
    (
        "Q-Files",
        &[
            "Season 01/The Q-Files - S01E01 - Pilot.mkv",
            "Season 11/The Q-Files - S11E06.mkv",
        ],
        Some(18),
    ),
    (
        "Four-Body Problem",
        &["Season 01/4 Body Problem - S01E01 - Pilot.mkv"],
        Some(20),
    ),
    (
        "Glass City 2099",
        &["Season 01/Glass City 2099 - S01E01 - Pilot.mkv"],
        Some(21),
    ),
];

/// [`LIBRARY`] and #1194's folder: 153 episodes the source lists, and 2 of a season after
/// its last.
fn library() -> Vec<(&'static str, Vec<String>, Option<u64>)> {
    let mut library: Vec<_> = (LIBRARY.iter())
        .map(|(folder, files, id)| (*folder, files.iter().map(|&f| f.into()).collect(), *id))
        .collect();
    let listed = (1..=6).flat_map(|season| (1..=24).map(move |n| (season, n)));
    let episodes = listed
        .chain((1..=9).map(|n| (7, n)))
        .chain([(8, 1), (8, 2)]);
    let files = episodes
        .map(|(season, n)| {
            format!("Season {season:02}/Brass Avenue (2005) - S{season:02}E{n:02}.mkv")
        })
        .collect();
    library.push(("Brass Avenue", files, Some(24)));
    library
}

/// The Title holding the file at `path` under the Media path.
async fn title_at(world: &World, path: String) -> Title {
    world
        .store
        .call(move |c| {
            let id: TitleId = c.query_row(
                "SELECT part.title_id FROM media_file JOIN part ON part.id = media_file.part_id
                 WHERE media_file.path = ?1",
                [&path],
                |row| row.get(0),
            )?;
            want::title(c, &id)
        })
        .await
        .unwrap()
}

#[tokio::test]
async fn every_folder_of_the_library_matches_as_its_case_says() {
    let world = World::new();
    let library = library();
    for (folder, files, _) in &library {
        for file in files {
            let path = world.path(format!("films/{folder}/{file}"));
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, b"video").unwrap();
        }
    }
    let plugins = Plugins {
        metadata_source: Arc::new(catalog()),
        download_client: Arc::new(|| None),
        ..world.plugins()
    };
    let engine = world.engine(world.settings(), plugins);
    engine.scan_library().await.unwrap().unwrap();

    let glass_city = "Glass City 2099/Season 01/Glass City 2099 - S01E01 - Pilot.mkv";
    let glass_city = title_at(&world, glass_city.into()).await;
    assert_eq!(
        (glass_city.name.as_str(), glass_city.year),
        ("Glass City 2099", None),
        "#1184: the scan reads no year"
    );

    engine.match_adopted_at(now()).await.unwrap();

    let mut outcomes = Vec::new();
    for (folder, files, _) in &library {
        let title = title_at(&world, format!("{folder}/{}", files[0])).await;
        let matched = (!title.needs_pick).then_some(title.ids.tmdb_id).flatten();
        outcomes.push((*folder, matched));
    }
    let expected: Vec<(&str, Option<u64>)> = library
        .iter()
        .map(|(folder, _, id)| (*folder, *id))
        .collect();
    assert_eq!(outcomes, expected);

    let warnings = world.store.call(|c| warning::list(c)).await.unwrap();
    let unlisted: Vec<&str> = (warnings.iter())
        .filter(|w| w.kind == WarningKind::PartsUnlisted)
        .map(|w| w.message.as_str())
        .collect();
    assert_eq!(unlisted.len(), 1, "{unlisted:?}");
    assert!(
        unlisted[0].contains("S08E01") && unlisted[0].contains("S08E02"),
        "#1194: {}",
        unlisted[0]
    );
}
