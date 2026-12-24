//! Settings a later build removed or renamed: a start drops or renames each in `settings.yaml`
//! before settings load, which refuses a key it does not know. Nothing reads what a dropped one
//! held.

use serde_json::{Value, json};

use crate::folders::Folders;

/// Section and key.
const GONE: [(&str, &str); 4] = [
    ("compare", "lock_never_upgraded"),
    ("schedules", "search_every"),
    ("downloads", "replace_not_started_after"),
    ("qbittorrent", "save_path"),
];

/// Section, old key and new key.
const RENAMED: [(&str, &str, &str); 2] = [
    ("downloads", "replace_stalled_after", "stuck_after"),
    (
        "matching",
        "skip_names_in_other_languages",
        "refuse_names_in_other_languages",
    ),
];

/// Whether it rewrote the file. Blocks on file I/O.
pub(crate) fn run(folders: &Folders) -> anyhow::Result<bool> {
    let mut rewrote = false;
    for (section, old, new) in RENAMED {
        rewrote |=
            bowerbird_settings::rewrite_section_before_load(&folders.state, section, |held| {
                let mut held = held.as_object()?.clone();
                let value = held.remove(old)?;
                held.entry(new).or_insert(value);
                Some(Value::Object(held))
            })?;
    }
    rewrote |= bowerbird_settings::rewrite_section_before_load(&folders.state, "server", |held| {
        let mut held = held.clone();
        let metrics = held.get_mut("metrics")?;
        *metrics = json!({ "enabled": metrics.as_bool()? });
        Some(held)
    })?;
    for (section, key) in GONE {
        rewrote |= bowerbird_settings::remove_keys_before_load(&folders.state, section, &[key])?;
    }
    Ok(rewrote)
}

#[cfg(test)]
mod tests {
    use bowerbird_compare::CompareSettings;
    use bowerbird_engine::{DownloadSettings, MatchingSettings, ScheduleSettings};
    use bowerbird_indexers::qbittorrent::QbittorrentSettings;
    use bowerbird_settings::{SETTINGS_FILE, Settings};

    use super::*;

    #[test]
    fn a_start_drops_the_settings_no_longer_there_and_keeps_the_values_of_the_rest() {
        let dir = tempfile::tempdir().unwrap();
        let folders = Folders::under(dir.path());
        std::fs::create_dir_all(&folders.state).unwrap();
        std::fs::write(
            folders.state.join(SETTINGS_FILE),
            "compare:\n  lock_never_upgraded: true\nschedules:\n  search_every: 1h\n  ask_if_still_wanted_after: 7d\ndownloads:\n  replace_not_started_after: 2d\n  replace_stalled_after: 5d\nmatching:\n  skip_names_in_other_languages: false\nserver:\n  metrics: false\nqbittorrent:\n  category: tv\n  save_path: /downloads\n",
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
        let downloads = settings.section::<DownloadSettings>().unwrap().get();
        assert_eq!(downloads.stuck_after, bowerbird_core::Span::days(5));
        let matching = settings.section::<MatchingSettings>().unwrap().get();
        assert!(!matching.refuse_names_in_other_languages);
        let server = settings.section::<crate::ServerSettings>().unwrap().get();
        assert!(!server.metrics.enabled);
        let qbittorrent = settings.section::<QbittorrentSettings>().unwrap().get();
        assert_eq!(qbittorrent.category, "tv");
        settings.finish().unwrap();
    }
}
