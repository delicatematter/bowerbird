//! One `unknown_key` Warning per key on disk this build leaves out (#1805): a store written by
//! an older build still starts, and a person sees what it dropped.

use std::collections::BTreeSet;
use std::sync::Arc;

use bowerbird_core::store::Store;
use bowerbird_core::{Event, EventBus};
use bowerbird_settings::config::Config;
use bowerbird_settings::{Origin, SavedSettings};
use tokio::sync::broadcast::error::RecvError;

#[derive(Clone)]
pub(crate) struct UnknownKeys {
    pub(crate) saved: Arc<SavedSettings>,
    pub(crate) config: Config,
    pub(crate) store: Store,
    pub(crate) bus: EventBus,
}

impl UnknownKeys {
    /// Raises one for each key found and closes each no longer found.
    pub(crate) async fn check(&self) -> anyhow::Result<()> {
        let (saved, config) = (Arc::clone(&self.saved), self.config.clone());
        let found = tokio::task::spawn_blocking(move || -> anyhow::Result<BTreeSet<String>> {
            let mut found: BTreeSet<String> = (saved.unknown()?.into_iter())
                .map(|(key, origin)| match origin {
                    Origin::Environment(_) => format!("environment: {key}"),
                    _ => format!("settings.yaml: {key}"),
                })
                .collect();
            found.extend(config.unknown_keys()?);
            Ok(found)
        })
        .await??;
        let logged = (self.store)
            .call(move |connection| {
                let transaction = connection.transaction()?;
                let logged = bowerbird_wants::warning::unknown_keys(&transaction, &found)?;
                transaction.commit()?;
                Ok(logged)
            })
            .await?;
        for event in logged {
            self.bus.publish(event);
        }
        Ok(())
    }

    /// A failed check is logged: it must not stop the start.
    pub(crate) async fn start(self) {
        if let Err(error) = self.check().await {
            tracing::warn!(%error, "checking for unknown keys");
        }
        self.follow();
    }

    /// Checks again after each save: it writes its file without the keys it left out.
    fn follow(self) {
        let mut events = self.bus.subscribe();
        tokio::spawn(async move {
            loop {
                match events.recv().await {
                    Ok(logged)
                        if !matches!(
                            logged.event,
                            Event::SettingsSaved { .. } | Event::ConfigApplied { .. }
                        ) => {}
                    Ok(_) | Err(RecvError::Lagged(_)) => {
                        if let Err(error) = self.check().await {
                            tracing::warn!(%error, "checking for unknown keys");
                        }
                    }
                    Err(RecvError::Closed) => break,
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use bowerbird_core::{CallContext, Caller};
    use serde_json::{Value, json};

    /// The reasons of the open `unknown_key` Warnings, each as often as it is open.
    async fn open(app: &crate::App) -> Vec<String> {
        let warnings = (app.store)
            .call(|connection| bowerbird_wants::warning::list(connection))
            .await
            .expect("warnings");
        let mut reasons: Vec<String> = (warnings.into_iter())
            .filter(|warning| warning.kind == bowerbird_core::WarningKind::UnknownKey)
            .filter_map(|warning| warning.reason)
            .collect();
        reasons.sort();
        reasons
    }

    async fn save(app: &crate::App, input: Value) -> Value {
        let context = CallContext {
            caller: Caller::User(bowerbird_core::id::UserId::generate()),
        };
        let answer = app.registry.call(context, "settings_save", input).await;
        answer.expect("settings_save answers")
    }

    /// BEHAVIORS 9.12: a store written with names a later build renamed still starts. Each
    /// old key raises one Warning naming it, a second start raises none again, and a save
    /// that writes the file without it closes it. #2657: a Tracker's `preferred_for` is one, so
    /// a preference saved before points never vanishes unseen.
    #[tokio::test]
    async fn a_store_with_old_names_starts_and_warns_once_per_key() {
        let dir = tempfile::tempdir().expect("temp dir");
        let state = dir.path().join("state");
        let trackers = state.join("config/trackers");
        std::fs::create_dir_all(&trackers).expect("trackers folder");
        std::fs::write(
            state.join("settings.yaml"),
            "retention:\n  events_days: 30\n  jobs: 9d\n",
        )
        .expect("settings.yaml");
        let old = "adapter: tracker_three\nurl: https://tracker.example/\nfeed: false\n\
                   searching:\n  preferred_for:\n  - kind: show\n\
                   seeding:\n  managed: true\n  ratio: 2\n  when: all\n";
        std::fs::write(trackers.join("old.yaml"), old).expect("a Tracker");
        let expected = [
            "settings.yaml: retention.events_days",
            "trackers/old.yaml: feed",
            "trackers/old.yaml: searching.preferred_for",
            "trackers/old.yaml: seeding.when",
            "trackers/old.yaml: url",
        ];

        for _ in 0..2 {
            let app = crate::try_app_in(dir.path(), crate::SourceConstants::default())
                .expect("the start goes on");
            app.unknown_keys.clone().start().await;
            assert_eq!(open(&app).await, expected);
        }

        let app = crate::app_in(dir.path());
        app.unknown_keys.clone().start().await;
        let tracker = json!({"kind": "tracker", "id": "old", "item": {
            "adapter": "tracker_three",
            "site": {"url": "https://tracker.example/", "access": {
                "username": "tracker.old.access.username",
                "password": "tracker.old.access.password",
            }},
            "searching": {"check_new_releases": false},
            "seeding": {"managed": true, "ratio": 2, "remove_when": "all"},
        }});
        let secrets =
            json!({"tracker.old.access.username": "x", "tracker.old.access.password": "x"});
        let values = json!({"retention.events": "30d"});
        let input = json!({"config": [tracker], "values": values, "secrets": secrets});
        let answer = save(&app, input).await;
        assert_eq!(answer["errors"], json!([]), "{answer}");
        let closed = tokio::time::timeout(Duration::from_secs(10), async {
            while !open(&app).await.is_empty() {
                tokio::task::yield_now().await;
            }
        })
        .await;
        assert!(closed.is_ok(), "still open: {:?}", open(&app).await);
    }
}
