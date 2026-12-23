//! The first start saves the Profiles Bowerbird ships as Config items, once: each is then a
//! person's own to edit, rename and remove. An older build held others in its binary, so its
//! install keeps those and every Title the Profile it had: `1080p` becomes `1080p-web` with any
//! edits, and a `4k` nothing names is gone.

use std::path::Path;

use bowerbird_core::id::ProfileId;
use bowerbird_core::store::{Store, StoreError};
use bowerbird_core::{Library, Profile};
use bowerbird_profiles::{RETIRED, older_profiles, shipped_profiles};
use bowerbird_settings::config::{
    ids_before_load, is_set_up, mark_set_up, rename_before_load, rewrite_before_load,
    write_before_load,
};
use rusqlite::Connection;
use serde_json::{Value, json};

const FOR_FILES_FOUND: &str = "profile_for_files_found_on_disk";

/// Marked done at its end, and each step can run again, so the next start finishes a crashed
/// one. Blocks on file I/O and the store.
pub(crate) fn run(config_dir: &Path, store: &Store) -> anyhow::Result<()> {
    if is_set_up::<Profile>(config_dir)? {
        return Ok(());
    }
    let saved = ids_before_load::<Profile>(config_dir)?;
    let set = if saved.is_empty() && store.call_at_start(|connection| is_new(connection))? {
        shipped_profiles()
    } else {
        older_profiles()
    };
    let is_saved = |id: &str| saved.iter().any(|saved| saved == id);
    for one in &RETIRED {
        let id = ProfileId::new(one.id);
        // One saved under the new name has numbers of its own.
        if let Some(now) = one.now.filter(|now| !is_saved(now)) {
            let to = ProfileId::new(now);
            store.call_at_start(|connection| {
                let transaction = connection.transaction()?;
                rename(&transaction, &id, &to, false)?;
                Ok(transaction.commit()?)
            })?;
            rewrite_before_load::<Library>(config_dir, Library::ID, |library| {
                library_names(library, one.id).then(|| {
                    let mut library = library.clone();
                    library[FOR_FILES_FOUND] = json!(now);
                    library
                })
            })?;
            // Last: a crash before it leaves a start that does all of this again.
            if is_saved(one.id) {
                rename_before_load::<Profile>(config_dir, one.id, now)?;
            }
        } else if !is_saved(one.id) {
            let mut used = store.call_at_start(|connection| is_named(connection, &id))?;
            rewrite_before_load::<Library>(config_dir, Library::ID, |library| {
                used |= library_names(library, one.id);
                None
            })?;
            if used {
                write_before_load::<Profile>(config_dir, one.id, &json!(one.profile()))?;
            }
        }
    }
    let saved = ids_before_load::<Profile>(config_dir)?;
    for (id, profile) in set {
        if !saved.iter().any(|saved| saved == id.as_str()) {
            write_before_load::<Profile>(config_dir, id.as_str(), &json!(profile))?;
        }
    }
    mark_set_up::<Profile>(config_dir)?;
    tracing::info!("Profiles saved: each is yours to edit, rename and remove");
    Ok(())
}

/// Moves every stored record that names Profile `from` to `to`. With `is_default`, a user who
/// never chose a New Want Profile follows it too.
pub(crate) fn rename(
    connection: &Connection,
    from: &ProfileId,
    to: &ProfileId,
    is_default: bool,
) -> Result<(), StoreError> {
    bowerbird_wants::want::rename_profile(connection, from, to)?;
    bowerbird_engine::rename_profile(connection, from, to)?;
    bowerbird_compare::import::rename_profile(connection, from, to)?;
    if is_default {
        bowerbird_auth::new_want_profile::set_where_none(connection, to)?;
    }
    bowerbird_auth::new_want_profile::rename(connection, from, to)
}

fn library_names(library: &Value, id: &str) -> bool {
    library.get(FOR_FILES_FOUND).and_then(Value::as_str) == Some(id)
}

/// Whether nobody has used this install yet: it has no user and no Title.
fn is_new(connection: &Connection) -> Result<bool, StoreError> {
    Ok(connection.query_row(
        "SELECT NOT EXISTS (SELECT 1 FROM user) AND NOT EXISTS (SELECT 1 FROM title)",
        [],
        |row| row.get(0),
    )?)
}

/// Whether a Title not removed has it, or a user starts new Wants on it.
fn is_named(connection: &Connection, id: &ProfileId) -> Result<bool, StoreError> {
    Ok(
        bowerbird_wants::want::titles_by_profile(connection)?.contains_key(id)
            || bowerbird_auth::new_want_profile::is_anyones(connection, id)?,
    )
}

#[cfg(test)]
#[allow(clippy::disallowed_methods, reason = "tests set up their own files")]
mod tests {
    use std::fs;
    use std::path::Path;

    use bowerbird_core::id::{TitleId, UserId};
    use bowerbird_core::{CallContext, Caller};
    use serde_json::{Value, json};

    async fn call(app: &crate::App, name: &str, input: Value) -> Value {
        let context = CallContext {
            caller: Caller::User(UserId::generate()),
        };
        let answer = app.registry.call(context, name, input).await;
        answer.unwrap_or_else(|error| panic!("{name}: {error:?}"))
    }

    /// An install as an older build left it: a film on `profile_id`, the Library naming it for
    /// files found, and only `saved` in the Profiles' folder.
    async fn older(dir: &Path, profile_id: &str, saved: &[(&str, &str)]) -> TitleId {
        let app = crate::onboarding_steps::app_with_a_media_path(dir).await;
        let film = json!({"kind": "film", "name": "A Film", "year": 2001, "profile_id": "any"});
        let title_id = call(&app, "want_add", film).await["title"]["id"].clone();
        let title_id: TitleId = serde_json::from_value(title_id).expect("title id");
        let (id, profile) = (title_id.clone(), profile_id.to_owned());
        (app.store)
            .call(move |connection| {
                connection.execute(
                    "UPDATE title SET body = json_set(body, '$.profile_id', ?2) WHERE id = ?1",
                    [id.to_string(), profile],
                )?;
                Ok(())
            })
            .await
            .expect("title stored");
        let library = dir.join("state/config/library/library.yaml");
        let mut text = fs::read_to_string(&library).expect("library.yaml");
        text.push_str(&format!("profile_for_files_found_on_disk: {profile_id}\n"));
        fs::write(library, text).expect("library.yaml");
        let folder = dir.join("state/config/profiles");
        fs::remove_dir_all(&folder).expect("Profiles gone");
        fs::create_dir_all(&folder).expect("folder");
        for (id, text) in saved {
            fs::write(folder.join(format!("{id}.yaml")), text).expect("saved");
        }
        title_id
    }

    /// The film's Profile, the Library's, and every Profile's id, after a start.
    async fn after_a_start(dir: &Path, title_id: &TitleId) -> (String, String, Vec<String>) {
        let app = crate::app_in(dir);
        let title = call(&app, "title_get", json!({"title_id": title_id})).await;
        let listed = call(&app, "config_list", json!({"kind": "library"})).await;
        let library = &listed["kinds"][0]["items"][0]["item"]["profile_for_files_found_on_disk"];
        let listed = call(&app, "profile_list", json!({})).await;
        let ids = (listed["profiles"].as_array().expect("profiles").iter())
            .map(|profile| profile["id"].as_str().expect("id").to_owned())
            .collect();
        let text = |id: &Value| id.as_str().expect("an id").to_owned();
        (text(&title["title"]["profile_id"]), text(library), ids)
    }

    const OLDER: [&str; 5] = ["1080p-bluray", "1080p-web", "4k-bluray", "4k-web", "any"];
    const EDITED: &str = "levels:\n- resolution: 1080p\n  target: 6GB/h\n";

    /// The first start and the next one end the same: the film and the Library on `profile_id`,
    /// and the older Profiles and `more` listed, none of the new ones.
    async fn upgrades_to(dir: &Path, film: &TitleId, profile_id: &str, more: &[&str]) {
        let mut ids = [&OLDER[..], more].concat();
        ids.sort_unstable();
        for start in ["the first", "the next"] {
            let (title, library, listed) = after_a_start(dir, film).await;
            assert_eq!((&*title, &*library), (profile_id, profile_id), "{start}");
            assert_eq!(listed, ids, "{start}");
        }
    }

    fn file(dir: &Path, id: &str) -> String {
        fs::read_to_string(dir.join(format!("state/config/profiles/{id}.yaml")))
            .expect("Profile file")
    }

    #[tokio::test]
    async fn titles_on_1080p_follow_it_to_1080p_web() {
        let dir = tempfile::tempdir().expect("temp dir");
        let film = older(dir.path(), "1080p", &[]).await;
        upgrades_to(dir.path(), &film, "1080p-web", &[]).await;
    }

    #[tokio::test]
    async fn an_edited_1080p_becomes_1080p_web_with_its_edits() {
        let dir = tempfile::tempdir().expect("temp dir");
        let film = older(dir.path(), "1080p", &[("1080p", EDITED)]).await;
        upgrades_to(dir.path(), &film, "1080p-web", &[]).await;
        assert_eq!(file(dir.path(), "1080p-web"), EDITED);
    }

    /// Renamed by hand before the upgrade: the old `1080p` and `4k` are gone, and what was
    /// saved is as it was.
    #[tokio::test]
    async fn a_1080p_web_saved_before_the_upgrade_keeps_its_edits() {
        let dir = tempfile::tempdir().expect("temp dir");
        let film = older(dir.path(), "1080p-web", &[("1080p-web", EDITED)]).await;
        upgrades_to(dir.path(), &film, "1080p-web", &[]).await;
        assert_eq!(file(dir.path(), "1080p-web"), EDITED);
    }

    #[tokio::test]
    async fn a_4k_in_use_stays_with_its_level() {
        let dir = tempfile::tempdir().expect("temp dir");
        let film = older(dir.path(), "4k", &[]).await;
        upgrades_to(dir.path(), &film, "4k", &["4k"]).await;
        let app = crate::app_in(dir.path());
        let listed = call(&app, "profile_list", json!({})).await;
        let kept = (listed["profiles"].as_array().expect("profiles").iter())
            .find(|profile| profile["id"] == "4k");
        let level = json!([{"resolution": "2160p", "min": "4GB/h", "max": "45GB/h",
            "target": "10GB/h", "prefer_hdr": true}]);
        assert_eq!(kept.expect("4k listed")["item"]["levels"], level);
    }

    /// Setup runs once: a shipped Profile renamed or removed does not come back.
    #[tokio::test]
    async fn a_shipped_profile_removed_or_renamed_stays_gone() {
        let dir = tempfile::tempdir().expect("temp dir");
        let app = crate::app_in(dir.path());
        let item = json!({"levels": [{"resolution": "2160p"}]});
        let save = json!({"config": [
            {"kind": "profile", "id": "big", "item": item, "renamed_from": "2160p-compressed"},
            {"kind": "profile", "id": "any", "item": null},
        ]});
        assert_eq!(call(&app, "settings_save", save).await["errors"], json!([]));
        drop(app);
        let app = crate::app_in(dir.path());
        let listed = call(&app, "profile_list", json!({})).await;
        let ids: Vec<&Value> = (listed["profiles"].as_array().expect("profiles").iter())
            .map(|profile| &profile["id"])
            .collect();
        assert_eq!(
            ids,
            [
                "1080p-compressed",
                "1080p-lossless",
                "2160p-lossless",
                "big"
            ]
        );
    }
}
