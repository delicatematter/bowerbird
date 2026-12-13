//! `bowerbird-metadata` at bfe6efea: two match attempts, one with candidates.

use std::path::PathBuf;

use bowerbird_core::plugin::{
    PartMetadata, ReleaseDates, ShowStatus, ShowType, TitleFacts, TitleMetadata,
};
use bowerbird_core::{ExternalIds, Kind};
use bowerbird_store::{Store, Tables};

use crate::record_attempt;

macro_rules! area {
    ($area:literal) => {
        Tables {
            area: $area,
            sql: include_str!(concat!("../../bowerbird-", $area, "/tables.sql")),
        }
    };
}

const AREAS: &[Tables] = &[
    area!("events"),
    area!("auth"),
    area!("engine"),
    area!("library"),
    area!("schedules"),
    area!("onboarding"),
    area!("indexers"),
];

#[tokio::test]
#[ignore = "capture only: capture.sh"]
async fn capture_kept_state_all() {
    let path = PathBuf::from(std::env::var("KEPT_STATE_ALL").unwrap());
    let full = TitleMetadata {
        kind: Kind::Show,
        name: "Kept Show".into(),
        year: Some(2021),
        ids: ExternalIds {
            tmdb_id: Some(900_002),
            imdb_id: Some("tt9000002".into()),
            tvdb_id: Some(800_002),
        },
        parts: vec![
            PartMetadata {
                season: Some(1),
                number: Some(1),
                name: Some("Kept Episode".into()),
                release_dates: ReleaseDates {
                    cinema: Some("2021-01-01".into()),
                    digital: Some("2021-01-02".into()),
                    physical: Some("2021-01-03".into()),
                    air: Some("2021-01-04".into()),
                },
                running_minutes: Some(50),
                absolute: Some(1),
            },
            PartMetadata::default(),
        ],
        poster: Some("https://image.example.org/poster/kept-show.jpg".into()),
        aliases: vec!["Kept Show Alias".into()],
        original_name: Some("Kept Show Original".into()),
        overview: Some("A show kept across builds.".into()),
        status: Some(ShowStatus::Continuing),
        facts: TitleFacts {
            genres: vec!["Drama".into()],
            keywords: vec!["kept".into()],
            studios: vec!["Kept Studio".into()],
            original_language: Some("en".into()),
            countries: vec!["US".into()],
            show_type: Some(ShowType::Miniseries),
        },
    };
    let bare = TitleMetadata {
        kind: Kind::Film,
        name: "Kept Film Bare".into(),
        year: None,
        ids: ExternalIds::default(),
        parts: Vec::new(),
        poster: None,
        aliases: Vec::new(),
        original_name: None,
        overview: None,
        status: None,
        facts: TitleFacts::default(),
    };
    Store::new(path, AREAS)
        .call(move |connection| {
            let title = "title_KeptStateAll00005".parse().unwrap();
            record_attempt(connection, &title, "TMDB did not answer", &[], false)?;
            record_attempt(connection, &title, "several fit", &[full, bare], false)?;
            let title = "title_KeptStateAll00003".parse().unwrap();
            record_attempt(connection, &title, "TMDB found nothing", &[], true)
        })
        .await
        .unwrap();
}
