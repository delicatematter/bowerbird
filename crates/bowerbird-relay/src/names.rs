use std::fmt;

/// An upstream's name, the first path segment clients call: `tmdb`, `tvdb`.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct UpstreamName(String);

impl UpstreamName {
    /// Lowercase letters, digits and `-`, since the name is a path segment and a label.
    pub fn parse(raw: &str) -> Option<Self> {
        let ok = !raw.is_empty()
            && raw
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
        ok.then(|| Self(raw.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for UpstreamName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// One question, however it was spelled: an own path and query (`/film/tmdb/1`), or for an answer
/// passed through the upstream first (`tmdb /movie/1 a=1&b=2`). Never holds a key.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct CacheKey(String);

impl CacheKey {
    pub fn new(upstream: &UpstreamName, path: &str, query: &str) -> Self {
        Self(format!("{upstream} {path} {query}"))
    }

    pub(crate) fn own(path_and_query: String) -> Self {
        Self(path_and_query)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}
