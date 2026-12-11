use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::id::TitleId;
use crate::text_enum::text_enum;

text_enum! {
    pub enum Kind ("kind") {
        Film = "film",
        Series = "series",
        DailyShow = "daily_show",
        Anime = "anime",
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Title {
    pub id: TitleId,
    pub kind: Kind,
    pub name: String,
    pub year: Option<u16>,
}
