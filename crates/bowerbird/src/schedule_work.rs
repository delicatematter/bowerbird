//! What each built-in Schedule runs, and how its outcome reads.

use bowerbird_core::schedule::ScheduleName;
use bowerbird_engine::{Engine, Polls};
use bowerbird_schedules::{Outcome, Run, Schedules, work};
use bowerbird_store::Housekeeping;

pub fn attach(schedules: &Schedules, engine: &Engine, housekeeping: &Housekeeping) {
    let e = engine.clone();
    schedules.attach(
        ScheduleName::FeedPoll,
        work(move |run: Run| {
            let engine = e.clone();
            async move { polled(engine.follow(run.started_at).await) }
        }),
    );
    let e = engine.clone();
    schedules.attach(
        ScheduleName::MissingSearch,
        work(move |run: Run| {
            let engine = e.clone();
            async move {
                match engine.search_missing(run.started_at, run.asked).await {
                    Ok(Some(due)) => Ok(Outcome::nothing_if(
                        due == 0,
                        format!("{} due", count(due, "missing Part")),
                    )),
                    Ok(None) => Ok(Outcome::nothing("skipped: every Indexer has a Feed")),
                    Err(error) => Err(error.to_string()),
                }
            }
        }),
    );
    let e = engine.clone();
    schedules.attach(
        ScheduleName::LibraryScan,
        work(move |_: Run| {
            let engine = e.clone();
            async move {
                let Some(scanned) = engine.scan_library().await.map_err(|e| e.message)? else {
                    return Ok(Outcome::nothing("no Root"));
                };
                let roots = scanned.roots.values();
                let (mut adopted, mut gone, mut unmatched, mut refused) = (0, 0, 0, 0);
                for root in roots {
                    adopted += root.adopted;
                    gone += root.gone;
                    unmatched += root.unmatched;
                    refused += usize::from(root.refused.is_some());
                }
                let mut said = format!(
                    "{adopted} adopted, {gone} gone, {unmatched} not recognised in {}",
                    count(scanned.roots.len(), "Root")
                );
                if refused > 0 {
                    said.push_str(&format!(", {refused} refused"));
                }
                Ok(Outcome::nothing_if(
                    adopted == 0 && gone == 0 && refused == 0,
                    said,
                ))
            }
        }),
    );
    let e = engine.clone();
    schedules.attach(
        ScheduleName::TitleRefresh,
        work(move |run: Run| {
            let engine = e.clone();
            async move {
                let shows = engine
                    .refresh_followed(run.started_at)
                    .await
                    .map_err(|e| e.to_string())?;
                Ok(Outcome::nothing_if(
                    shows == 0,
                    format!("{} due", count(shows, "followed show")),
                ))
            }
        }),
    );
    let h = housekeeping.clone();
    schedules.attach(
        ScheduleName::Backup,
        work(move |run: Run| {
            let housekeeping = h.clone();
            async move {
                let made = housekeeping
                    .back_up(run.started_at)
                    .await
                    .map_err(|e| e.to_string())?;
                let mut said = format!("made {}", made.backup.name);
                if !made.let_go.is_empty() {
                    said.push_str(&format!(", let {} go", made.let_go.len()));
                }
                Ok(Outcome::did(said))
            }
        }),
    );
    let h = housekeeping.clone();
    schedules.attach(
        ScheduleName::Retention,
        work(move |run: Run| {
            let housekeeping = h.clone();
            async move {
                let pruned = housekeeping
                    .prune(run.started_at)
                    .await
                    .map_err(|e| e.to_string())?;
                let said = format!(
                    "{} and {} pruned",
                    count(
                        usize::try_from(pruned.events).unwrap_or(usize::MAX),
                        "Event"
                    ),
                    count(usize::try_from(pruned.jobs).unwrap_or(usize::MAX), "Job")
                );
                Ok(Outcome::nothing_if(pruned.events + pruned.jobs == 0, said))
            }
        }),
    );
}

fn polled(polls: Polls) -> Result<Outcome, String> {
    let Polls { read, failed } = polls;
    match (read, failed) {
        (0, 0) => Ok(Outcome::nothing("no Feed due")),
        (0, _) => Err(format!("{} failed", count(failed as usize, "Feed"))),
        // A match starts a Job, which logs its own Events.
        (_, 0) => Ok(Outcome::nothing(format!(
            "{} read",
            count(read as usize, "Feed")
        ))),
        _ => Ok(Outcome::did(format!(
            "{} read, {failed} failed",
            count(read as usize, "Feed")
        ))),
    }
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
    use bowerbird_core::{CallContext, Caller, OperationError, Registry};
    use bowerbird_settings::Settings;
    use serde_json::{Value, json};

    async fn try_call(
        registry: &Registry,
        name: &str,
        input: Value,
    ) -> Result<Value, OperationError> {
        let context = CallContext {
            caller: Caller::Local,
        };
        registry.call(context, name, input).await
    }

    async fn call(registry: &Registry, name: &str, input: Value) -> Value {
        match try_call(registry, name, input).await {
            Ok(output) => output,
            Err(error) => panic!("{name}: {error:?}"),
        }
    }

    /// Onboarding as an agent does it, then `schedule_run` of every Schedule doing what it names.
    #[tokio::test]
    async fn run_now_does_the_work_each_schedule_names() {
        let dir = tempfile::tempdir().unwrap();
        let data_dir = format!("paths.data_dir={}", dir.path().display());
        let settings = Settings::from_sources(None, [], &[data_dir]).unwrap();
        let registry = crate::app(settings).unwrap().registry;
        let media = dir.path().join("media");
        let film = media.join("The Godfather (1972)");
        std::fs::create_dir_all(&film).unwrap();
        std::fs::write(film.join("The Godfather (1972).mkv"), b"video").unwrap();

        let state = call(&registry, "onboarding_get", json!({})).await;
        assert_eq!(state["unfinished"], true, "{state}");
        let added = json!({"root_id": "media", "path": media});
        let root = call(&registry, "root_add", added).await;
        assert_eq!(root["default_root"], "media", "{root}");
        let state = call(&registry, "onboarding_get", json!({})).await;
        assert_eq!(
            (&state["roots"], &state["unfinished"]),
            (&json!(1), &json!(false))
        );

        let listed = call(&registry, "schedule_list", json!({})).await;
        let mut outcomes = Vec::new();
        for schedule in listed["schedules"].as_array().unwrap() {
            let input = json!({"schedule_id": schedule["id"]});
            let run = call(&registry, "schedule_run", input).await;
            assert_eq!(run["failed"], false, "{run}");
            let name = schedule["name"].as_str().unwrap().to_owned();
            outcomes.push((name, run["outcome"].as_str().unwrap().to_owned()));
        }
        let outcome = |name: &str| {
            outcomes
                .iter()
                .find(|(n, _)| n == name)
                .map(|(_, o)| o.clone())
                .unwrap()
        };
        assert_eq!(outcome("feed_poll"), "no Feed due");
        assert_eq!(outcome("missing_search"), "0 missing Parts due");
        assert_eq!(
            outcome("library_scan"),
            "1 adopted, 0 gone, 0 not recognised in 1 Root"
        );
        assert_eq!(outcome("title_refresh"), "0 followed shows due");
        assert!(outcome("backup").starts_with("made "), "{outcomes:?}");
        assert_eq!(outcome("retention"), "0 Events and 0 Jobs pruned");
        let titles = call(&registry, "title_list", json!({})).await;
        assert_eq!(titles["total"], 1, "the scan took it in: {titles}");
        let backups = call(&registry, "backup_list", json!({})).await;
        assert_eq!(backups["backups"].as_array().unwrap().len(), 1);

        let inside = json!({"root_id": "inside", "path": film});
        let refused = try_call(&registry, "root_add", inside).await.unwrap_err();
        assert!(refused.message.starts_with("path:"), "{refused:?}");
        let missing = json!({"root_id": "gone", "path": dir.path().join("not-there")});
        let refused = try_call(&registry, "root_add", missing).await.unwrap_err();
        assert!(refused.message.contains("no folder"), "{refused:?}");

        let old = json!({
            "roots": {"media": {"path": media}},
            "default_root": "media",
            "scan_interval_hours": 6,
        });
        let changes = json!([{"kind": "library", "id": "library", "item": old}]);
        let plan = call(&registry, "config_plan", json!({"changes": changes})).await;
        let errors = plan["errors"].to_string();
        assert!(errors.contains("library_scan Schedule"), "{errors}");
    }

    #[test]
    fn an_old_interval_setting_is_refused_naming_its_schedule() {
        for (flag, schedule) in [
            ("indexers.feed_interval_minutes=5", "feed_poll"),
            ("indexers.search_interval_hours=5", "missing_search"),
            ("engine.refresh_interval_hours=5", "title_refresh"),
            ("backups.every_hours=5", "backup"),
        ] {
            let settings = Settings::from_sources(None, [], &[flag.to_owned()]).unwrap();
            let Err(error) = crate::app(settings) else {
                panic!("{flag} loaded");
            };
            assert!(error.to_string().contains(schedule), "{flag}: {error}");
        }
    }
}
