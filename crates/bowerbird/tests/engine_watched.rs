//! BEHAVIORS.md 8.44 and 8.46: a pass over a stand-in Jellyfin's and
//! Plex's watch history, stored as `watch_sync` stores it, and what `title_list` and
//! `title_read` serve of it. The stand-in answers from `fixtures/engine_watched/hand-written/jellyfin` and
//! `fixtures/engine_watched/hand-written/plex`.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

use crate::engine_common as common;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use axum::http::StatusCode;
use axum::response::IntoResponse as _;
use bowerbird::events::{JellyfinSink, Outlets, PlexServer};
use bowerbird_core::id::{JellyfinSinkId, PlexServerId, TitleId, UserId};
use bowerbird_core::plugin::ShowStatus;
use bowerbird_core::{CallContext, Caller, PartState, Registry};
use bowerbird_http::HttpClient;
use bowerbird_http::testing::{Answer, Call, replay};
use bowerbird_wants::want;
use common::World;
use serde_json::{Value, json};
use tokio::sync::watch;

const KEY: &str = "made-up-key";

/// The stand-in: each call answered from its fixture, every path and query kept.
async fn stand_in() -> (String, Arc<Mutex<Vec<String>>>) {
    let calls: Arc<Mutex<Vec<String>>> = Arc::default();
    let answer = {
        let calls = Arc::clone(&calls);
        move |call: &Call| {
            let mut query: Vec<String> = (call.query.iter())
                .map(|(key, value)| format!("{key}={value}"))
                .collect();
            query.sort();
            calls
                .lock()
                .unwrap()
                .push(format!("{} {}", call.path, query.join("&")));
            let header = |name| (call.headers.get(name)).and_then(|value| value.to_str().ok());
            if let Some(path) = call.path.strip_prefix("/plex/") {
                if header("x-plex-token") != Some(KEY) {
                    return Answer::Made(StatusCode::UNAUTHORIZED.into_response());
                }
                let name = match call.query.get("X-Plex-Container-Start") {
                    Some(start) if call.query.get("type").is_some_and(|t| t == "2") => {
                        format!("plex/{}-{start}.json", path.replace("/all", "/shows"))
                    }
                    Some(start) => format!("plex/{path}-{start}.json"),
                    None => format!("plex/{path}.json"),
                };
                return Answer::Recorded(name, StatusCode::OK);
            }
            if header("authorization") != Some(&format!("MediaBrowser Token=\"{KEY}\"")) {
                return Answer::Made(StatusCode::UNAUTHORIZED.into_response());
            }
            let user = call.query.get("userId").cloned().unwrap_or_default();
            let name = match call.path.as_str() {
                "/jellyfin/Users" => "jellyfin/Users.json".to_owned(),
                "/jellyfin/Items" if call.query.contains_key("Ids") => {
                    format!("jellyfin/Items/shows-{user}.json")
                }
                "/jellyfin/Items" => {
                    let start = call.query.get("StartIndex").cloned().unwrap_or_default();
                    match call.query.get("Filters").map(String::as_str) {
                        Some("IsPlayed") => format!("jellyfin/Items/played-{user}-{start}.json"),
                        Some(_) => format!("jellyfin/Items/begun-{user}-{start}.json"),
                        None => format!("jellyfin/Items/held-{start}.json"),
                    }
                }
                _ => String::new(),
            };
            Answer::Recorded(name, StatusCode::OK)
        }
    };
    let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/engine_watched/hand-written");
    let base = replay(fixtures, answer).await.unwrap();
    (format!("{base}/"), calls)
}

struct Synced {
    world: World,
    registry: Registry,
    outlets: Outlets,
    calls: Arc<Mutex<Vec<String>>>,
    sinks: watch::Sender<Arc<BTreeMap<JellyfinSinkId, JellyfinSink>>>,
    _secrets: tempfile::TempDir,
}

/// The Library of the fixtures: two films and a show the player holds, two films it does
/// not, a Jellyfin connection with `sync_watch_data` as `sync` says, and a Plex as `plex` does.
async fn library(sync: bool, plex: bool) -> (Synced, BTreeMap<&'static str, TitleId>) {
    let world = World::new();
    let profiles = common::profiles(json!({"any": {"levels": [{ "resolution": "1080p" }]}}));
    let plugins = bowerbird_engine::Plugins {
        profiles: profiles.clone(),
        ..world.plugins()
    };
    let engine = world.engine(world.settings(), plugins);
    let registry = world.registry_with(&profiles, &engine);
    let mut ids = BTreeMap::new();
    for (name, year, set) in [
        ("Glass Harbor", 2011, Some(("tmdb_id", json!(7101)))),
        (
            "Paper Moon Road",
            1999,
            Some(("imdb_id", json!("tt7100002"))),
        ),
        ("Copper Fields", 2019, Some(("tmdb_id", json!(7103)))),
        // Named as a played item, holding no id: never matched by its name.
        ("Night Ferry", 2003, None),
    ] {
        let (want, part_id) = world
            .matched_film(name, year, "any", PartState::Available, None)
            .await;
        let title_id = want.title.id.clone();
        world
            .store
            .call(move |c| {
                if let Some((key, value)) = set {
                    c.execute(
                        &format!(
                            "UPDATE title SET body = json_set(body, '$.ids.{key}', json(?2))
                             WHERE id = ?1"
                        ),
                        (&title_id, value.to_string()),
                    )?;
                }
                common::hold(c, &part_id, "films", &format!("{name}/a.mkv"), 1, "{}")?;
                Ok(())
            })
            .await
            .unwrap();
        ids.insert(name, want.title.id);
    }
    // Four episodes, three held: the third played is not held, the fourth held is unplayed.
    let show = common::show(
        "Tin Lighthouse",
        7201,
        ShowStatus::Continuing,
        &[1, 2, 3, 4].map(|n| (1, n, "2026-01-01")),
    );
    let show_id = world.wanted_show(&show, "any").await;
    let title_id = show_id.clone();
    world
        .store
        .call(move |c| {
            for part in want::parts(c, &title_id)? {
                if part.number != Some(3) {
                    let path = format!("Tin Lighthouse/{}.mkv", part.id);
                    common::hold(c, &part.id, "films", &path, 1, "{}")?;
                }
            }
            Ok(())
        })
        .await
        .unwrap();
    ids.insert("Tin Lighthouse", show_id);

    let (url, calls) = stand_in().await;
    let (secrets_dir, secrets) =
        bowerbird_secrets::testing::secrets_with(&[("jellyfin.home", KEY), ("plex.den", KEY)]);
    let sinks: BTreeMap<JellyfinSinkId, JellyfinSink> = serde_json::from_value(json!({"home": {
        "url": format!("{url}jellyfin"),
        "api_key": "jellyfin.home",
        "sync_watch_data": sync,
    }}))
    .unwrap();
    let servers: BTreeMap<PlexServerId, PlexServer> = serde_json::from_value(json!({"den": {
        "url": format!("{url}plex"),
        "token": "plex.den",
        "sync_watch_data": plex,
    }}))
    .unwrap();
    let (sinks_sender, sinks) = watch::channel(Arc::new(sinks));
    let outlets = Outlets::new(
        sinks,
        watch::channel(Arc::new(servers)).1,
        world.store.clone(),
        world.bus.clone(),
        HttpClient::new().unwrap(),
        secrets,
    );
    let synced = Synced {
        world,
        registry,
        outlets,
        calls,
        sinks: sinks_sender,
        _secrets: secrets_dir,
    };
    (synced, ids)
}

impl Synced {
    /// One `watch_sync` pass: what the Schedule's work does. `None`: no player syncs, and
    /// the empty history stored cleared the table.
    async fn pass(&self) -> Option<bowerbird_wants::watched::Stored> {
        let history = self.outlets.watch_history().await.unwrap();
        let syncing = history.is_some();
        let history = history.unwrap_or_default();
        let stored = (self.world.store)
            .call(move |c| bowerbird_wants::watched::store(c, &history))
            .await
            .unwrap();
        syncing.then_some(stored)
    }

    async fn watched(&self, id: &TitleId) -> Value {
        let got = self.call("title_read", json!({"title_id": id})).await;
        got["watched"].clone()
    }

    async fn call(&self, name: &str, input: Value) -> Value {
        let context = CallContext {
            caller: Caller::User(UserId::generate()),
        };
        self.registry.call(context, name, input).await.unwrap()
    }

    /// The names `title_list` answers for `input`, in its order.
    async fn names(&self, input: Value) -> Vec<String> {
        let listed = self.call("title_list", input).await;
        (listed["items"].as_array().unwrap().iter())
            .map(|item| item["title"]["name"].as_str().unwrap().to_owned())
            .collect()
    }
}

#[tokio::test]
async fn a_pass_stores_each_titles_last_watch_and_how_much_was_watched() {
    let (synced, ids) = library(true, false).await;
    let stored = synced.pass().await.unwrap();
    assert_eq!((stored.titles, stored.changed), (3, true));

    // The second user's later play wins over the first's.
    assert_eq!(
        synced.watched(&ids["Glass Harbor"]).await,
        json!({"at": "2026-12-01T20:00:00Z", "parts": 1})
    );
    assert_eq!(
        synced.watched(&ids["Paper Moon Road"]).await,
        json!({"at": null, "parts": 1}),
        "marked played with no play"
    );
    // Two of the three held episodes were played; the latest play is of one not held.
    assert_eq!(
        synced.watched(&ids["Tin Lighthouse"]).await,
        json!({"at": "2026-12-10T22:00:00Z", "parts": 2})
    );
    assert_eq!(synced.watched(&ids["Copper Fields"]).await, Value::Null);
    assert_eq!(
        synced.watched(&ids["Night Ferry"]).await,
        Value::Null,
        "a played item no Title's ids match is left alone"
    );

    assert_eq!(
        synced.names(json!({"sort": "watched"})).await,
        [
            "Tin Lighthouse",
            "Glass Harbor",
            "Paper Moon Road",
            "Copper Fields",
            "Night Ferry"
        ]
    );
    assert_eq!(
        synced.names(json!({"unwatched": true})).await,
        ["Copper Fields", "Night Ferry"]
    );
    let again = synced.pass().await.unwrap();
    assert!(!again.changed, "the same history changes nothing");

    let mut calls = synced.calls.lock().unwrap().clone();
    calls.sort();
    calls.dedup();
    assert_eq!(
        calls.len(),
        9,
        "users, three pages played, two begun, two show reads, one of all held: {calls:#?}"
    );
}

#[tokio::test]
async fn with_the_switch_off_a_pass_reads_nothing() {
    let (synced, ids) = library(false, false).await;
    assert_eq!(synced.pass().await, None);
    assert_eq!(synced.calls.lock().unwrap().len(), 0, "no call to Jellyfin");
    let got = synced
        .call("title_read", json!({"title_id": ids["Glass Harbor"]}))
        .await;
    assert_eq!(got["watched"], Value::Null);
}

/// The switch turned off after a pass: the next pass clears what it stored.
#[tokio::test]
async fn a_pass_after_the_switch_goes_off_clears_the_watch_data() {
    let (synced, ids) = library(true, false).await;
    synced.pass().await.unwrap();
    assert_ne!(synced.watched(&ids["Glass Harbor"]).await, Value::Null);
    synced.sinks.send_modify(|sinks| {
        let mut off = (**sinks).clone();
        for sink in off.values_mut() {
            sink.sync_watch_data = false;
        }
        *sinks = Arc::new(off);
    });
    assert_eq!(synced.pass().await, None);
    assert_eq!(synced.watched(&ids["Glass Harbor"]).await, Value::Null);
    let listed = synced.names(json!({"unwatched": true})).await;
    assert_eq!(listed.len(), 5, "{listed:?}");
}

/// A Plex alone. Its token account's plays are stored as a Jellyfin's are, matched by
/// the ids in its `Guid` entries.
#[tokio::test]
async fn a_plex_pass_stores_the_token_accounts_plays_by_their_ids() {
    let (synced, ids) = library(false, true).await;
    let stored = synced.pass().await.unwrap();
    assert_eq!((stored.titles, stored.changed), (3, true));
    assert_eq!(
        synced.watched(&ids["Glass Harbor"]).await,
        json!({"at": "2026-12-05T20:00:00Z", "parts": 1})
    );
    assert_eq!(
        synced.watched(&ids["Paper Moon Road"]).await,
        json!({"at": "2026-11-20T21:00:00Z", "parts": 1}),
        "matched by its IMDb id alone"
    );
    assert_eq!(
        synced.watched(&ids["Tin Lighthouse"]).await,
        json!({"at": "2026-11-04T21:00:00Z", "parts": 2})
    );
    assert_eq!(synced.watched(&ids["Copper Fields"]).await, Value::Null);
    assert_eq!(synced.watched(&ids["Night Ferry"]).await, Value::Null);

    let calls = synced.calls.lock().unwrap().clone();
    assert_eq!(
        calls,
        [
            "/plex/library/sections ",
            "/plex/library/sections/1/all X-Plex-Container-Size=500&X-Plex-Container-Start=0&includeGuids=1&type=1",
            "/plex/library/sections/1/all X-Plex-Container-Size=500&X-Plex-Container-Start=3&includeGuids=1&type=1",
            "/plex/library/sections/2/all X-Plex-Container-Size=500&X-Plex-Container-Start=0&includeGuids=1&type=4",
            "/plex/library/sections/2/all X-Plex-Container-Size=500&X-Plex-Container-Start=0&includeGuids=1&type=2",
        ],
        "no call to Jellyfin, whose switch is off, nor to the music section"
    );
}

/// A Jellyfin and a Plex together: one history, the latest play of either winning.
#[tokio::test]
async fn with_jellyfin_and_plex_syncing_the_latest_play_of_either_wins() {
    let (synced, ids) = library(true, true).await;
    synced.pass().await.unwrap();
    assert_eq!(
        synced.watched(&ids["Glass Harbor"]).await,
        json!({"at": "2026-12-05T20:00:00Z", "parts": 1}),
        "Plex's play is later than Jellyfin's"
    );
    assert_eq!(
        synced.watched(&ids["Tin Lighthouse"]).await,
        json!({"at": "2026-12-10T22:00:00Z", "parts": 2}),
        "Jellyfin's play is later than Plex's"
    );
}

/// What a Tidy rule reads: who played it, a play not finished, and a Title held and never played
/// apart from one the player does not have.
#[tokio::test]
async fn a_pass_keeps_who_played_what_was_begun_and_what_the_players_hold() {
    let (synced, ids) = library(true, false).await;
    synced.pass().await.unwrap();
    let players = (synced.world.store)
        .call(|c| bowerbird_wants::watched::players(c))
        .await
        .unwrap();
    for (name, seen) in [
        (
            "Glass Harbor",
            Some((Some("2026-12-01T20:00:00Z"), true, &["Ada", "Bo"][..])),
        ),
        ("Paper Moon Road", Some((None, true, &["Bo"]))),
        (
            "Copper Fields",
            Some((Some("2026-12-08T20:00:00Z"), true, &["Ada"])),
        ),
        (
            "Tin Lighthouse",
            Some((Some("2026-12-12T21:00:00Z"), true, &["Ada", "Bo"])),
        ),
        ("Night Ferry", None),
    ] {
        let got = players.get(&ids[name]).map(|one| {
            let users: Vec<&str> = one.users.iter().map(String::as_str).collect();
            (one.at.as_deref(), one.begun, users)
        });
        let seen = seen.map(|(at, begun, users)| (at, begun, users.to_vec()));
        assert_eq!(got, seen, "{name}");
    }

    let (synced, ids) = library(false, true).await;
    synced.pass().await.unwrap();
    let players = (synced.world.store)
        .call(|c| bowerbird_wants::watched::players(c))
        .await
        .unwrap();
    let held = &players[&ids["Copper Fields"]];
    assert_eq!(
        (held.begun, held.users.len()),
        (false, 0),
        "held and never played"
    );
    assert!(
        players[&ids["Glass Harbor"]].users.is_empty(),
        "a Plex names nobody"
    );
}
