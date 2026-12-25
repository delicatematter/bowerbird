use bowerbird_core::plugin::{MetadataSource, TitleMetadata, TitleQuery};
use bowerbird_core::{ErrorKind, ExternalIds, Frequency, Kind, OperationError};
use bowerbird_http::MetadataClient;
use bowerbird_upstream::relay;
use futures::FutureExt as _;
use futures::future::BoxFuture;

/// The relay's paths: one answer per search, film or show, in the relay's format whichever
/// upstream it came from.
pub struct RelayFormat {
    client: MetadataClient,
}

impl RelayFormat {
    /// `client` is a `MetadataClient::relayed`.
    pub fn new(client: MetadataClient) -> Self {
        Self { client }
    }

    /// The path for `ids`, or `None` when there is none. Shows take the IMDb id before
    /// TMDB's, as TheTVDB's own lookup does.
    fn path(kind: Kind, ids: &ExternalIds) -> Option<String> {
        if kind.is_show() {
            if let Some(id) = ids.tvdb_id {
                return Some(format!("/show/tvdb/{id}"));
            }
            if let Some(id) = imdb(ids) {
                return Some(format!("/show/imdb/{id}"));
            }
            return ids.tmdb_id.map(|id| format!("/show/tmdb/{id}"));
        }
        ids.tmdb_id
            .map(|id| format!("/film/tmdb/{id}"))
            .or_else(|| Some(format!("/film/imdb/{}", imdb(ids)?)))
    }

    async fn title(&self, path: Option<String>) -> Result<TitleMetadata, OperationError> {
        let path = path.ok_or_else(|| {
            OperationError::new(
                ErrorKind::InvalidInput,
                "no id the relay looks a Title up by",
            )
        })?;
        self.client.get_read(&path, &[], relay::decode).await
    }
}

fn imdb(ids: &ExternalIds) -> Option<String> {
    (ids.imdb_id.as_deref()).and_then(bowerbird_core::title::imdb_id)
}

/// A show as TMDB lists it: its own id first, then the ids it finds a show by.
fn tmdb_show_path(ids: &ExternalIds) -> Option<String> {
    if let Some(id) = ids.tmdb_id {
        return Some(format!("/tmdb-show/tmdb/{id}"));
    }
    if let Some(id) = imdb(ids) {
        return Some(format!("/tmdb-show/imdb/{id}"));
    }
    ids.tvdb_id.map(|id| format!("/tmdb-show/tvdb/{id}"))
}

/// As the relay keys a search, cut to the most it takes. Its edge caches by the literal URL.
fn searched(name: &str) -> String {
    let cut: String = relay::spelled(name)
        .chars()
        .take(relay::MAX_SEARCH)
        .collect();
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
            crate::sources::tmdb_finds(kind, ids)?;
            self.title(Self::path(kind, ids)).await
        }
        .boxed()
    }

    fn tvdb_id_by_slug<'a>(&'a self, slug: &'a str) -> BoxFuture<'a, Result<u64, OperationError>> {
        async move {
            let show = self.title(Some(format!("/show/slug/{slug}"))).await?;
            show.ids
                .tvdb_id
                .ok_or_else(|| self.client.unreadable("a show with no TheTVDB id"))
        }
        .boxed()
    }

    fn tmdb_show<'a>(
        &'a self,
        ids: &'a ExternalIds,
    ) -> BoxFuture<'a, Result<Option<TitleMetadata>, OperationError>> {
        async move { crate::sources::found(self.title(tmdb_show_path(ids)).await) }.boxed()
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
            path(Kind::Film, &ids(None, Some("1/2"), None)),
            None,
            "not an IMDb id"
        );
    }
}
