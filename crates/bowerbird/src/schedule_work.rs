//! What each built-in Schedule runs, and how its outcome reads.

use bowerbird_core::schedule::ScheduleName;
use bowerbird_engine::{Engine, MissingSearch, Polls};
use bowerbird_schedules::{Outcome, Run, Work, work};
use bowerbird_store::Retention;

pub fn works(engine: Engine, retention: Retention) -> impl Fn(ScheduleName) -> Work {
    move |name| match name {
        ScheduleName::FeedPoll => feed_poll(engine.clone()),
        ScheduleName::MissingSearch => missing_search(engine.clone()),
        ScheduleName::LibraryScan => library_scan(engine.clone()),
        ScheduleName::TitleRefresh => title_refresh(engine.clone()),
        ScheduleName::Retention => prune(retention.clone()),
    }
}

fn feed_poll(e: Engine) -> Work {
    work(move |run: Run| {
        let engine = e.clone();
        async move { polled(engine.follow(run.started_at).await) }
    })
}

fn missing_search(e: Engine) -> Work {
    work(move |run: Run| {
        let engine = e.clone();
        async move {
            match engine.search_missing(run.started_at, run.asked).await {
                Ok(MissingSearch::NoIndexer) => Ok(Outcome::nothing_if(true, "no Indexer")),
                Ok(MissingSearch::Fed) => Ok(Outcome::nothing_if(
                    true,
                    "skipped: every Indexer has a Feed",
                )),
                Ok(MissingSearch::Due { missing }) => Ok(Outcome::nothing_if(
                    missing == 0,
                    count(missing, "missing Part"),
                )),
                Err(error) => Err(error.to_string()),
            }
        }
    })
}

fn library_scan(e: Engine) -> Work {
    work(move |_: Run| {
        let engine = e.clone();
        async move {
            let Some(scanned) = engine.scan_library().await.map_err(|e| e.message)? else {
                return Ok(Outcome::nothing_if(true, "no Media path"));
            };
            let media_paths = scanned.media_paths.values();
            let (mut adopted, mut gone, mut unmatched, mut refused) = (0, 0, 0, 0);
            for media_path in media_paths {
                adopted += media_path.adopted;
                gone += media_path.gone;
                unmatched += media_path.unmatched;
                refused += usize::from(media_path.refused.is_some());
            }
            let mut said = format!(
                "{adopted} adopted, {gone} gone, {unmatched} not recognised in {}",
                count(scanned.media_paths.len(), "Media path")
            );
            if refused > 0 {
                said.push_str(&format!(", {refused} refused"));
            }
            Ok(Outcome::nothing_if(
                adopted == 0 && gone == 0 && refused == 0,
                said,
            ))
        }
    })
}

fn title_refresh(e: Engine) -> Work {
    work(move |run: Run| {
        let engine = e.clone();
        async move {
            let shows = engine
                .refresh_followed(run.started_at)
                .await
                .map_err(|e| e.to_string())?;
            Ok(Outcome::nothing_if(
                shows == 0,
                count(shows, "followed show"),
            ))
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
                count(n(pruned.events), "Event"),
                count(n(pruned.jobs), "Job")
            );
            if pruned.trimmed > 0 {
                said.push_str(&format!(", {} trimmed", count(n(pruned.trimmed), "Job")));
            }
            if !pruned.held_by.is_empty() {
                said.push_str(&format!(", held by {}", pruned.held_by.join(", ")));
            }
            // `history_pruned` is its record: a `schedule_ran` beside it would say it twice.
            Ok(Outcome::nothing_if(true, said))
        }
    })
}

fn polled(polls: Polls) -> Result<Outcome, String> {
    let Polls {
        feeds,
        read,
        failed,
    } = polls;
    if feeds == 0 {
        return Ok(Outcome::nothing_if(true, "no Feed"));
    }
    match (read, failed) {
        (0, 0) => Ok(Outcome::nothing_if(true, "no Feed due")),
        (0, _) => Err(format!("{} failed", count(failed as usize, "Feed"))),
        // A match starts a Job, which logs its own Events.
        (_, 0) => Ok(Outcome::nothing_if(
            true,
            format!("{} read", count(read as usize, "Feed")),
        )),
        _ => Ok(Outcome::nothing_if(
            false,
            format!("{} read, {failed} failed", count(read as usize, "Feed")),
        )),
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
    use serde_json::{Value, json};

    async fn try_call(
        registry: &Registry,
        name: &str,
        input: Value,
    ) -> Result<Value, OperationError> {
        let context = CallContext {
            caller: Caller::User(bowerbird_core::id::UserId::generate()),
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
        let registry = crate::app_in(dir.path(), &[]).registry;
        let media = dir.path().join("media");
        let film = media.join("The Godfather (1972)");
        std::fs::create_dir_all(&film).unwrap();
        std::fs::write(film.join("The Godfather (1972).mkv"), b"video").unwrap();

        let state = call(&registry, "onboarding_get", json!({})).await;
        assert_eq!(state["unfinished"], true, "{state}");
        let added = json!({"media_path_id": "media", "path": media});
        let media_path = call(&registry, "media_path_add", added).await;
        assert_eq!(media_path["default_media_path"], "media", "{media_path}");
        let state = call(&registry, "onboarding_get", json!({})).await;
        assert_eq!(
            (&state["media_paths"], &state["unfinished"]),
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
        assert_eq!(outcome("feed_poll"), "no Feed");
        assert_eq!(outcome("missing_search"), "no Indexer");
        assert_eq!(
            outcome("library_scan"),
            "1 adopted, 0 gone, 0 not recognised in 1 Media path"
        );
        assert_eq!(outcome("title_refresh"), "0 followed shows");
        assert_eq!(outcome("retention"), "0 Events and 0 Jobs pruned");
        let titles = call(&registry, "title_list", json!({})).await;
        assert_eq!(titles["total"], 1, "the scan took it in: {titles}");

        let inside = json!({"media_path_id": "inside", "path": film});
        let refused = try_call(&registry, "media_path_add", inside)
            .await
            .unwrap_err();
        assert!(refused.message.starts_with("path:"), "{refused:?}");
        let missing = json!({"media_path_id": "gone", "path": dir.path().join("not-there")});
        let refused = try_call(&registry, "media_path_add", missing)
            .await
            .unwrap_err();
        assert!(refused.message.contains("no folder"), "{refused:?}");
    }
}
