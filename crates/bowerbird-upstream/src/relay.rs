//! The relay's answer format: JSON, gzipped by the relay. A film or show is its
//! `TitleMetadata`; a search is a list of `SearchRow`. The upstream mappings target
//! `TitleMetadata`, never the format, so the two paths cannot disagree.

use crate::metadata_types::metadata::{
    EpisodeOrderName, SearchRow, ShowStatus, ShowType, TitleMetadata,
};
use serde_json::Value;

/// The relay's paths, as `/about` lists them. A prefix ending in `/` takes an id after it.
pub const FILM_PATHS: [&str; 4] = ["/search/film", "/film/tmdb/", "/film/imdb/", "/film/tvdb/"];
pub const SHOW_PATHS: [&str; 5] = [
    "/search/show",
    "/show/tvdb/",
    "/show/tmdb/",
    "/show/imdb/",
    "/show/slug/",
];
/// A show as TMDB lists it, with TMDB's own numbering: [`SHOW_PATHS`] answer from TheTVDB.
pub const TMDB_SHOW_PATHS: [&str; 3] = ["/tmdb-show/tmdb/", "/tmdb-show/imdb/", "/tmdb-show/tvdb/"];

/// The longest search text the relay takes, in characters, once [`spelled`].
pub const MAX_SEARCH: usize = 200;

/// A search's one spelling, which the relay keys its cache by: words split on any space,
/// joined by one, in lower case. Both upstreams search without regard to case or spacing.
pub fn spelled(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// An answer that is not a relay Title or search.
#[derive(Debug, thiserror::Error)]
#[error("not the relay's format: {0}")]
pub struct FormatError(#[from] serde_json::Error);

/// A film or a show, as the relay serves it.
pub fn encode(title: &TitleMetadata) -> Result<Vec<u8>, FormatError> {
    Ok(serde_json::to_vec(title)?)
}

/// A search's results, as the relay serves them: each a [`SearchRow`].
pub fn encode_search(titles: &[TitleMetadata]) -> Result<Vec<u8>, FormatError> {
    let rows: Vec<SearchRow> = titles.iter().cloned().map(SearchRow::from).collect();
    Ok(serde_json::to_vec(&rows)?)
}

/// A film or a show from the relay.
pub fn decode(bytes: &[u8]) -> Result<TitleMetadata, FormatError> {
    let mut title: Value = serde_json::from_slice(bytes)?;
    skip_unknown(&mut title);
    Ok(serde_json::from_value(title)?)
}

/// A search's results from the relay.
pub fn decode_search(bytes: &[u8]) -> Result<Vec<TitleMetadata>, FormatError> {
    let rows: Vec<SearchRow> = serde_json::from_slice(bytes)?;
    Ok(rows.into_iter().map(TitleMetadata::from).collect())
}

/// An older client reads a newer relay's answer: a show status or show type it has
/// no word for is unknown, an episode order it has no word for is left out. An unknown field
/// is skipped by serde itself; an unknown kind is refused.
fn skip_unknown(title: &mut Value) {
    fn known<T: std::str::FromStr>(value: &Value) -> bool {
        value.as_str().is_some_and(|word| word.parse::<T>().is_ok())
    }
    if let Some(status) = title.get_mut("status")
        && !known::<ShowStatus>(status)
    {
        *status = Value::Null;
    }
    if let Some(show_type) = title.pointer_mut("/facts/show_type")
        && !known::<ShowType>(show_type)
    {
        *show_type = Value::Null;
    }
    if let Some(Value::Array(orders)) = title.get_mut("orders") {
        orders.retain(|order| order.get("order").is_some_and(known::<EpisodeOrderName>));
    }
}
