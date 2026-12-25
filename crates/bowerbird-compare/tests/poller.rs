//! The poller against the stand-in. Real sockets, so the wall clock: a paused one fires the
//! HTTP client's timeouts at once.
#![allow(clippy::unwrap_used, reason = "a failure should be loud")]

use crate::common;

use bowerbird_compare::import::ImportSource;
use bowerbird_compare::{CompareRecord, ComparedPart, GrabbedFrom, LinkHash, RecordKind};
use bowerbird_core::id::ProfileId;
use bowerbird_core::store::Store;
use bowerbird_core::{ExternalIds, Kind, Nudge, WantState, date};
use bowerbird_secrets::{Plaintext, SecretName};
use bowerbird_wants::want;
use common::{StandIn, World, at, since};
use serde_json::{Value, json};

const READ_BACK: i64 = 30 * 86_400;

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
            (started - READ_BACK - 1..=started - READ_BACK + 1).contains(&asked),
            "the first read starts 30 days back: {first:?}"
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
            bytes: Some(1_500_000_000),
            part: episode(1),
            indexer: Some("Example Tracker (Prowlarr)".into()),
            guid: Some(LinkHash::of(
                "https://tracker.example/torrents.php?id=5001&torrentid=60001",
            )),
            info_url: Some(LinkHash::of("https://tracker.example/torrents.php?id=5001",)),
            download_id: Some("DOWNLOAD000000000000000000000000000000A1".into()),
            grabbed_from: Some(GrabbedFrom::Feed),
            score: Some(35),
        }
    );
    let from: Vec<_> = sonarr.iter().map(|(_, r)| r.grabbed_from).collect();
    assert_eq!(
        from,
        [
            Some(GrabbedFrom::Feed),
            None,
            Some(GrabbedFrom::Pick),
            None,
            None
        ],
        "a grab's only"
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
    let radarr = world.kept(ImportSource::Radarr).await;
    assert_eq!(radarr[0].1.part, ComparedPart::Film { tmdb_id: 910101 });
}

#[tokio::test]
async fn a_saved_address_is_read_at_the_next_round() {
    let stand_in = StandIn::default();
    let url = stand_in.serve().await;
    let world = World::new();
    stand_in.set(1);
    let down = Some(format!("http://{}", bowerbird_http::testing::REFUSING));
    let (_dir, saved, mut poller) = world.saved_poller(None, down);
    poller.round(1).await;
    assert_eq!(world.ids(ImportSource::Radarr).await, Vec::<i64>::new());
    let address = serde_json::json!(format!("{url}/radarr"));
    bowerbird_settings::testing::save(&saved, serde_json::json!({"compare.radarr.url": address}));
    poller.round(2).await;
    assert_eq!(world.ids(ImportSource::Radarr).await, [201, 202]);
}

/// A quiet night and a reader that stopped read differently.
#[tokio::test]
async fn compare_list_serves_how_far_each_source_is_read_and_which_is_late() {
    let stand_in = StandIn::default();
    let url = stand_in.serve().await;
    let world = World::new();
    let sonarr = Some(format!("{url}/sonarr"));
    let radarr = Some(format!("{url}/radarr"));
    let mut poller = world.poller(sonarr.clone(), radarr.clone());
    let read = async || world.compare_list(sonarr.clone(), radarr.clone()).await["reads"].clone();
    let unread = json!({"read_at": null, "read_to": null, "late": false});
    assert_eq!(read().await, json!({"sonarr": unread, "radarr": unread}));

    stand_in.set(1);
    let started = date::now_seconds();
    poller.round(1).await;
    let first = read().await;
    for source in ["sonarr", "radarr"] {
        let read_at = at(first[source]["read_at"].as_str().unwrap());
        assert!(read_at >= started, "{first}");
        assert_eq!(first[source]["late"], false);
    }
    assert_eq!(first["sonarr"]["read_to"], "2026-12-10T08:30:00Z");
    assert_eq!(first["radarr"]["read_to"], "2026-12-12T11:05:00Z");

    let name = SecretName::try_new("compare.radarr.api_key").unwrap();
    let refused = Plaintext::new("refused".to_owned());
    world.secrets.set(name, refused).await.unwrap();
    stand_in.set(2);
    poller.round(2).await;
    let second = read().await;
    assert_eq!(
        second["radarr"], first["radarr"],
        "a refused read keeps its times"
    );
    assert_eq!(second["sonarr"]["read_to"], "2026-12-11T03:00:00Z");

    // Two polls and a minute pass with no answer from Radarr.
    world
        .back_date("UPDATE compare_last_read SET read_at = ?1 WHERE source = 'radarr'")
        .await;
    poller.round(3).await;
    let third = read().await;
    assert_eq!(third["radarr"]["late"], true, "{third}");
    assert_eq!(third["sonarr"]["late"], false, "{third}");
}

/// A source that has never answered is late from when its first poll began.
#[tokio::test]
async fn a_source_that_never_answered_is_late_from_its_first_poll() {
    let world = World::new();
    let down = Some(format!("http://{}", bowerbird_http::testing::REFUSING));
    world.poller(None, down.clone()).round(1).await;
    let list = world.compare_list(None, down.clone()).await;
    assert_eq!(list["reads"]["sonarr"], Value::Null, "not stored");
    assert_eq!(list["reads"]["radarr"]["read_at"], Value::Null);
    assert_eq!(list["reads"]["radarr"]["late"], false, "{list}");

    world
        .back_date("UPDATE compare_read SET read_to = ?1")
        .await;
    let list = world.compare_list(None, down).await;
    assert_eq!(list["reads"]["radarr"]["late"], true, "{list}");
}

/// The Compare page re-reads on it, so its last read and Late follow a quiet night too.
#[tokio::test]
async fn every_poll_nudges_whether_it_keeps_records_keeps_none_or_fails() {
    let stand_in = StandIn::default();
    let url = stand_in.serve().await;
    let world = World::new();
    let mut nudges = world.bus.subscribe_nudges();
    let compare_nudges = |nudges: &mut tokio::sync::broadcast::Receiver<Nudge>| {
        std::iter::from_fn(|| nudges.try_recv().ok())
            .filter(|nudge| *nudge == Nudge::Compare)
            .count()
    };
    let mut poller = world.poller(Some(format!("{url}/sonarr")), None);

    stand_in.set(1);
    poller.round(1).await;
    assert_eq!(compare_nudges(&mut nudges), 1, "kept records");
    poller.round(2).await;
    assert_eq!(compare_nudges(&mut nudges), 1, "kept none");
    let down = Some(format!("http://{}", bowerbird_http::testing::REFUSING));
    world.poller(down, None).round(3).await;
    assert_eq!(compare_nudges(&mut nudges), 1, "failed");
}

/// A build stopped after reading Sonarr and before Radarr answered; the next goes on from
/// where each was.
#[tokio::test]
async fn a_restart_mid_read_goes_on_from_where_each_source_was() {
    let stand_in = StandIn::default();
    let url = stand_in.serve().await;
    let world = World::new();
    stand_in.set(1);
    let down = Some(format!("http://{}", bowerbird_http::testing::REFUSING));
    world
        .poller(Some(format!("{url}/sonarr")), down)
        .round(1)
        .await;
    assert_eq!(world.ids(ImportSource::Sonarr).await, [101, 102, 103]);
    assert_eq!(world.ids(ImportSource::Radarr).await, Vec::<i64>::new());
    stand_in.asked();

    stand_in.set(2);
    let mut next = world.poller(Some(format!("{url}/sonarr")), Some(format!("{url}/radarr")));
    let started = date::now_seconds();
    next.round(1).await;
    let asked = stand_in.asked();
    assert_eq!(
        asked[0],
        ("sonarr".to_owned(), since("2026-12-10T08:30:00Z")),
        "Sonarr from its newest record"
    );
    let radarr_from = at(&asked[1].1);
    assert!(
        (started - READ_BACK - 1..=started - READ_BACK + 1).contains(&radarr_from),
        "Radarr, never answered, from 30 days back: {asked:?}"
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
    let dir = tempfile::tempdir().unwrap();
    let world = World::with_media_path(Some(dir.path().join("films")));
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
                profile_id: Some(ProfileId::new("1080p-compressed")),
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

    // And confirms a Profile for a quality profile at an Import of their own.
    let input = serde_json::from_value(json!({
        "radarr_url": format!("{url}/radarr"), "radarr_api_key": common::KEY,
        "radarr_profiles": {"Kept As It Is": "1080p-lossless"},
    }));
    world.importer.run(input.unwrap()).await.unwrap();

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
    assert_eq!(
        salt_road.expect("the next hourly run gives it its Want").1,
        Some(ProfileId::new("1080p-lossless")),
        "the Profile confirmed for its quality profile"
    );
    assert_eq!(
        want_of(&world.store, "Lantern Bay", 2025, 910001)
            .await
            .unwrap()
            .1,
        Some(ProfileId::new("1080p-compressed")),
        "a person's Profile stands"
    );
    assert_eq!(
        want_of(&world.store, "Copper Hill", 2023, 910003)
            .await
            .unwrap()
            .0,
        WantState::Canceled,
        "a canceled Want stays canceled"
    );
}

/// Setup in Shadow goes on from its Import step without an import: what was picked there is kept
/// with no Media path yet too, and the first import Shadow runs by itself reads it.
#[tokio::test]
async fn what_setup_picked_without_an_import_is_what_shadow_imports_by() {
    let stand_in = StandIn::default();
    let url = stand_in.serve().await;
    let dir = tempfile::tempdir().unwrap();
    let picked = |folders: Value| {
        json!({
            "radarr_url": format!("{url}/radarr"), "radarr_api_key": common::KEY,
            "radarr_profiles": {"Kept As It Is": "1080p-lossless"},
            "radarr_root_folders": folders, "keep_only": true,
        })
    };
    World::new().import_run(picked(json!({}))).await;

    let world = World::with_media_path(Some(dir.path().join("films")));
    let answer = world
        .import_run(picked(json!({"/elsewhere": "films"})))
        .await;
    assert_eq!(answer["started_at"], Value::Null, "nothing ran: {answer}");
    let folders = world.store.call(|c| {
        let mut kept = c.prepare("SELECT folder, media_path_id FROM import_root_folder")?;
        let rows = kept.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
        Ok(rows.collect::<Result<Vec<(String, String)>, _>>()?)
    });
    assert_eq!(
        folders.await.unwrap(),
        [("/elsewhere".to_owned(), "films".to_owned())]
    );

    stand_in.set(2);
    let mut poller = world.poller(None, Some(format!("{url}/radarr")));
    poller.round(0).await;
    let salt_road = want_of(&world.store, "Salt Road", 2026, 910004).await;
    assert_eq!(
        salt_road.expect("imported").1,
        Some(ProfileId::new("1080p-lossless"))
    );
}

/// The Import runs as soon as a stored connection answers, not at the hour.
#[tokio::test]
async fn a_source_that_answers_late_is_imported_at_once() {
    let stand_in = StandIn::default();
    let url = stand_in.serve().await;
    let dir = tempfile::tempdir().unwrap();
    let world = World::with_media_path(Some(dir.path().join("films")));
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

/// A row only Bowerbird chose on says why their side chose nothing: whether it wants
/// better for that film.
#[tokio::test]
async fn the_hourly_import_keeps_each_files_cutoff_and_a_whole_read_drops_a_file_gone() {
    let stand_in = StandIn::default();
    let url = stand_in.serve().await;
    let dir = tempfile::tempdir().unwrap();
    let world = World::with_media_path(Some(dir.path().join("films")));
    let radarr = Some(format!("{url}/radarr"));
    for (name, tmdb_id) in [
        ("Lantern Bay", 910001),
        ("Quiet Field", 910002),
        ("Copper Hill", 910003),
    ] {
        let release = format!("{}.1080p.WEB-DL-GRP", name.replace(' ', "."));
        world.shadowed_film(name, tmdb_id, &release).await;
    }
    world.feed_read().await;
    let mut poller = world.poller(None, radarr.clone());

    stand_in.set(3);
    poller.round(1).await;
    let list = world.compare_list(None, radarr.clone()).await;
    assert_eq!(
        cutoffs(&list),
        [
            ("Copper Hill".to_owned(), "no_file".to_owned()),
            ("Lantern Bay".to_owned(), "met".to_owned()),
            ("Quiet Field".to_owned(), "not_met".to_owned()),
        ]
    );

    stand_in.set(4);
    poller.round(bowerbird_compare::IMPORT_EVERY).await;
    let list = world.compare_list(None, radarr.clone()).await;
    assert_eq!(
        cutoffs(&list),
        [
            ("Copper Hill".to_owned(), "no_file".to_owned()),
            ("Lantern Bay".to_owned(), "no_file".to_owned()),
            ("Quiet Field".to_owned(), "met".to_owned()),
        ],
        "a file they deleted reads no file"
    );
    let list = world.compare_list(None, None).await;
    assert_eq!(
        list["items"][0]["theirs"]["nothing"], "not_connected",
        "with Radarr not stored"
    );
}

/// Each row's name and their cutoff word, by name.
fn cutoffs(list: &Value) -> Vec<(String, String)> {
    let rows = list["items"].as_array().unwrap().iter();
    let mut rows: Vec<(String, String)> = rows
        .map(|row| {
            let word = row["theirs"]["nothing"].as_str().unwrap_or("-");
            (row["name"].as_str().unwrap().to_owned(), word.to_owned())
        })
        .collect();
    rows.sort();
    rows
}

/// A source with no last read is read back 30 days. Every record is kept once, and
/// one kept without its size gains it.
#[tokio::test]
async fn a_source_with_no_last_read_is_read_back_and_a_kept_record_gains_its_size() {
    let stand_in = StandIn::default();
    let url = stand_in.serve().await;
    let world = World::new();
    let mut poller = world.poller(Some(format!("{url}/sonarr")), None);
    stand_in.set(1);
    poller.round(1).await;
    stand_in.asked();
    // Its last read cleared by hand, its records kept without a size.
    world
        .store
        .call(|c| {
            c.execute("DELETE FROM compare_last_read", [])?;
            c.execute(
                "UPDATE compare_record SET body = json_remove(body, '$.bytes')",
                [],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    assert_eq!(world.kept(ImportSource::Sonarr).await[0].1.bytes, None);

    let started = date::now_seconds();
    poller.round(2).await;
    let asked = at(&stand_in.asked()[0].1);
    assert!(
        (started - READ_BACK - 1..=started - READ_BACK + 1).contains(&asked),
        "read back 30 days"
    );
    assert_eq!(world.ids(ImportSource::Sonarr).await, [101, 102, 103]);
    let kept = world.kept(ImportSource::Sonarr).await;
    assert_eq!(kept[0].1.bytes, Some(1_500_000_000), "gained its size");

    stand_in.set(2);
    poller.round(3).await;
    assert_eq!(
        stand_in.asked(),
        [("sonarr".to_owned(), since("2026-12-10T08:30:00Z"))],
        "once: then from the newest record"
    );
    assert_eq!(
        world.ids(ImportSource::Sonarr).await,
        [101, 102, 103, 105, 106]
    );
}

/// Right after setup: their grabs from before Bowerbird could judge them are no rows. A source is
/// compared once its import is in, a Feed was read and no scan is left. A search of what is
/// missing holds back only its own Parts (`compare_list`).
#[tokio::test]
async fn compare_begins_once_the_import_is_in_and_a_feed_is_read() {
    let stand_in = StandIn::default();
    let url = stand_in.serve().await;
    let dir = tempfile::tempdir().unwrap();
    let radarr = Some(format!("{url}/radarr"));
    let search = json!({"kind": "title.search_missing", "title_id": "title_0VdiXxKILCbPcajs5"});
    let scan = json!({"kind": "media_path.scan", "media_path_id": "films"});
    // The case, a Media path to import into, a Feed read, a Task still queued.
    for (case, path, feed, queued, compared) in [
        ("the import was refused", false, true, None, false),
        ("no Feed read", true, false, None, false),
        (
            "a search of what is missing waits",
            true,
            true,
            Some(search),
            true,
        ),
        ("a scan waits", true, true, Some(scan), false),
        ("all done", true, true, None, true),
    ] {
        let world = match path {
            true => World::with_media_path(Some(dir.path().join("films"))),
            false => World::new(),
        };
        if feed {
            world.feed_read().await;
        }
        if let Some(change) = queued {
            let body = json!({
                "id": "task_0VdydslcM5axCbP2E", "state": "queued", "by": "bowerbird",
                "change": change, "queued_at": "2026-12-16T14:49:28Z",
            })
            .to_string();
            let queue = move |c: &mut rusqlite::Connection| {
                let run = "task_0VdydslcM5axCbP2E";
                c.execute(
                    "INSERT INTO task (id, run, body) VALUES (?1, ?1, ?2)",
                    (run, body),
                )?;
                c.execute(
                    "INSERT INTO task_counts VALUES (?1, 1, 0, 0, 0, 0, NULL)",
                    [run],
                )?;
                Ok(())
            };
            world.store.call(queue).await.unwrap();
        }
        stand_in.set(1);
        world.poller(None, radarr.clone()).round(0).await;

        let input = json!({"since": "2026-12-01T00:00:00Z"});
        let list = world.compare_list_with(None, radarr.clone(), input).await;
        assert_eq!(world.ids(ImportSource::Radarr).await, [201, 202], "{case}");
        assert_eq!(list["total"], 0, "{case}: {list}");
        assert_eq!(
            list["counts"],
            json!({"matched": 0, "differed": 0}),
            "{case}"
        );
        assert_eq!(
            world.compares(ImportSource::Radarr).await,
            compared,
            "{case}"
        );
    }
}
