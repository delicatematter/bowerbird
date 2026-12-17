use bowerbird_core::plugin::{MetadataSource, TitleMetadata, TitleQuery};
use bowerbird_core::{ExternalIds, Frequency, Kind, OperationError};
use bowerbird_http::MetadataClient;
use bowerbird_upstream::relay;
use futures::FutureExt as _;
use futures::future::BoxFuture;

/// The relay's own paths (bowerbird-relay#16): one answer per search, film or show, in the
/// relay's format whichever upstream it came from.
pub struct RelayFormat {
    client: MetadataClient,
}

/// The longest search text the relay takes, in characters.
const MAX_SEARCH: usize = 200;

impl RelayFormat {
    /// `client` asks the relay's own paths: `MetadataClient::relayed` with no upstream.
    pub fn new(client: MetadataClient) -> Self {
        Self { client }
    }

    /// The path for `ids`, or `None` when no own path takes them. Shows take the IMDb id
    /// before TMDB's, as TheTVDB's own lookup does.
    pub fn path(kind: Kind, ids: &ExternalIds) -> Option<String> {
        let imdb = || (ids.imdb_id.as_deref()).and_then(bowerbird_core::title::imdb_id);
        if kind.is_show() {
            if let Some(id) = ids.tvdb_id {
                return Some(format!("/show/tvdb/{id}"));
            }
            if let Some(id) = imdb() {
                return Some(format!("/show/imdb/{id}"));
            }
            return ids.tmdb_id.map(|id| format!("/show/tmdb/{id}"));
        }
        if let Some(id) = ids.tmdb_id {
            return Some(format!("/film/tmdb/{id}"));
        }
        imdb().map(|id| format!("/film/imdb/{id}"))
    }
}

/// As the relay keys a search: lower case, spaces trimmed and collapsed, at most
/// [`MAX_SEARCH`] characters. Its edge caches by the literal URL.
fn searched(name: &str) -> String {
    let words = name.split_whitespace().collect::<Vec<_>>().join(" ");
    let cut: String = words.to_lowercase().chars().take(MAX_SEARCH).collect();
    cut.trim_end().to_owned()
}

impl MetadataSource for RelayFormat {
    fn search<'a>(
        &'a self,
        query: &'a TitleQuery,
    ) -> BoxFuture<'a, Result<Vec<TitleMetadata>, OperationError>> {
        async move {
            let path = if query.kind.is_show() {
                "/search/show"
            } else {
                "/search/film"
            };
            let mut params = vec![("q", searched(&query.name))];
            if let Some(year) = query.year {
                params.push(("year", year.to_string()));
            }
            self.client
                .get_read(path, &params, relay::decode_search)
                .await
        }
        .boxed()
    }

    fn lookup<'a>(
        &'a self,
        kind: Kind,
        ids: &'a ExternalIds,
    ) -> BoxFuture<'a, Result<TitleMetadata, OperationError>> {
        async move {
            // Unreached through `Relay::lookup`, which sends such ids to the pass-through clients.
            let path = Self::path(kind, ids).ok_or_else(|| {
                OperationError::new(
                    bowerbird_core::ErrorKind::InvalidInput,
                    format!("no id the relay looks a {kind} up by"),
                )
            })?;
            self.client.get_read(&path, &[], relay::decode).await
        }
        .boxed()
    }

    fn requests_sent(&self) -> u64 {
        self.client.requests_sent()
    }

    fn calls_allowed(&self) -> Option<Frequency> {
        Some(self.client.calls_allowed())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_search_goes_out_as_the_relay_keys_it() {
        assert_eq!(searched("  Made   Up\tFilm "), "made up film");
        let long = format!("{} b", "a".repeat(199));
        assert_eq!(searched(&long), "a".repeat(199), "cut at 200, then trimmed");
        assert_eq!(
            searched(&"é".repeat(300)).chars().count(),
            200,
            "characters, not bytes"
        );
    }

    #[test]
    fn each_id_kind_has_its_path() {
        let ids = |tmdb: Option<u64>, imdb: Option<&str>, tvdb: Option<u64>| ExternalIds {
            tmdb_id: tmdb,
            imdb_id: imdb.map(str::to_owned),
            tvdb_id: tvdb,
        };
        let path = |kind, ids: &ExternalIds| RelayFormat::path(kind, ids);
        let all = ids(Some(1), Some("tt0000002"), Some(3));
        assert_eq!(path(Kind::Film, &all).as_deref(), Some("/film/tmdb/1"));
        assert_eq!(path(Kind::Show, &all).as_deref(), Some("/show/tvdb/3"));
        let outside = ids(Some(1), Some("tt0000002"), None);
        assert_eq!(
            path(Kind::Show, &outside).as_deref(),
            Some("/show/imdb/tt0000002")
        );
        assert_eq!(
            path(Kind::Film, &ids(None, Some("tt0000002"), None)).as_deref(),
            Some("/film/imdb/tt0000002")
        );
        assert_eq!(
            path(Kind::Show, &ids(Some(1), None, None)).as_deref(),
            Some("/show/tmdb/1")
        );
        assert_eq!(
            path(Kind::Film, &ids(None, None, Some(3))),
            None,
            "no own path"
        );
        assert_eq!(
            path(Kind::Film, &ids(None, Some("1/2"), None)),
            None,
            "not an IMDb id"
        );
    }
}
