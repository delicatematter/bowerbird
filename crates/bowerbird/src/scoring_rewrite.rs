//! Before settings load, a start gives what an older build wrote its place in the ranking's
//! settings: each name in `engine.languages` gets the default points, and `engine.points` and
//! `engine.min_increase` move to `scoring`. `engine.upgrade_language_when_done`, a setting no
//! longer there, is dropped. No other key is read.

use bowerbird_core::{Language, LanguagePoints, Scoring};
use serde_json::{Map, Value, json};

use crate::folders::Folders;

/// Whether it rewrote the file. Blocks on file I/O.
pub(crate) fn run(folders: &Folders) -> anyhow::Result<bool> {
    Ok(bowerbird_settings::rewrite_before_load(
        &folders.state,
        |file| {
            let listed = list_points(file);
            let dropped = drop_language_switch(file);
            move_scoring(file) || listed || dropped
        },
    )?)
}

/// An entry naming no language stays as written, so the load refuses it by its key.
fn list_points(file: &mut Map<String, Value>) -> bool {
    let entries = (file.get_mut("engine"))
        .and_then(|engine| engine.get_mut("languages"))
        .and_then(Value::as_array_mut);
    let mut rewrote = false;
    for entry in entries.into_iter().flatten() {
        if let Some(language) = entry
            .as_str()
            .and_then(|name| name.parse::<Language>().ok())
        {
            *entry = json!(LanguagePoints::from(language));
            rewrote = true;
        }
    }
    rewrote
}

fn drop_language_switch(file: &mut Map<String, Value>) -> bool {
    let Some(engine) = file.get_mut("engine").and_then(Value::as_object_mut) else {
        return false;
    };
    let dropped = engine.remove("upgrade_language_when_done").is_some();
    if engine.is_empty() {
        file.remove("engine");
    }
    dropped
}

/// A key `scoring` does not have is dropped: its points are gone.
fn move_scoring(file: &mut Map<String, Value>) -> bool {
    let Some(engine) = file.get_mut("engine").and_then(Value::as_object_mut) else {
        return false;
    };
    let (points, increase) = (engine.remove("points"), engine.remove("min_increase"));
    if points.is_none() && increase.is_none() {
        return false;
    }
    if engine.is_empty() {
        file.remove("engine");
    }
    let known = json!(Scoring::default());
    let numbers = |section: Option<Value>| match section {
        Some(Value::Object(numbers)) => numbers,
        _ => Map::new(),
    };
    let gaps = (numbers(increase).into_iter())
        .map(|(kind, number)| (format!("{kind}s_upgrade_threshold"), number));
    let mut moved: Map<String, Value> = (numbers(points).into_iter().chain(gaps))
        .filter(|(key, _)| known.get(key).is_some())
        .collect();
    if !moved.is_empty() {
        moved.extend(numbers(file.remove("scoring")));
        file.insert("scoring".to_owned(), Value::Object(moved));
    }
    true
}

#[cfg(test)]
mod tests {
    use bowerbird_engine::{EngineSettings, ScoringSettings};
    use bowerbird_settings::{SETTINGS_FILE, Settings};

    use super::*;

    #[test]
    fn a_start_carries_the_older_points_and_languages_to_their_new_keys() {
        let dir = tempfile::tempdir().unwrap();
        let folders = Folders::under(dir.path());
        std::fs::create_dir_all(&folders.state).unwrap();
        let file = folders.state.join(SETTINGS_FILE);
        std::fs::write(
            &file,
            "engine:\n  languages: [original, hungarian]\n  points: { hdr: 5, multilanguage: -7 }\n  min_increase: { film: 250 }\n",
        )
        .unwrap();
        assert!(run(&folders).unwrap());
        assert!(!run(&folders).unwrap(), "a second start rewrites nothing");

        let mut settings = Settings::load(&folders.state).unwrap();
        let engine = settings.section::<EngineSettings>().unwrap().get();
        assert_eq!(
            engine.languages,
            [Language::Original, Language::Hungarian].map(LanguagePoints::from)
        );
        let scoring = settings.section::<ScoringSettings>().unwrap().get();
        assert_eq!(
            scoring.points,
            Scoring {
                hdr: 5,
                films_upgrade_threshold: 250,
                ..Scoring::default()
            }
        );
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(!text.contains("multilanguage"), "{text}");
    }

    #[test]
    fn a_start_drops_the_language_switch_of_an_older_build() {
        let dir = tempfile::tempdir().unwrap();
        let folders = Folders::under(dir.path());
        std::fs::create_dir_all(&folders.state).unwrap();
        let file = folders.state.join(SETTINGS_FILE);
        for (written, left) in [
            ("engine:\n  upgrade_language_when_done: false\n", false),
            (
                "engine:\n  languages: [{language: hungarian, points: 5}]\n  upgrade_language_when_done: true\n",
                true,
            ),
        ] {
            std::fs::write(&file, written).unwrap();
            assert!(run(&folders).unwrap());
            let mut settings = Settings::load(&folders.state).unwrap();
            let engine = settings.section::<EngineSettings>().unwrap().get();
            assert_eq!(engine.languages.len(), 1);
            let text = std::fs::read_to_string(&file).unwrap();
            assert_eq!(text.contains("hungarian"), left, "{text}");
            assert!(!text.contains("upgrade_language_when_done"), "{text}");
        }
    }
}
