//! How the pages look. The server only stores the choice; the pages read it and paint
//! themselves from `ui/src/palettes.json`.

use bowerbird_settings::SettingsSection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct PagesSettings {
    /// The colors every page is drawn in.
    pub palette: Palette,
}

/// One per entry of `ui/src/palettes.json`, in its order.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Palette {
    #[default]
    ScreeningRoom,
    Classic,
    ArtDecoPalace,
    AmberTerminal,
    ReelCans,
}

impl SettingsSection for PagesSettings {
    const KEY: &'static str = "pages";
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    use bowerbird_core::{CallContext, Caller};
    use serde_json::{Value, json};

    /// The pages paint from palettes.json by the saved name, so a name the server offers that
    /// the file lacks would leave a page without colors.
    #[tokio::test]
    async fn the_palettes_offered_are_the_palettes_the_pages_hold() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../ui/src/palettes.json");
        let text = fs::read_to_string(&path).expect("palettes.json is readable");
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
            .find(|field| field["key"] == "pages")
            .and_then(|pages| pages["fields"].as_array())
            .and_then(|fields| fields.iter().find(|field| field["key"] == "pages.palette"))
            .expect("pages.palette is a field")
            .clone();
        let choices: Vec<&str> = field["choices"]
            .as_array()
            .expect("choices")
            .iter()
            .filter_map(Value::as_str)
            .collect();
        let names: Vec<&str> = file
            .iter()
            .filter_map(|palette| palette["name"].as_str())
            .collect();
        assert_eq!(choices, names);
        assert_eq!(
            field["default"], names[0],
            "the first palette is the default"
        );
    }
}
