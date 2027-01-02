//! A show brought in from Sonarr through the engine: its one Want takes the done rule.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

use crate::common;

use std::sync::Arc;

use bowerbird_compare::import::{
    EpisodeMonitoring, FoundFile, SeasonMonitoring, ShowMonitoring, SourceItem, import_item,
};
use bowerbird_core::fake::FakeMetadataSource;
use bowerbird_core::id::{MediaPathId, ProfileId};
use bowerbird_core::plugin::{PartMetadata, ReleaseDates, ShowStatus, TitleMetadata};
use bowerbird_core::{ExternalIds, Kind, LibraryPath, PartNumber, WantState};
use bowerbird_titles::want;
use common::{Rig, World, levels};
use serde_json::json;

const TVDB: u64 = 900_021;

/// Lantern Bay, ended after two seasons of one episode each.
fn ended() -> Arc<FakeMetadataSource> {
    let episode = |season| PartMetadata {
        season: Some(season),
        number: Some(1),
        release_dates: ReleaseDates {
            air: Some("2020-03-01".into()),
            ..ReleaseDates::default()
        },
        ..PartMetadata::default()
    };
    Arc::new(FakeMetadataSource {
        titles: vec![TitleMetadata {
            status: Some(ShowStatus::Ended),
            ids: ExternalIds {
                tvdb_id: Some(TVDB),
                ..ExternalIds::default()
            },
            parts: vec![episode(1), episode(2)],
            ..TitleMetadata::new(Kind::Show, "Lantern Bay", Some(2019))
        }],
    })
}

/// As Sonarr lists it: monitored, new seasons too, every episode held.
fn sonarr_item() -> SourceItem {
    let season = |number| SeasonMonitoring {
        number,
        monitored: true,
        episodes: vec![EpisodeMonitoring {
            number: 1,
            monitored: true,
            has_file: true,
        }],
    };
    SourceItem {
        kind: Kind::Show,
        name: "Lantern Bay".into(),
        year: Some(2019),
        ids: ExternalIds {
            tvdb_id: Some(TVDB),
            ..ExternalIds::default()
        },
        monitored: true,
        show: Some(ShowMonitoring {
            seasons: vec![season(1), season(2)],
            follow: true,
            ended: false,
        }),
        files: Vec::new(),
        tags: Vec::new(),
        root_folder: None,
        folder: None,
        media_path_id: None,
        quality_profile: None,
    }
}

/// An imported, ended show held whole at the top Level is `available` once matched, and
/// keeps its one Want; nothing is searched.
#[tokio::test(start_paused = true)]
async fn an_imported_ended_complete_show_reads_done_after_its_match() {
    let world = World::new();
    let mut found = Vec::new();
    for season in [1, 2] {
        let path =
            format!("Lantern Bay/Season {season}/Lantern.Bay.S0{season}E01.1080p.WEB-DL-GROUP.mkv");
        let on_disk = world.path("films").join(&path);
        std::fs::create_dir_all(on_disk.parent().unwrap()).unwrap();
        std::fs::write(&on_disk, b"video").unwrap();
        found.push(FoundFile {
            media_path_id: MediaPathId::new("films"),
            path: LibraryPath::new(path),
            bytes: 5,
            episodes: vec![PartNumber { season, number: 1 }],
            read: Some(bowerbird_library::FileRead::unread()),
            imported_at: None,
            told: Default::default(),
            tracker: None,
        });
    }
    let brought = world
        .store
        .call(move |connection| {
            let transaction = connection.transaction()?;
            let profile_id = ProfileId::new("top");
            let brought = import_item(
                &transaction,
                &sonarr_item(),
                &found,
                &[],
                &profile_id,
                Some("local"),
            )?;
            transaction.commit()?;
            Ok(brought)
        })
        .await
        .unwrap();
    assert_eq!(brought.counts.wants_added, 1);

    let top = json!({ "top": levels(&["1080p", "720p"]) });
    let rig = Rig::with(world, top, |plugins| plugins.metadata_source = ended());
    rig.engine
        .pace_at(bowerbird_core::date::now_seconds())
        .await;
    rig.engine.tick().await.unwrap();

    let (wants, events) = rig
        .store
        .call(|connection| {
            let ids = ExternalIds {
                tvdb_id: Some(TVDB),
                ..ExternalIds::default()
            };
            let title = want::find(connection, Kind::Show, "-", None, &ids)?.unwrap();
            let held = want::of_title(connection, &title.id)?;
            let mut statement = connection
                .prepare("SELECT name FROM event WHERE json_extract(payload, '$.want') IS NOT NULL ORDER BY seq")?;
            let events: Vec<String> = statement
                .query_map([], |row| row.get(0))?
                .collect::<Result<_, _>>()?;
            Ok((held, events))
        })
        .await
        .unwrap();
    let held = wants.expect("the want stays");
    assert!(held.matched);
    assert_eq!(held.state, WantState::Available, "{held:?}");
    assert_eq!(events, ["title.requested", "title.completed"]);
    assert!(rig.taken().is_empty(), "nothing searched");
}
