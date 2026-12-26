use bowerbird_core::tidy::TidyLimit;
use bowerbird_core::{Size, ValidationError, text_enum};
use bowerbird_settings::SettingsSection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// How much the Tidy rules delete by themselves, all of them together. With no limit no rule
/// deletes by itself.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
#[schemars(extend("x-order" = ["limit_size", "limit_titles", "limit_every"]))]
pub struct TidySettings {
    /// The most to delete, in size.
    ///
    /// A Title larger than this waits for you. Empty: size is not limited.
    #[schemars(example = &"50GB")]
    pub limit_size: Option<Size>,
    /// The most Titles to delete.
    ///
    /// Empty: their number is not limited.
    #[schemars(range(min = 1))]
    pub limit_titles: Option<u32>,
    /// What the limit is for: any day, or any 7 days.
    pub limit_every: LimitEvery,
}

text_enum! {
    /// How long a limit runs.
    pub enum LimitEvery ("limit's time") {
        Day = "day",
        Week = "week",
    }
}

impl Default for TidySettings {
    fn default() -> Self {
        Self {
            limit_size: Some(Size::from_bytes(50_000_000_000)),
            limit_titles: None,
            limit_every: LimitEvery::Week,
        }
    }
}

impl SettingsSection for TidySettings {
    const KEY: &'static str = "tidy";

    fn validate(&self) -> Vec<ValidationError> {
        let mut errors = Vec::new();
        if self.limit_size.is_some_and(|size| size.bytes() == 0) {
            errors.push(ValidationError::new("tidy.limit_size", "a size over 0"));
        }
        if self.limit_titles == Some(0) {
            errors.push(ValidationError::new("tidy.limit_titles", "at least 1"));
        }
        errors
    }
}

impl TidySettings {
    pub fn limit(&self) -> TidyLimit {
        let days = match self.limit_every {
            LimitEvery::Day => 1,
            LimitEvery::Week => 7,
        };
        TidyLimit {
            bytes: self.limit_size.map(Size::bytes),
            titles: self.limit_titles,
            window: days * 86_400,
        }
    }
}
