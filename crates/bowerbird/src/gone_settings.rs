//! Every setting a later build renamed or removed: docs/conventions/rust.md, Settings.
//!
//! Each start gives `settings.yaml` today's names before settings load, which refuses a key it does
//! not know, and reads environment variables by them.

use bowerbird_secrets::Secrets;
use bowerbird_settings::{OlderNames, Settings, SettingsError};

use crate::folders::Folders;

/// Section and key.
const GONE: [(&str, &str); 6] = [
    ("compare", "lock_never_upgraded"),
    ("schedules", "search_every"),
    ("downloads", "replace_not_started_after"),
    ("qbittorrent", "save_path"),
    ("server", "lets_encrypt"),
    ("server", "lets_encrypt_email"),
];

/// The old dotted key, then the new one, in any section and at any depth.
const RENAMED: [(&str, &str); 6] = [
    ("serve.listen", "server.listen"),
    ("serve.mode", "server.mode"),
    ("auth.public_url", "server.public_url"),
    ("server.metrics", "server.metrics.enabled"),
    ("downloads.replace_stalled_after", "downloads.stuck_after"),
    (
        "matching.skip_names_in_other_languages",
        "matching.refuse_names_in_other_languages",
    ),
];

const OLDER: OlderNames = OlderNames {
    renamed: &RENAMED,
    gone: &GONE,
};

/// Whether it rewrote the file. Blocks on file I/O.
pub(crate) fn run(folders: &Folders) -> anyhow::Result<bool> {
    Ok(bowerbird_settings::rewrite_before_load(
        &folders.state,
        |file| OLDER.rewrite(file),
    )?)
}

/// The settings of a start, after [`run`]. Blocks on file I/O.
pub(crate) fn load(folders: &Folders, secrets: Secrets) -> Result<Settings, SettingsError> {
    let settings = Settings::load(&folders.state)?;
    Ok(settings.with_older_names(&OLDER).with_secrets(secrets))
}

#[cfg(test)]
mod tests {
    use bowerbird_compare::CompareSettings;
    use bowerbird_engine::{DownloadSettings, MatchingSettings, ScheduleSettings};
    use bowerbird_indexers::qbittorrent::QbittorrentSettings;
    use bowerbird_settings::SETTINGS_FILE;

    use super::*;

    #[test]
    fn a_start_drops_the_settings_no_longer_there_and_keeps_the_values_of_the_rest() {
        let dir = tempfile::tempdir().unwrap();
        let folders = Folders::under(dir.path());
        std::fs::create_dir_all(&folders.state).unwrap();
        std::fs::write(
            folders.state.join(SETTINGS_FILE),
            "compare:\n  lock_never_upgraded: true\nschedules:\n  search_every: 1h\n  ask_if_still_wanted_after: 7d\ndownloads:\n  replace_not_started_after: 2d\n  replace_stalled_after: 5d\nmatching:\n  skip_names_in_other_languages: false\nserver:\n  metrics: false\n  lets_encrypt:\n    enabled: true\n  lets_encrypt_email: you@example.com\nqbittorrent:\n  category: tv\n  save_path: /downloads\n",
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
        assert!(!server.custom_certificate.enabled);
        let qbittorrent = settings.section::<QbittorrentSettings>().unwrap().get();
        assert_eq!(qbittorrent.category, "tv");
        settings.finish().unwrap();
    }
}
