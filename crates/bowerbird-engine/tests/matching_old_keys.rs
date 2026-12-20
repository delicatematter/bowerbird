//! #2938: a key stored under a name an older build used is left out, not read and not an error.

use bowerbird_engine::MatchingSettings;
use bowerbird_settings::{SETTINGS_FILE, Settings};

/// Mutation: an old key read as its new one: the rule is off.
#[test]
fn a_value_under_an_old_key_is_not_read_and_does_not_stop_a_start() {
    let dir = tempfile::tempdir().unwrap();
    let file = "matching:\n  audio: false\n  replace_length: false\n  extras: false\n";
    std::fs::write(dir.path().join(SETTINGS_FILE), file).unwrap();
    let mut settings = Settings::load(dir.path()).unwrap();
    let matching = settings.section::<MatchingSettings>().unwrap();
    settings.finish().unwrap();
    let matching = matching.get();
    assert!(matching.refuse_video_without_audio);
    assert!(matching.refuse_replacement_of_other_length);
    assert!(matching.refuse_extras);
}
