//! What each Schedule runs, and how its outcome reads.

use std::collections::{BTreeMap, BTreeSet};

use bowerbird::events::Outlets;
use bowerbird_core::id::IndexerId;
use bowerbird_core::schedule::{RunCause, ScheduleName};
use bowerbird_core::store::Store;
use bowerbird_core::{ConfigKind, ErrorKind};
use bowerbird_engine::schedules::{Idle, Outcome, Run, Schedules, Work, work};
use bowerbird_engine::{Engine, OWN, Polls};
use bowerbird_indexers::prowlarr::{Prowlarr, ProwlarrSettings};
use bowerbird_indexers::{CalledWith, Tracker};
use bowerbird_library::LibraryScanInput;
use bowerbird_lists::{Followed, List, Lists};
use bowerbird_settings::SettingsSection as _;
use bowerbird_settings::config::{Joint, JointCheck, JointSave, KindReceiver};
use bowerbird_wants::Retention;

pub fn works(
    engine: Engine,
    retention: Retention,
    outlets: Outlets,
    store: Store,
    prowlarr: Prowlarr,
    lists: Lists,
) -> impl Fn(ScheduleName) -> Work {
    move |name| match name {
        ScheduleName::NewReleases => new_releases(engine.clone()),
        ScheduleName::SearchAgain => search_again(engine.clone()),
        ScheduleName::StuckDownloads => stuck_downloads(engine.clone()),
        ScheduleName::LibraryScan => library_scan(engine.clone()),
        ScheduleName::MetadataRefresh => metadata_refresh(engine.clone()),
        ScheduleName::Pruning => prune(retention.clone()),
        ScheduleName::WatchSync => watch_sync(outlets.clone(), store.clone()),
        ScheduleName::ProwlarrSync => prowlarr_sync(prowlarr.clone()),
        ScheduleName::ListSync => list_sync(lists.clone(), store.clone()),
        ScheduleName::Enumerate => enumerate(engine.clone()),
    }
}

/// Whether the feature `watch_sync`, `prowlarr_sync` and `list_sync` follow is set
/// up, read at each look. `through_prowlarr`: a Tracker is still there to remove.
pub fn follows(
    jellyfin: KindReceiver<bowerbird::events::JellyfinSink>,
    plex: KindReceiver<bowerbird::events::PlexServer>,
    prowlarr: Prowlarr,
    through_prowlarr: impl Fn() -> bool + Send + Sync + 'static,
    lists: Lists,
) -> bowerbird_engine::schedules::Follows {
    std::sync::Arc::new(move |name| match name {
        ScheduleName::WatchSync => Some(
            jellyfin.borrow().values().any(|sink| sink.sync_watch_data)
                || plex.borrow().values().any(|server| server.sync_watch_data),
        ),
        ScheduleName::ProwlarrSync => Some(prowlarr.connected() || through_prowlarr()),
        ScheduleName::ListSync => Some(lists.any_on()),
        _ => None,
    })
}

fn prowlarr_sync(p: Prowlarr) -> Work {
    work(move |_: Run| {
        let prowlarr = p.clone();
        async move {
            let done = prowlarr.refresh(OWN).await.map_err(|e| e.message)?;
            let mut said = count(done.trackers, "tracker");
            let steps = [
                (done.added, "added"),
                (done.changed, "changed"),
                (done.removed, "removed"),
            ];
            for (n, what) in steps.into_iter().filter(|(n, _)| *n > 0) {
                said.push_str(&format!(", {n} {what}"));
            }
            // Each change logged its own `config.updated`.
            Ok(Outcome::nothing_if(true, said))
        }
    })
}

/// A save of the Prowlarr connection or its key runs `prowlarr_sync` at once.
pub fn prowlarr_saved(prowlarr: Prowlarr, schedules: Schedules) -> JointCheck {
    std::sync::Arc::new(move |save: JointSave| {
        let (prowlarr, schedules) = (prowlarr.clone(), schedules.clone());
        Box::pin(async move {
            let section = ProwlarrSettings::KEY;
            let own = format!("{section}.");
            let touched = save.before.get(section) != save.after.get(section)
                || (save.secrets.keys()).any(|name| name.as_str().starts_with(&own));
            let mut joint = Joint::default();
            if touched {
                joint.then.push(Box::pin(sync_now(prowlarr, schedules)));
            }
            Ok(joint)
        })
    })
}

async fn sync_now(prowlarr: Prowlarr, schedules: Schedules) {
    let run = schedules.run_for(ScheduleName::ProwlarrSync, RunCause::ProwlarrSaved);
    match run.await {
        Ok(_) => {}
        // A run is under way, maybe with the connection from before: follow it with one more.
        Err(error) if error.kind == ErrorKind::Conflict => {
            tokio::spawn(async move {
                if let Err(error) = prowlarr.refresh(OWN).await {
                    tracing::warn!(%error, "reading Prowlarr again after a save");
                }
            });
        }
        Err(error) => tracing::warn!(%error, "running prowlarr_sync after a save"),
    }
}

fn list_sync(l: Lists, s: Store) -> Work {
    work(move |_: Run| {
        let (lists, store) = (l.clone(), s.clone());
        async move { read_lists(&lists, &store).await }
    })
}

async fn read_lists(lists: &Lists, store: &Store) -> Result<Outcome, String> {
    let asking = store.call(|connection| bowerbird_library::onboarding::asking(connection));
    if asking.await.map_err(|error| error.to_string())? {
        return Ok(Outcome::nothing_if(true, "setup is not finished"));
    }
    followed(lists.follow(OWN).await.map_err(|error| error.to_string())?)
}

fn followed(done: Followed) -> Result<Outcome, String> {
    let Followed {
        read,
        failed,
        wanted,
        nowhere,
    } = done;
    let named = (failed.iter().map(ToString::to_string))
        .collect::<Vec<_>>()
        .join(", ");
    if read == 0 && !failed.is_empty() {
        return Err(format!("{} failed: {named}", count(failed.len(), "list")));
    }
    let mut said = format!("{} read", count(read, "list"));
    said.push_str(&format!(", {} wanted", count(wanted, "title")));
    if nowhere > 0 {
        said.push_str(&format!(", {} with no media path", count(nowhere, "title")));
    }
    if !failed.is_empty() {
        said.push_str(&format!(", {} failed: {named}", failed.len()));
    }
    // Each new Title logged its own `title.requested`.
    Ok(Outcome::nothing_if(failed.is_empty(), said))
}

/// A save of a List that is on, or of its Secret, runs `list_sync` at once. One of a List that is
/// off only settles which list its id is.
pub fn list_saved(lists: Lists, store: Store, schedules: Schedules) -> JointCheck {
    std::sync::Arc::new(move |save: JointSave| {
        let (lists, store, schedules) = (lists.clone(), store.clone(), schedules.clone());
        Box::pin(async move {
            let own = format!("{}.", List::KEY);
            let on = |item: &serde_json::Value| item["enabled"] != false;
            let touched = (save.changes.iter())
                .any(|change| change.kind == List::KEY && change.item.as_ref().is_some_and(on))
                || (save.secrets.keys()).any(|name| name.as_str().starts_with(&own));
            let mut joint = Joint::default();
            if save.changes.iter().any(|change| change.kind == List::KEY) {
                let lists = lists.clone();
                joint.then.push(Box::pin(async move {
                    if let Err(error) = lists.settle().await {
                        tracing::warn!(%error, "settling the lists after a save");
                    }
                }));
            }
            if touched {
                joint.then.push(Box::pin(read_now(lists, store, schedules)));
            }
            Ok(joint)
        })
    })
}

async fn read_now(lists: Lists, store: Store, schedules: Schedules) {
    let run = schedules.run_for(ScheduleName::ListSync, RunCause::ListSaved);
    match run.await {
        Ok(_) => {}
        // A run is under way, with the Lists from before: follow it with one more.
        Err(error) if error.kind == ErrorKind::Conflict => {
            tokio::spawn(async move {
                if let Err(error) = read_lists(&lists, &store).await {
                    tracing::warn!(%error, "reading the lists again after a save");
                }
            });
        }
        Err(error) => tracing::warn!(%error, "running list_sync after a save"),
    }
}

fn enumerate(e: Engine) -> Work {
    work(move |run: Run| {
        let engine = e.clone();
        async move {
            if let Some(until) = run.waits_until {
                return Ok(Outcome::waiting(until));
            }
            engine.enumerate().await.map_err(|error| error.to_string())
        }
    })
}

/// One pass over every syncing player's watch history, stored whole. Logs `schedule.ran`
/// only when the watch data changed, so a page re-reads it then and Activity stays quiet.
fn watch_sync(o: Outlets, s: Store) -> Work {
    work(move |_: Run| {
        let (outlets, store) = (o.clone(), s.clone());
        async move {
            // With no player syncing, an empty history clears what an earlier pass stored.
            let history = outlets.watch_history().await?;
            let syncing = history.is_some();
            let history = history.unwrap_or_default();
            let stored = store
                .call(move |connection| bowerbird_wants::watched::store(connection, &history))
                .await
                .map_err(|error| error.to_string())?;
            let said = if syncing {
                format!("{} watched", count(stored.titles, "title"))
            } else {
                NO_WATCH_SYNC.to_owned()
            };
            Ok(Outcome::nothing_if(!stored.changed, said))
        }
    })
}

/// Runs `watch_sync` at once each time a save turns a player's `sync_watch_data` on or off,
/// as `syncs` reads it on a Config item of kind `K`; off, the run clears the kept plays.
pub async fn watch_sync_switched<K: ConfigKind>(
    mut players: KindReceiver<K>,
    syncs: impl Fn(&K) -> bool,
    schedules: Schedules,
) {
    let syncing = |players: &BTreeMap<K::Id, K>| -> BTreeSet<K::Id> {
        (players.iter())
            .filter(|(_, player)| syncs(player))
            .map(|(id, _)| id.clone())
            .collect()
    };
    let mut were = syncing(&players.borrow_and_update());
    while players.changed().await.is_ok() {
        let now = syncing(&players.borrow_and_update());
        let cause = if !now.is_subset(&were) {
            Some(RunCause::WatchSyncOn)
        } else if !were.is_subset(&now) {
            Some(RunCause::WatchSyncOff)
        } else {
            None
        };
        if let Some(cause) = cause
            && let Err(error) = schedules.run_for(ScheduleName::WatchSync, cause).await
        {
            tracing::warn!(%error, kind = K::KEY, "running watch_sync for a player switched");
        }
        were = now;
    }
}

/// After each save that reaches the Trackers, `new_releases` looks for a Feed to read at once. One
/// that now calls its site with other values, such as a corrected key, first forgets what its
/// calls came to, and its Feed counts as new.
pub async fn trackers_followed(
    mut saved: KindReceiver<Tracker>,
    called_with: impl Fn() -> BTreeMap<IndexerId, CalledWith>,
    engine: Engine,
    schedules: Schedules,
) {
    let mut were = called_with();
    while saved.changed().await.is_ok() {
        let now = called_with();
        let changed: BTreeSet<IndexerId> = (now.iter())
            .filter(|(id, with)| were.get(id).is_some_and(|were| were != *with))
            .map(|(id, _)| id.clone())
            .collect();
        if !changed.is_empty() {
            engine.trackers_changed(changed.clone()).await;
            schedules.feeds_changed(&changed);
        }
        were = now;
        schedules.wake();
    }
}

/// `watch_sync`'s outcome while no Jellyfin or Plex syncs watch data.
pub const NO_WATCH_SYNC: &str = "no Jellyfin or Plex syncs watch data";

fn new_releases(e: Engine) -> Work {
    work(move |run: Run| {
        let engine = e.clone();
        async move { polled(engine.follow(run.started_at).await) }
    })
}

fn search_again(e: Engine) -> Work {
    work(move |run: Run| {
        let engine = e.clone();
        async move {
            if let Some(until) = run.waits_until {
                return Ok(Outcome::waiting(until));
            }
            let titles = engine.search_again().await.map_err(|e| e.to_string())?;
            let said = format!("{} queued", count(titles, "title"));
            Ok(Outcome::nothing_if(titles == 0, said))
        }
    })
}

fn stuck_downloads(e: Engine) -> Work {
    work(move |run: Run| {
        let engine = e.clone();
        async move {
            if let Some(until) = run.waits_until {
                return Ok(Outcome::waiting(until));
            }
            let canceled = engine.give_up_stuck().await.map_err(|e| e.to_string())?;
            Ok(match canceled {
                Some(n) => {
                    Outcome::nothing_if(n == 0, format!("{} canceled", count(n, "download")))
                }
                None => Outcome::idle(Idle::NoClient),
            })
        }
    })
}

/// Queues a scan Task per Media path, as `library_scan` does; each Media path's result is
/// in `media_path_list`.
fn library_scan(e: Engine) -> Work {
    work(move |_: Run| {
        let engine = e.clone();
        async move {
            let input = LibraryScanInput::default();
            let queued = match engine.queue_scans(input, OWN).await {
                Ok(queued) => queued,
                Err(error) if error.kind == ErrorKind::NotFound => {
                    return Ok(Outcome::nothing_if(true, "no media path"));
                }
                Err(error) => return Err(error.message),
            };
            Ok(Outcome::nothing_if(
                queued.is_empty(),
                format!("{} queued", count(queued.len(), "media path")),
            ))
        }
    })
}

fn metadata_refresh(e: Engine) -> Work {
    work(move |run: Run| {
        let engine = e.clone();
        async move {
            let due = engine
                .refresh_titles_since(run.started_at)
                .await
                .map_err(|e| e.message)?;
            // Background work logs no `schedule.ran`; what a look-up changes logs its own Events.
            let said = format!("{} queued for a look-up", count(due, "due title"));
            Ok(Outcome::nothing_if(true, said))
        }
    })
}

fn prune(r: Retention) -> Work {
    work(move |run: Run| {
        let retention = r.clone();
        async move {
            let pruned = retention
                .prune(run.started_at)
                .await
                .map_err(|e| e.to_string())?;
            let n = |n: u64| usize::try_from(n).unwrap_or(usize::MAX);
            let mut said = format!(
                "{} and {} pruned",
                count(n(pruned.events), "event"),
                count(n(pruned.jobs), "job")
            );
            if pruned.trimmed > 0 {
                said.push_str(&format!(", {} trimmed", count(n(pruned.trimmed), "job")));
            }
            if !pruned.held_by.is_empty() {
                said.push_str(&format!(", held by {}", pruned.held_by.join(", ")));
            }
            // `history.pruned` is its record: a `schedule.ran` beside it would say it twice.
            Ok(Outcome::nothing_if(true, said))
        }
    })
}

fn polled(polls: Polls) -> Result<Outcome, String> {
    let Polls {
        feeds,
        read,
        failed,
        waiting,
        quota_resets_at,
    } = polls;
    if feeds == 0 {
        return Ok(Outcome::idle(Idle::NoFeed));
    }
    // "2 Feeds read, 1 failed, 1 waiting": only the first says what is counted.
    let mut said = String::new();
    for (n, what) in [(read, "read"), (failed, "failed"), (waiting, "waiting")] {
        match (n, said.is_empty()) {
            (0, _) => {}
            (n, true) => said = format!("{} {what}", count(n as usize, "feed")),
            (n, false) => said.push_str(&format!(", {n} {what}")),
        }
    }
    if said.is_empty() {
        return Ok(Outcome::nothing_if(true, "no feed due"));
    }
    if read == 0 && failed > 0 {
        return Err(said);
    }
    Ok(Outcome {
        said,
        // A match starts a Job, which logs its own Events.
        nothing: failed == 0,
        idle: None,
        quota_resets_at,
        waits_until: None,
    })
}

fn count(n: usize, what: &str) -> String {
    if n == 1 {
        format!("1 {what}")
    } else {
        format!("{n} {what}s")
    }
}

#[cfg(test)]
mod tests {
    use bowerbird_core::id::ProfileId;
    use bowerbird_core::plugin::{PartMetadata, TitleMetadata};
    use bowerbird_core::{EventBus, ExternalIds, Kind, Scope, date};
    use bowerbird_engine::Polls;
    use bowerbird_wants::want::{self, NewWant};
    use serde_json::{Value, json};

    use crate::testing::call_on as call;

    /// A Feed waiting for its quota is no failure, alone or beside others.
    #[test]
    fn a_feed_poll_fails_only_for_a_feed_that_failed() {
        let polled = |read, failed, waiting| {
            super::polled(Polls {
                feeds: read + failed + waiting,
                read,
                failed,
                waiting,
                quota_resets_at: (waiting > 0).then_some(1_000),
            })
            .map(|run| (run.said, run.nothing, run.quota_resets_at))
        };
        let ran = |said: &str, nothing, at| Ok((said.to_owned(), nothing, at));
        assert_eq!(polled(0, 0, 3), ran("3 feeds waiting", true, Some(1_000)));
        assert_eq!(
            polled(1, 0, 2),
            ran("1 feed read, 2 waiting", true, Some(1_000))
        );
        assert_eq!(
            polled(2, 1, 1),
            ran("2 feeds read, 1 failed, 1 waiting", false, Some(1_000))
        );
        assert_eq!(polled(0, 1, 2), Err("1 feed failed, 2 waiting".to_owned()));
        assert_eq!(polled(0, 3, 0), Err("3 feeds failed".to_owned()));
    }

    /// Onboarding as an agent does it, then `schedule_run` of every Schedule doing what it names.
    #[tokio::test]
    async fn run_now_does_the_work_each_schedule_names() {
        let dir = tempfile::tempdir().unwrap();
        let app = crate::app_in(dir.path());
        let registry = &app.registry;
        let media = dir.path().join("media");
        let film = media.join("The Godfather (1972)");
        std::fs::create_dir_all(&film).unwrap();
        std::fs::write(film.join("The Godfather (1972).mkv"), b"video").unwrap();

        let state = call(registry, "onboarding_get", json!({})).await;
        assert_eq!(state["unfinished"], true, "{state}");
        let library = |media_paths: Value| {
            json!({"config": [{"kind": "library", "id": "library", "item": {
                "media_paths": media_paths,
            }}]})
        };
        let saved = call(
            registry,
            "settings_save",
            library(json!([{"id": "media", "path": media, "download_folder": crate::testing::DOWNLOADS}])),
        )
        .await;
        assert_eq!(saved["errors"], json!([]), "{saved}");
        let state = call(registry, "onboarding_get", json!({})).await;
        assert_eq!(
            (&state["media_paths"], &state["unfinished"]),
            (&json!(1), &json!(false))
        );

        let listed = call(registry, "schedule_list", json!({})).await;
        let mut outcomes = Vec::new();
        for schedule in listed["schedules"].as_array().unwrap() {
            let input = json!({"schedule_id": schedule["name"]});
            let started = call(registry, "schedule_run", input).await;
            let run = crate::ended(&app, &started).await;
            assert_eq!(run["failed"], false, "{run}");
            let name = schedule["name"].as_str().unwrap().to_owned();
            let idle = match name.as_str() {
                "new_releases" => json!("no_feed"),
                "stuck_downloads" => json!("no_client"),
                _ => Value::Null,
            };
            assert_eq!(run["idle"], idle, "{run}");
            outcomes.push((name, run["outcome"].as_str().unwrap().to_owned()));
        }
        let outcome = |name: &str| {
            outcomes
                .iter()
                .find(|(n, _)| n == name)
                .map(|(_, o)| o.clone())
                .unwrap()
        };
        assert_eq!(outcome("new_releases"), "no feed");
        assert_eq!(outcome("library_scan"), "1 media path queued");
        assert_eq!(outcome("stuck_downloads"), "no download client answered");
        assert_eq!(
            outcome("metadata_refresh"),
            "0 due titles queued for a look-up"
        );
        assert_eq!(outcome("pruning"), "0 events and 0 jobs pruned");
        assert_eq!(outcome("watch_sync"), super::NO_WATCH_SYNC);
        let found = call(registry, "library_unmatched", json!({})).await;
        assert_eq!(found["total"], 1, "the scan listed it: {found}");

        let inside = library(json!([
            {"id": "media", "path": media, "download_folder": crate::testing::DOWNLOADS},
            {"id": "inside", "path": film, "download_folder": crate::testing::DOWNLOADS},
        ]));
        let refused = call(registry, "settings_save", inside).await;
        assert_eq!(
            refused["errors"][0]["field"], "media_paths.inside.path",
            "{refused}"
        );
    }

    /// The library scan Schedule queues a scan Task per Media path, as `library_scan`
    /// does. Fired again while they wait, it queues none twice.
    #[tokio::test]
    async fn a_scan_schedule_fired_while_its_tasks_wait_queues_nothing_twice() {
        let dir = tempfile::tempdir().unwrap();
        let app = crate::app_offline(dir.path());
        let media = dir.path().join("media");
        std::fs::create_dir_all(&media).unwrap();
        crate::onboarding_steps::save_media_paths(&app.registry, &[("media", &media)]).await;
        let input = json!({"schedule_id": "library_scan"});
        let mut outcomes = Vec::new();
        for _ in 0..2 {
            let started = call(&app.registry, "schedule_run", input.clone()).await;
            let id = serde_json::from_value(started["id"].clone()).unwrap();
            let run = app.schedules.ended(&id).await.unwrap();
            outcomes.push(run.outcome.unwrap_or_default());
        }
        assert_eq!(outcomes, ["1 media path queued", "0 media paths queued"]);
        let tasks = call(&app.registry, "task_list", json!({})).await;
        assert_eq!(tasks["queued"], 1, "{tasks}");
        assert_eq!(tasks["items"][0]["change"]["kind"], "media_path.scan");
    }

    /// In the first hour after a launch these two wait, by Run now as on time.
    #[tokio::test]
    async fn stuck_downloads_and_search_again_wait_out_the_first_hour_however_started() {
        for (name, after) in [
            ("stuck_downloads", "no download client answered"),
            ("search_again", "0 titles queued"),
        ] {
            waits_out_the_first_hour(name, after).await;
        }
    }

    /// After the hour its run says `after`.
    async fn waits_out_the_first_hour(name: &str, after: &str) {
        let dir = tempfile::tempdir().unwrap();
        let app = crate::app_offline(dir.path());
        app.schedules.start().await;
        let input = json!({"schedule_id": name});
        let listed = async || {
            let listed = call(&app.registry, "schedule_list", json!({})).await;
            let all = listed["schedules"].as_array().unwrap().clone();
            all.into_iter().find(|s| s["name"] == name).unwrap()
        };
        let ends = listed().await["next_run_at"].as_str().unwrap().to_owned();
        let waiting = format!("waiting until {ends}");

        // Given a minute, it comes due within the hour.
        let every = async |when: &str| {
            let input = json!({"schedule_id": name, "when": when});
            call(&app.registry, "schedule_set", input).await
        };
        every("1m").await;
        let hour_ends = date::seconds(&ends).unwrap();
        app.schedules.run_due_at(hour_ends - 1).await.unwrap();
        assert_eq!(
            listed().await["runs"][0]["outcome"],
            waiting,
            "{name}: on time"
        );

        let started = call(&app.registry, "schedule_run", input).await;
        let asked = crate::ended(&app, &started).await;
        assert_eq!(asked["outcome"], waiting, "{name}: Run now");
        assert_eq!(asked["waits_until"], ends, "{name}");
        every("1d").await;
        let next = &listed().await["next_run_at"];
        assert_eq!(*next, ends, "{name}: runs when it says, saved since or not");
        app.schedules.run_due_at(hour_ends).await.unwrap();
        assert_eq!(
            listed().await["runs"][0]["outcome"],
            after,
            "{name}: after the hour"
        );
    }

    /// Run now on `metadata_refresh` queues what the hourly run would: the film whose facts are
    /// too old, not the one looked up just now, and none twice.
    #[tokio::test]
    async fn run_now_on_metadata_refresh_queues_only_the_titles_that_are_due() {
        let dir = tempfile::tempdir().unwrap();
        let app = crate::app_offline(dir.path());
        let matched = |name: &'static str, tmdb: u64, days: i64| {
            app.store.call(move |c| {
                let bus = EventBus::default();
                let ids = ExternalIds {
                    tmdb_id: Some(tmdb),
                    ..ExternalIds::default()
                };
                let new = NewWant {
                    kind: Kind::Film,
                    name: name.into(),
                    year: Some(2000),
                    ids: ids.clone(),
                    scope: Scope::default(),
                    profile_id: ProfileId::new("any"),
                };
                let id = want::add(c, &bus, new, "local")?.id;
                let metadata = TitleMetadata {
                    ids,
                    parts: vec![PartMetadata::default()],
                    ..TitleMetadata::new(Kind::Film, name, Some(2000))
                };
                let (today, now) = (date::today(), date::now_seconds());
                let adopts = want::adopts_nothing();
                let film =
                    want::match_title(c, &bus, &id, &metadata, None, &today, now, &adopts, None)?;
                want::set_looked_up(c, &film.title.id, now - days * 86_400, true)
            })
        };
        matched("Harbor Film", 7001, 200).await.unwrap();
        matched("Quay Film", 7002, 1).await.unwrap();
        let queued = async |outcome: &str| {
            let input = json!({"schedule_id": "metadata_refresh"});
            let started = call(&app.registry, "schedule_run", input).await;
            let run = crate::ended(&app, &started).await;
            assert_eq!(run["outcome"], format!("{outcome} queued for a look-up"));
        };
        queued("1 due title").await;
        queued("0 due titles").await;
        let tasks = call(&app.registry, "task_list", json!({})).await;
        assert_eq!(tasks["total"], 1, "{tasks}");
        assert_eq!(tasks["items"][0]["name"], "Harbor Film");

        // The other film is due once the caches are deleted.
        call(&app.registry, "cache_clear", json!({})).await;
        queued("1 due title").await;
    }

    /// Turning `sync_watch_data` on runs `watch_sync` at once, saved off it runs
    /// nothing. The server is on a closed port, so the run fails.
    #[tokio::test]
    async fn turning_a_jellyfins_or_plexs_watch_sync_on_runs_it_at_once() {
        turning_on_runs_watch_sync("jellyfin_sink", "api_key").await;
        turning_on_runs_watch_sync("plex_server", "token").await;
    }

    /// Saves a `kind` item at a closed port with `sync_watch_data` off, then on, and checks
    /// the one run that comes: started by the switch, failed on the closed port.
    async fn turning_on_runs_watch_sync(kind: &str, secret_field: &str) {
        let dir = tempfile::tempdir().unwrap();
        let app = crate::app_offline(dir.path());
        let secret = format!("{kind}.home.{secret_field}");
        let save = |sync: bool| {
            json!({"config": [{"kind": kind, "id": "home", "item": {
                "url": "http://127.0.0.1:9", (secret_field): secret,
                "sync_watch_data": sync}}],
                "secrets": {(secret.as_str()): "x"}})
        };
        let runs = || async {
            let listed = call(&app.registry, "schedule_list", json!({})).await;
            let schedules = listed["schedules"].as_array().cloned().unwrap_or_default();
            let watch = schedules
                .iter()
                .find(|s| s["name"] == "watch_sync")
                .cloned();
            watch.and_then(|s| s["runs"].as_array().cloned()).unwrap()
        };
        let saved = call(&app.registry, "settings_save", save(false)).await;
        assert_eq!(saved["errors"], json!([]), "{saved}");
        let saved = call(&app.registry, "settings_save", save(true)).await;
        assert_eq!(saved["errors"], json!([]), "{saved}");
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(30);
        let mut every = tokio::time::interval(std::time::Duration::from_millis(50));
        let run = loop {
            every.tick().await;
            let runs = runs().await;
            if let Some(run) = runs.iter().find(|run| run["finished_at"].is_string()) {
                assert_eq!(runs.len(), 1, "saved off, none ran: {runs:?}");
                break run.clone();
            }
            assert!(tokio::time::Instant::now() < deadline, "no run: {runs:?}");
        };
        assert_eq!(
            (&run["cause"], &run["failed"]),
            (&json!("watch_sync_on"), &json!(true))
        );
        assert!(
            run["outcome"]
                .as_str()
                .unwrap()
                .starts_with(&format!("{kind}/home")),
            "{run}"
        );
        // The Schedule follows the switch, and turning it off clears at once.
        let listed = call(&app.registry, "schedule_list", json!({})).await;
        let watch = listed["schedules"].as_array().unwrap().iter();
        let on = |name: &str| {
            watch
                .clone()
                .find(|s| s["name"] == name)
                .map(|s| s["enabled"].clone())
        };
        assert_eq!(on("watch_sync"), Some(json!(true)));
        assert_eq!(on("prowlarr_sync"), Some(json!(false)));
        let saved = call(&app.registry, "settings_save", save(false)).await;
        assert_eq!(saved["errors"], json!([]), "{saved}");
        let cleared = loop {
            every.tick().await;
            let runs = runs().await;
            if let Some(run) = runs
                .iter()
                .find(|run| run["cause"] == "watch_sync_off" && !run["finished_at"].is_null())
            {
                break run.clone();
            }
            assert!(
                tokio::time::Instant::now() < deadline,
                "no clearing run: {runs:?}"
            );
        };
        assert_eq!(cleared["outcome"], super::NO_WATCH_SYNC, "{cleared}");
    }
}
