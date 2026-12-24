//! A new install starts in Shadow, so nothing is downloaded before setup's last step. An install
//! from before this keeps the Active it runs in.

use bowerbird_core::Mode;
use bowerbird_settings::SETTINGS_FILE;
use serde_json::json;

use crate::folders::Folders;

/// Whether it saved the mode: only in a state folder with no database, settings or Config yet.
/// Blocks on file I/O.
pub(crate) fn run(folders: &Folders) -> anyhow::Result<bool> {
    for made in ["bowerbird.db", SETTINGS_FILE, "config"] {
        if folders.state.join(made).try_exists()? {
            return Ok(false);
        }
    }
    Ok(bowerbird_settings::rewrite_before_load(
        &folders.state,
        |file| {
            file.insert("server".to_owned(), json!({ "mode": Mode::Shadow }));
            true
        },
    )?)
}

#[cfg(test)]
#[allow(clippy::disallowed_methods, reason = "tests set up their own files")]
mod tests {
    use super::*;

    fn mode(folders: &Folders) -> serde_json::Value {
        let settings = bowerbird_settings::Settings::load(&folders.state).unwrap();
        json!(crate::Loaded::new(settings).unwrap().server.get().mode)
    }

    #[test]
    fn only_a_new_install_starts_in_shadow_and_a_saved_mode_stays() {
        let dir = tempfile::tempdir().unwrap();
        let folders = Folders::under(dir.path());
        assert!(run(&folders).unwrap());
        assert_eq!(mode(&folders), "shadow");

        let file = folders.state.join(SETTINGS_FILE);
        std::fs::write(&file, "server:\n  mode: active\n").unwrap();
        assert!(!run(&folders).unwrap(), "a next start");
        assert_eq!(mode(&folders), "active");
    }

    #[test]
    fn an_install_with_anything_of_its_own_keeps_active() {
        for made in ["bowerbird.db", SETTINGS_FILE, "config"] {
            let dir = tempfile::tempdir().unwrap();
            let folders = Folders::under(dir.path());
            std::fs::write(folders.state.join(made), "").unwrap();
            assert!(!run(&folders).unwrap(), "{made}");
        }
    }
}
