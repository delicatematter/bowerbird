//! DEBUG is read by an agent chasing a fault (#1350): one Want from ask to placed writes
//! tens of lines, each about one thing it names, not one per Release judged.
#![allow(clippy::unwrap_used, reason = "tests")]

mod common;

use std::io;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use bowerbird_core::fake::{FakeFeed, FakeMetadataSource};
use bowerbird_core::id::ProfileId;
use bowerbird_core::plugin::{ClientDownloadId, DownloadFile, PartMetadata, ReleaseDates};
use bowerbird_core::plugin::{MetadataSource, TitleMetadata};
use bowerbird_core::{ExternalIds, Kind, PartState, Scope, WantState};
use bowerbird_engine::Plugins;
use bowerbird_wants::want::{self, NewWant};
use common::World;

/// The most DEBUG lines the run below may write: the pacers, the gathering, the Decide, each
/// Job step, the poll, the match, the verify and the placement.
const ASK_TO_PLACED: usize = 30;

/// Twenty Releases a search finds: judging them must not write a line each.
const FOUND: usize = 20;

#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<u8>>>);

impl io::Write for Log {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn dune() -> Arc<dyn MetadataSource> {
    Arc::new(FakeMetadataSource {
        titles: vec![TitleMetadata {
            kind: Kind::Film,
            status: None,
            name: "Dune".into(),
            year: Some(2021),
            ids: ExternalIds {
                tmdb_id: Some(438_631),
                ..ExternalIds::default()
            },
            parts: vec![PartMetadata {
                running_minutes: None,
                release_dates: ReleaseDates {
                    digital: Some("2000-01-01".into()),
                    ..ReleaseDates::default()
                },
                ..PartMetadata::default()
            }],
            poster: None,
            aliases: Vec::new(),
            original_name: None,
            overview: None,
            facts: Default::default(),
            orders: Vec::new(),
            language_names: Vec::new(),
        }],
    })
}

#[tokio::test]
async fn one_want_from_ask_to_placed_writes_tens_of_debug_lines() {
    let world = World::new();
    let mut found: Vec<_> = (0..FOUND)
        .map(|n| common::release_from("fake", &format!("Dune.2021.CAM-X{n}")))
        .collect();
    found.push(common::release_from("fake", "Dune.2021.1080p.WEB-DL-GROUP"));
    let plugins = Plugins {
        metadata_source: dune(),
        indexers: common::indexers(vec![("fake", FakeFeed::finding(found))]),
        profiles: common::profiles(serde_json::json!({
            "hd": {"levels": [{"resolution": "any"}], "choose_after": "0s"},
        })),
        ..world.plugins()
    };
    let engine = world.engine(world.settings(), plugins);
    let log = Log::default();
    let writer = log.clone();
    tracing::subscriber::set_global_default(
        tracing_subscriber::fmt()
            .with_env_filter("bowerbird=debug")
            .with_writer(move || writer.clone())
            .with_ansi(false)
            .finish(),
    )
    .unwrap();

    let bus = world.bus.clone();
    let asked = world
        .store
        .call(move |c| {
            let new = NewWant {
                kind: Kind::Film,
                name: "Dune".into(),
                year: Some(2021),
                ids: ExternalIds::default(),
                scope: Scope::default(),
                profile_id: ProfileId::new("hd"),
            };
            want::add(c, &bus, new, "local")
        })
        .await
        .unwrap();
    engine.pace_at(common::now()).await;
    engine.pace_at(common::now()).await;
    engine.tick().await.unwrap();
    world.placer.report(6_000_000_000);
    let files = vec![DownloadFile {
        path: PathBuf::from("/downloads/Dune/dune.mkv"),
        bytes: 6_000_000_000,
    }];
    world
        .client
        .complete(&ClientDownloadId::new("fake-1"), files);
    engine.tick().await.unwrap();
    let logged = String::from_utf8(log.0.lock().unwrap().clone()).unwrap();

    let id = asked.id.clone();
    let want = world.store.call(move |c| want::get(c, &id)).await.unwrap();
    assert_eq!(want.state, WantState::Available, "placed:\n{logged}");
    let title_id = want.title.id.clone();
    let parts = world
        .store
        .call(move |c| want::parts(c, &title_id))
        .await
        .unwrap();
    assert_eq!(parts[0].state, PartState::Available);

    let lines: Vec<&str> = logged
        .lines()
        .filter(|line| line.contains("DEBUG"))
        .collect();
    assert!(
        lines.len() <= ASK_TO_PLACED,
        "{} DEBUG lines from ask to placed:\n{logged}",
        lines.len()
    );
    // Every Job step and Decide names the Want, so one filter follows it.
    let want_field = format!("want_id={}", asked.id);
    let steps: Vec<&&str> = (lines.iter())
        .filter(|line| line.contains("Job step") || line.contains(" Decide "))
        .collect();
    assert!(steps.len() >= 4, "{logged}");
    for line in steps {
        assert!(line.contains(&want_field), "{line}");
    }
    assert!(
        logged.contains(&format!("ruled_out=no_level={FOUND}")),
        "{logged}"
    );
}
