use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::id::TitleId;
use crate::text_enum;

text_enum! {
    pub enum Kind ("kind") {
        Film = "film",
        Series = "series",
        DailyShow = "daily_show",
        Anime = "anime",
    }
}

impl Kind {
    /// A show: a Title whose Parts are episodes, announced over time.
    pub fn is_show(self) -> bool {
        self != Self::Film
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Title {
    pub id: TitleId,
    pub kind: Kind,
    pub name: String,
    pub year: Option<u16>,
    /// Empty until a metadata source matches the Title.
    #[serde(default)]
    pub ids: ExternalIds,
    /// An image URL from the metadata source.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub poster: Option<String>,
    /// Other names the metadata source knows it by: the original title and alternative
    /// titles. A Release under any of them is the Title's.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub aliases: Vec<String>,
}

/// A Title's ids in outside databases. Indexers search by them, so a match does not
/// hang on how a name is spelled.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub struct ExternalIds {
    pub tmdb_id: Option<u64>,
    /// With the `tt` prefix.
    pub imdb_id: Option<String>,
    /// TheTVDB's, for shows: the id television Indexers search by.
    pub tvdb_id: Option<u64>,
}

/// Letters and digits, lowercased. The one form every name comparison uses, so the
/// store, match and `title_match` cannot disagree about `Spider-Man: No Way Home`.
pub fn comparable(name: &str) -> String {
    let kept = name.chars().filter(|c| c.is_alphanumeric());
    kept.flat_map(char::to_lowercase).collect()
}

#[cfg(test)]
mod tests {
    use super::comparable;

    #[test]
    fn comparable_names() {
        assert_eq!(comparable("Spider-Man: No Way Home"), "spidermannowayhome");
        assert_eq!(
            comparable("Spider-Man - No Way Home"),
            comparable("Spider Man: No Way Home")
        );
        assert_eq!(
            comparable("Spider.Man.No.Way.Home"),
            comparable("Spider Man: No Way Home")
        );
    }
}
