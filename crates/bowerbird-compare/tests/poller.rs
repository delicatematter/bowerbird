//! The poller against the stand-in. Real sockets, so the wall clock: a paused one fires the
//! HTTP client's timeouts at once.
#![allow(clippy::unwrap_used, reason = "a failure should be loud")]

mod common;

use bowerbird_compare::{CompareRecord, ComparedPart, RecordKind};
use bowerbird_core::id::ProfileId;
use bowerbird_core::{ExternalIds, Kind, Nudge, WantState, date};
use bowerbird_import::ImportSource;
use bowerbird_secrets::{Plaintext, SecretName};
use bowerbird_store::Store;
use bowerbird_wants::want;
use common::{StandIn, World, at, since};

#[tokio::test]
async fn a_first_poll_keeps_every_record_once_and_a_second_keeps_no_duplicate() {
    let stand_in = StandIn::default();
    let url = stand_in.serve().await;
    let world = World::new();
    let mut poller = world.poller(Some(format!("{url}/sonarr")), Some(format!("{url}/radarr")));

    stand_in.set(1);
    let started = date::now_seconds();
    poller.round(1).await;
    let first = stand_in.asked();
    assert_eq!(first.len(), 2, "{first:?}");
    for (_, asked) in &first {
        let asked = at(asked);
        assert!(
            (started - 61..=started - 59).contains(&asked),
            "the first read starts a minute before it began: {first:?}"
        );
    }
    // 104 is a rename.
    assert_eq!(world.ids(ImportSource::Sonarr).await, [101, 102, 103]);
    assert_eq!(world.ids(ImportSource::Radarr).await, [201, 202]);

    stand_in.set(2);
    poller.round(2).await;
    assert_eq!(
        stand_in.asked(),
        [
            ("sonarr".to_owned(), since("2026-12-10T08:30:00Z")),
            ("radarr".to_owned(), since("2026-12-12T11:05:00Z")),
        ],
        "a minute before the newest record read"
    );
    // 107 is a file deleted by hand.
    assert_eq!(
        world.ids(ImportSource::Sonarr).await,
        [101, 102, 103, 105, 106]
    );
    assert_eq!(world.ids(ImportSource::Radarr).await, [201, 202, 203, 204]);

    let sonarr = world.kept(ImportSource::Sonarr).await;
    let episode = |number| ComparedPart::Episode {
        tvdb_id: 70001,
        season: 2,
        number,
    };
    assert_eq!(
        sonarr[0].1,
        CompareRecord {
            kind: RecordKind::Grabbed,
            at: at("2026-12-10T08:00:00Z"),
            release_name: "Quiet.Harbour.S02E01.1080p.WEB-DL.DDP5.1.H.264-GRP".into(),
            quality: Some("WEBDL-1080p".into()),
            part: episode(1),
            indexer: Some("Example Tracker (Prowlarr)".into()),
            guid: Some("https://tracker.example/torrents.php?id=5001&torrentid=60001".into()),
            download_url: Some(
                "http://prowlarr.example:9696/1/download?apikey=REDACTED&link=bWFkZS11cA&file=Quiet.Harbour.S02E01"
                    .into()
            ),
            info_url: Some("https://tracker.example/torrents.php?id=5001".into()),
            download_id: Some("DOWNLOAD000000000000000000000000000000A1".into()),
        }
    );
    let kinds: Vec<(RecordKind, &ComparedPart, i64)> = sonarr
        .iter()
        .map(|(_, r)| (r.kind, &r.part, r.at))
        .collect();
    assert_eq!(
        kinds,
        [
            (RecordKind::Grabbed, &episode(1), at("2026-12-10T08:00:00Z")),
            (
                RecordKind::Imported,
                &episode(1),
                at("2026-12-10T08:20:00Z")
            ),
            (RecordKind::Grabbed, &episode(2), at("2026-12-10T08:30:00Z")),
            (RecordKind::Failed, &episode(2), at("2026-12-10T09:10:00Z")),
            (RecordKind::Deleted, &episode(1), at("2026-12-11T02:00:00Z")),
        ]
    );
    assert_eq!(sonarr[2].1.download_url, None, "they send \"\" for none");
    let radarr = world.kept(ImportSource::Radarr).await;
    assert_eq!(radarr[0].1.part, ComparedPart::Film { tmdb_id: 910101 });
    assert_eq!(
        radarr[0].1.download_url.as_deref(),
        Some("https://other.example/download.php?id=777&passkey=REDACTED")
    );
}

#[tokio::test]
async fn a_saved_address_is_read_at_the_next_round() {
    let stand_in = StandIn::default();
    let url = stand_in.serve().await;
    let world = World::new();
    stand_in.set(1);
    let down = Some("http://127.0.0.1:1".to_owned());
    let (_dir, saved, mut poller) = world.saved_poller(None, down);
    poller.round(1).await;
    assert_eq!(world.ids(ImportSource::Radarr).await, Vec::<i64>::new());
    let address = serde_json::json!(format!("{url}/radarr"));
    bowerbird_settings::testing::save(&saved, serde_json::json!({"compare.radarr.url": address}));
    poller.round(2).await;
    assert_eq!(world.ids(ImportSource::Radarr).await, [201, 202]);
}

/// The Compare page re-reads on it.
#[tokio::test]
async fn a_poll_that_keeps_records_nudges_and_one_that_keeps_none_does_not() {
    let stand_in = StandIn::default();
    let url = stand_in.serve().await;
    let world = World::new();
    let mut nudges = world.bus.subscribe_nudges();
    let mut poller = world.poller(Some(format!("{url}/sonarr")), None);

    stand_in.set(1);
    poller.round(1).await;
    assert_eq!(nudges.try_recv().unwrap(), Nudge::Compare);
    poller.round(2).await;
    let after: Vec<Nudge> = std::iter::from_fn(|| nudges.try_recv().ok()).collect();
    assert!(!after.contains(&Nudge::Compare), "nothing new: {after:?}");
}

/// A build stopped after reading Sonarr and before Radarr answered; the next goes on from
/// where each was.
#[tokio::test]
async fn a_restart_mid_read_goes_on_from_where_each_source_was() {
    let stand_in = StandIn::default();
    let url = stand_in.serve().await;
    let world = World::new();
    stand_in.set(1);
    let down = Some("http://127.0.0.1:1".to_owned());
    world
        .poller(Some(format!("{url}/sonarr")), down)
        .round(1)
        .await;
    assert_eq!(world.ids(ImportSource::Sonarr).await, [101, 102, 103]);
    assert_eq!(world.ids(ImportSource::Radarr).await, Vec::<i64>::new());
    let radarr_from = world.read_to(ImportSource::Radarr).await;
    stand_in.asked();

    stand_in.set(2);
    let mut next = world.poller(Some(format!("{url}/sonarr")), Some(format!("{url}/radarr")));
    next.round(1).await;
    assert_eq!(
        stand_in.asked(),
        [
            ("sonarr".to_owned(), since("2026-12-10T08:30:00Z")),
            ("radarr".to_owned(), date::timestamp(radarr_from - 60)),
        ],
        "Sonarr from its newest record, Radarr from when reading it first began"
    );
    assert_eq!(
        world.ids(ImportSource::Sonarr).await,
        [101, 102, 103, 105, 106]
    );
    assert_eq!(world.ids(ImportSource::Radarr).await, [202, 203, 204]);
}

async fn want_of(
    store: &Store,
    name: &'static str,
    year: u16,
    tmdb_id: u64,
) -> Option<(WantState, Option<ProfileId>)> {
    store
        .call(move |c| {
            let ids = ExternalIds {
                tmdb_id: Some(tmdb_id),
                ..ExternalIds::default()
            };
            let Some(title) = want::find(c, Kind::Film, name, Some(year), &ids)? else {
                return Ok(None);
            };
            let want = want::of_title(c, &title.id)?;
            Ok(want.map(|want| (want.state, title.profile_id)))
        })
        .await
        .unwrap()
}

#[tokio::test]
async fn the_hourly_import_gives_a_new_film_its_want_and_keeps_a_persons_changes() {
    let stand_in = StandIn::default();
    let url = stand_in.serve().await;
    let world = World::new();
    let mut poller = world.poller(Some(format!("{url}/sonarr")), Some(format!("{url}/radarr")));
    stand_in.set(1);
    poller.round(0).await;
    for (name, year, id) in [("Lantern Bay", 2025, 910001), ("Copper Hill", 2023, 910003)] {
        assert!(
            want_of(&world.store, name, year, id).await.is_some(),
            "{name}"
        );
    }

    // A person gives Lantern Bay another Profile and cancels Copper Hill.
    let bus = world.bus.clone();
    world
        .store
        .call(move |c| {
            let ids = |tmdb_id| ExternalIds {
                tmdb_id: Some(tmdb_id),
                ..ExternalIds::default()
            };
            let lantern =
                want::find(c, Kind::Film, "Lantern Bay", Some(2025), &ids(910001))?.unwrap();
            let change = want::TitleChange {
                profile_id: Some(ProfileId::new("1080p")),
                ..want::TitleChange::default()
            };
            want::set_title_in(c, &lantern.id, &change)?;
            let copper =
                want::find(c, Kind::Film, "Copper Hill", Some(2023), &ids(910003))?.unwrap();
            let copper = want::of_title(c, &copper.id)?.unwrap();
            want::cancel(c, &bus, &copper.id, "user_a")?;
            Ok(())
        })
        .await
        .unwrap();

    stand_in.set(2);
    for round in 1..bowerbird_compare::IMPORT_EVERY {
        poller.round(round).await;
    }
    assert_eq!(
        want_of(&world.store, "Salt Road", 2026, 910004).await,
        None,
        "not before the hour"
    );
    poller.round(bowerbird_compare::IMPORT_EVERY).await;
    let salt_road = want_of(&world.store, "Salt Road", 2026, 910004).await;
    assert!(salt_road.is_some(), "the next hourly run gives it its Want");
    assert_eq!(
        want_of(&world.store, "Lantern Bay", 2025, 910001)
            .await
            .unwrap()
            .1,
        Some(ProfileId::new("1080p")),
        "a person's Profile stands"
    );
    assert_eq!(
        want_of(&world.store, "Copper Hill", 2023, 910003)
            .await
            .unwrap()
            .0,
        WantState::Cancelled,
        "a cancelled Want stays cancelled"
    );
}

/// #1240: the Import runs as soon as a stored connection answers, not at the hour.
#[tokio::test]
async fn a_source_that_answers_late_is_imported_at_once() {
    let stand_in = StandIn::default();
    let url = stand_in.serve().await;
    let world = World::new();
    let name = SecretName::try_new("compare.radarr.api_key").unwrap();
    let key = |key: &str| Plaintext::new(key.to_owned());
    world
        .secrets
        .set(name.clone(), key("refused"))
        .await
        .unwrap();
    let mut poller = world.poller(Some(format!("{url}/sonarr")), Some(format!("{url}/radarr")));
    stand_in.set(1);
    poller.round(0).await;
    assert_eq!(
        want_of(&world.store, "Lantern Bay", 2025, 910001).await,
        None
    );

    world.secrets.set(name, key(common::KEY)).await.unwrap();
    poller.round(1).await;
    assert!(
        want_of(&world.store, "Lantern Bay", 2025, 910001)
            .await
            .is_some()
    );
}
