//! What a start rewrites of an older build's files, before settings and Config load them.

use crate::folders::Folders;
use crate::{frequency_rewrite, gone_settings, scoring_rewrite, tracker_rename};

/// What [`rewrite`] did: logged once logging is up.
pub(crate) struct Rewritten {
    renamed: tracker_rename::Renamed,
    frequencies: frequency_rewrite::Rewritten,
    scoring: bool,
    gone: bool,
}

impl Rewritten {
    pub(crate) fn log(&self) {
        self.renamed.log();
        self.frequencies.log();
        if self.scoring {
            tracing::info!(
                "the older ranking settings rewritten: points per language, and scoring"
            );
        }
        if self.gone {
            tracing::info!("settings.yaml rewritten: settings removed or renamed since");
        }
    }
}

/// Each step is safe to run again. Blocks on file I/O.
pub(crate) fn rewrite(folders: &Folders) -> anyhow::Result<Rewritten> {
    Ok(Rewritten {
        // First: it moves the old folders and section the next one reads.
        renamed: tracker_rename::run(folders)?,
        frequencies: frequency_rewrite::run(folders)?,
        scoring: scoring_rewrite::run(folders)?,
        gone: gone_settings::run(folders)?,
    })
}

#[cfg(test)]
mod tests {
    use bowerbird_core::id::UserId;
    use bowerbird_core::{CallContext, Caller};
    use bowerbird_settings::{Field, Origin, SETTINGS_FILE};
    use serde_json::json;

    use super::*;

    fn keys(fields: &[Field], out: &mut Vec<String>) {
        for field in fields {
            if field.fields.is_empty() {
                out.push(field.key.clone());
            }
            keys(&field.fields, out);
        }
    }

    /// The guard for a setting removed or renamed: docs/conventions/rust.md, Settings.
    #[tokio::test]
    async fn a_file_with_every_setting_an_older_build_saved_starts_and_sets_each_one() {
        let dir = tempfile::tempdir().unwrap();
        let folders = Folders::under(dir.path());
        std::fs::create_dir_all(&folders.state).unwrap();
        let saved = include_str!("../tests/fixtures/older_settings/settings.yaml");
        std::fs::write(folders.state.join(SETTINGS_FILE), saved).unwrap();
        rewrite(&folders).unwrap();

        let app = crate::try_app_in(dir.path(), crate::SourceConstants::default())
            .expect("a setting was removed or renamed: see Settings in docs/conventions/rust.md");
        let view = app.saved.view().unwrap();
        let mut all = Vec::new();
        keys(&view.fields, &mut all);
        all.retain(|key| !matches!(app.saved.running().origins.get(key), Some(Origin::File(_))));
        assert!(
            all.is_empty(),
            "not set by tests/fixtures/older_settings/settings.yaml: add a new setting there; a \
             renamed one lost its value at the start: {all:?}"
        );
    }

    /// What an older build stored under other names, and the file it is in stays as it was.
    #[tokio::test]
    async fn an_older_trackers_seeding_and_an_email_without_a_switch_read_as_on() {
        let dir = tempfile::tempdir().unwrap();
        let folders = Folders::under(dir.path());
        let trackers = folders.state.join("config/trackers");
        std::fs::create_dir_all(&trackers).unwrap();
        let settings = include_str!("../tests/fixtures/older_settings/settings.yaml");
        let switch = "  lets_encrypt:\n    enabled: true\n";
        assert!(settings.contains(switch));
        std::fs::write(
            folders.state.join(SETTINGS_FILE),
            settings.replace(switch, ""),
        )
        .unwrap();
        let tracker = include_str!("../tests/fixtures/older_settings/tracker.yaml");
        let file = trackers.join("older.yaml");
        std::fs::write(&file, tracker).unwrap();
        rewrite(&folders).unwrap();

        let app = crate::try_app_in(dir.path(), crate::SourceConstants::default()).unwrap();
        let server = app.saved.view().unwrap().values["server"].clone();
        let server: crate::ServerSettings = serde_json::from_value(server).unwrap();
        assert!(server.lets_encrypt_name().is_some(), "Let's Encrypt");

        let context = CallContext {
            caller: Caller::User(UserId::generate()),
        };
        let input = json!({"kind": "tracker"});
        let listed = app.registry.call(context, "config_list", input).await;
        let listed = listed.unwrap();
        let item = &listed["kinds"][0]["items"][0]["item"];
        assert_eq!(
            item["seeding"],
            json!({"enabled": true, "ratio": 2, "seed_time": "5d"}),
            "{listed}"
        );
        assert_eq!(item["hit_and_run_threshold"], "10%", "{listed}");
        assert_eq!(item["cross_seeding"], json!({"enabled": true}), "{listed}");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), tracker);
    }
}
