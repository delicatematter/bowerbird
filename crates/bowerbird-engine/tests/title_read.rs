//! What `title_read` serves of a Title: its counts, seasons, Parts and files.

#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

use crate::common;

use bowerbird_core::id::{MediaPathId, ProfileId};
use bowerbird_core::plugin::{PartMetadata, ReleaseDates, ShowStatus, TitleMetadata};
use bowerbird_core::{
    ErrorKind, EventBus, ExternalIds, FileNumbering, Kind, LibraryPath, PartNumber, PartState,
    Scope, date,
};
use bowerbird_library::media_file::{self, NewMediaFile};
use bowerbird_titles::want::{self, NewWant};
use common::{Rig, World, hd};
use serde_json::{Value, json};

/// A long show's page reads summaries, then the seasons it opens.
#[tokio::test]
async fn title_read_serves_the_parts_and_files_of_the_seasons_asked_for() {
    let rig = Rig::with(World::new(), hd(), |_| {});
    let title_id = rig
        .store
        .call(|connection| {
            let want = want::add(
                connection,
                &EventBus::default(),
                NewWant {
                    kind: Kind::Show,
                    name: "Severance".into(),
                    year: Some(2022),
                    ids: Default::default(),
                    scope: Scope::default(),
                    profile_id: ProfileId::new("hd"),
                },
                "local",
            )?;
            let title_id = want.title.id;
            let mut s1e1 = None;
            for (season, number, state) in [
                (2, 1, PartState::Available),
                (1, 1, PartState::Available),
                (1, 2, PartState::Missing),
                (3, 1, PartState::Skipped),
            ] {
                let at = FileNumbering::Numbered(PartNumber { season, number });
                let id = want::show_part(connection, &title_id, &at)?;
                want::set_part_state(connection, &id, state)?;
                if (season, number) == (1, 1) {
                    s1e1 = Some(id);
                }
            }
            let s1e1 = s1e1.unwrap();
            let file = |path: &str| {
                NewMediaFile::new(
                    s1e1.clone(),
                    MediaPathId::new("shows"),
                    LibraryPath::new(path),
                    100,
                )
            };
            media_file::record(connection, &file("old.mkv"))?;
            let new = media_file::record(connection, &file("new.mkv"))?;
            for old in media_file::retiring(connection, &s1e1, &new)? {
                media_file::replace(connection, &old.id, &new)?;
            }
            Ok(title_id)
        })
        .await
        .unwrap();

    let get = async |seasons: &[u32], held_or_wanted: bool| {
        let input = json!({"title_id": title_id, "seasons": seasons,
                           "held_or_wanted": held_or_wanted});
        rig.call("title_read", input).await
    };
    // Season, Parts, bytes, and how many Parts are served.
    let served = |got: &Value| -> Value {
        let seasons = got["seasons"].as_array().unwrap().iter();
        seasons
            .map(|group| {
                let parts = group["parts"].as_array().map(Vec::len);
                json!([group["season"], group["parts_total"], group["bytes"], parts])
            })
            .collect()
    };
    let paths = |got: &Value| -> Value {
        let files = got["media_files"].as_array().unwrap().iter();
        files.map(|file| file["path"].clone()).collect()
    };

    let summaries = get(&[], false).await;
    assert_eq!(
        served(&summaries),
        json!([[1, 2, 100, null], [2, 1, 0, null], [3, 1, 0, null]]),
        "the replaced file is not counted"
    );
    assert_eq!(paths(&summaries), json!([]));
    assert_eq!(summaries["parts_out_all"], 3);
    assert!(summaries["want"].is_object());
    assert_eq!(summaries["jobs"], json!([]));

    let page = get(&[], true).await;
    assert_eq!(
        served(&page),
        json!([[1, 2, 100, 2], [2, 1, 0, 1], [3, 1, 0, null]]),
        "season 3 is all skipped"
    );
    assert_eq!(
        paths(&page),
        json!(["new.mkv"]),
        "the replaced file is not live"
    );

    let third = get(&[3], false).await;
    assert_eq!(served(&third), json!([[3, 1, 0, 1]]));
    assert_eq!(paths(&third), json!([]));
}

/// The Library card (`title_list`), the Title page's head and its season rows count
/// one way: unaired episodes left out, a wanted special counted once out, held or not,
/// an unwanted special only once held.
#[tokio::test]
async fn title_read_counts_as_title_list_and_its_seasons_add_up() {
    let rig = Rig::with(World::new(), hd(), |_| {});
    // A run across UTC midnight can fail: title_read reads today() again.
    let now = date::now_seconds();
    let day = |seconds: i64| date::timestamp(seconds)[..10].to_owned();
    let today = day(now);
    let yesterday = day(now - 86_400);
    let tomorrow = day(now + 86_400);
    let aired = move |season: u32, number: u32, air: &str| PartMetadata {
        season: Some(season),
        number: Some(number),
        name: None,
        release_dates: ReleaseDates {
            air: Some(air.to_owned()),
            ..ReleaseDates::default()
        },
        running_minutes: None,
        absolute: None,
        tvdb_id: None,
    };
    let metadata = TitleMetadata {
        ids: ExternalIds {
            tmdb_id: Some(95396),
            ..ExternalIds::default()
        },
        parts: vec![
            aired(1, 1, "2022-02-18"),
            aired(1, 2, &yesterday),
            aired(1, 3, &today),
            aired(1, 4, "2099-01-01"),
            aired(0, 1, "2021-12-01"),
            aired(0, 2, "2021-12-02"),
            aired(0, 3, "2021-12-03"),
            aired(0, 4, "2099-01-01"),
        ],
        status: Some(ShowStatus::Ended),
        ..TitleMetadata::new(Kind::Show, "Severance", Some(2022))
    };
    let scope = Scope {
        ..Scope::seasons([0, 1].into(), false)
    };
    let match_today = today.clone();
    let served = rig.engine.served();
    let (title_id, listed) = rig
        .store
        .call(move |connection| {
            let bus = EventBus::default();
            let want = want::add(
                connection,
                &bus,
                NewWant {
                    kind: Kind::Show,
                    name: "Severance".into(),
                    year: Some(2022),
                    ids: metadata.ids.clone(),
                    scope,
                    profile_id: ProfileId::new("hd"),
                },
                "local",
            )?;
            let want = want::match_title(
                connection,
                &bus,
                &want.id,
                &metadata,
                None,
                &match_today,
                bowerbird_core::date::now_seconds(),
                &want::adopts_nothing(),
                None,
            )?;
            for part in want::parts(connection, &want.title.id)? {
                if (part.season, part.number) == (Some(0), Some(3)) {
                    want::set_part_state(connection, &part.id, PartState::Skipped)?;
                }
                if matches!(
                    (part.season, part.number),
                    (Some(1), Some(1)) | (Some(0), Some(2))
                ) {
                    want::set_part_state(connection, &part.id, PartState::Available)?;
                }
            }
            let every = want::TitleFilter {
                held: None,
                limit: 10,
                ..want::TitleFilter::default()
            };
            Ok((
                want.title.id,
                want::titles(connection, &served, &every)?.titles,
            ))
        })
        .await
        .unwrap();

    let input = json!({"title_id": title_id, "held_or_wanted": true});
    let got = rig.call("title_read", input).await;
    for (field, value) in json!(listed[0]).as_object().unwrap() {
        assert_eq!(&got[field], value, "card and page agree on {field}");
    }
    assert_eq!(got["title"]["status"], "ended");

    // S1E1, S1E2 aired yesterday, the wanted S0E1 and the held S0E2; not S1E3 airing
    // today, the unwanted S0E3 or anything in 2099.
    assert_eq!(
        (&got["parts_out_all"], &got["parts_available"]),
        (&json!(4), &json!(2))
    );
    let seasons: Value = (got["seasons"].as_array().unwrap().iter())
        .map(|group| {
            json!([
                group["season"],
                group["parts_available"],
                group["parts_out_all"]
            ])
        })
        .collect();
    assert_eq!(seasons, json!([[0, 1, 2], [1, 1, 2]]));

    let s1 = &got["seasons"][1];
    assert_eq!(s1["parts_total"], 4);
    assert_eq!(
        (&s1["first_out_date"], &s1["last_out_date"]),
        (&json!("2022-02-19"), &json!("2099-01-02"))
    );
    let dated: Value = (s1["parts"].as_array().unwrap().iter())
        .map(|part| json!([part["out"], part["out_date"]]))
        .collect();
    assert_eq!(
        dated,
        json!([
            [true, "2022-02-19"],
            [true, today],
            [false, tomorrow],
            [false, "2099-01-02"],
        ]),
        "out the day after it airs"
    );
}

/// A Job, a Warning or an Event names a Want: its id finds the Title. Both ids or none is refused.
#[tokio::test]
async fn title_read_finds_a_title_by_its_want() {
    let rig = Rig::with(World::new(), hd(), |_| {});
    let (want, _) = rig
        .matched_film("Quillon", 2019, "hd", PartState::Missing, None)
        .await;
    let input = json!({"want_id": want.id});
    let got = rig.call("title_read", input.clone()).await;
    assert_eq!(got["title"]["id"], json!(want.title.id));
    assert_eq!(got["want"]["id"], json!(want.id));

    for input in [
        json!({}),
        json!({"want_id": want.id, "title_id": want.title.id}),
    ] {
        let refused = rig.try_call("title_read", input).await.unwrap_err();
        assert_eq!(refused.kind, ErrorKind::InvalidInput);
    }
}
