//! Settings a later build removed: a start drops each from `settings.yaml` before settings load,
//! which refuses a key it does not know. Nothing reads what they held.

use crate::folders::Folders;

/// Section and key.
const GONE: [(&str, &str); 2] = [
    ("compare", "lock_never_upgraded"),
    ("schedules", "search_every"),
];

/// Whether it rewrote the file. Blocks on file I/O.
pub(crate) fn run(folders: &Folders) -> anyhow::Result<bool> {
    let mut dropped = false;
    for (section, key) in GONE {
        dropped |= bowerbird_settings::remove_keys_before_load(&folders.state, section, &[key])?;
    }
    Ok(dropped)
}

#[cfg(test)]
mod tests {
    use bowerbird_compare::CompareSettings;
    use bowerbird_engine::ScheduleSettings;
    use bowerbird_settings::{SETTINGS_FILE, Settings};

    use super::*;

    #[test]
    fn a_start_drops_the_settings_no_longer_there_and_keeps_the_rest() {
        let dir = tempfile::tempdir().unwrap();
        let folders = Folders::under(dir.path());
        std::fs::create_dir_all(&folders.state).unwrap();
        std::fs::write(
            folders.state.join(SETTINGS_FILE),
            "compare:\n  lock_never_upgraded: true\nschedules:\n  search_every: 1h\n  ask_if_still_wanted_after: 7d\n",
        )
        .unwrap();
        assert!(run(&folders).unwrap());
        assert!(!run(&folders).unwrap(), "a second start rewrites nothing");

        let mut settings = Settings::load(&folders.state).unwrap();
        settings.section::<CompareSettings>().unwrap();
        let schedules = settings.section::<ScheduleSettings>().unwrap().get();
        assert_eq!(
            schedules.ask_if_still_wanted_after,
            bowerbird_core::Span::days(7)
        );
        settings.finish().unwrap();
    }
}
