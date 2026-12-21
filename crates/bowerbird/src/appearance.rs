//! How the pages look. The server only stores the choice; the pages read it and paint
//! themselves from `ui/src/themes.json`.

use bowerbird_settings::SettingsSection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct AppearanceSettings {
    /// The colors every page is drawn in.
    pub theme: Theme,
}

/// One per entry of `ui/src/themes.json`, in its order.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    #[default]
    ScreeningRoom,
    Classic,
    ArtDecoPalace,
    AmberTerminal,
    ReelCans,
}

impl SettingsSection for AppearanceSettings {
    const KEY: &'static str = "appearance";
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    use bowerbird_core::{CallContext, Caller};
    use serde_json::{Value, json};

    /// The pages paint from themes.json by the saved name, so a name the server offers that
    /// the file lacks would leave a page without colors.
    #[tokio::test]
    async fn the_themes_offered_are_the_themes_the_pages_hold() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../ui/src/themes.json");
        let text = fs::read_to_string(&path).expect("themes.json is readable");
        let file: Vec<Value> = serde_json::from_str(&text).expect("it parses");
        let (_dir, app) = crate::test_app();
        let context = CallContext {
            caller: Caller::User(bowerbird_core::id::UserId::generate()),
        };
        let settings = app
            .registry
            .call(context, "settings_get", json!({}))
            .await
            .expect("settings_get answers");
        let field = settings["fields"]
            .as_array()
            .expect("fields")
            .iter()
            .find(|field| field["key"] == "appearance")
            .and_then(|appearance| appearance["fields"].as_array())
            .and_then(|fields| {
                fields
                    .iter()
                    .find(|field| field["key"] == "appearance.theme")
            })
            .expect("appearance.theme is a field")
            .clone();
        let choices: Vec<&str> = field["choices"]
            .as_array()
            .expect("choices")
            .iter()
            .filter_map(Value::as_str)
            .collect();
        let names: Vec<&str> = file
            .iter()
            .filter_map(|theme| theme["name"].as_str())
            .collect();
        assert_eq!(choices, names);
        assert_eq!(field["default"], names[0], "the first theme is the default");
    }
}
