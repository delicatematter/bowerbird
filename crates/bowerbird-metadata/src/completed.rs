use bowerbird_core::OperationError;
use bowerbird_core::id::TitleId;
use bowerbird_core::plugin::{MetadataSource, TitleMetadata, TitleQuery};
use bowerbird_core::store::{Store, StoreError};
use bowerbird_core::title::release_names;

use crate::by_name;
use crate::pick::agrees;
use crate::specials::with_tmdb_specials;

/// `metadata` with what one lookup cannot say. Every match and refresh stores what comes out of
/// here, so no unchecked premiere year is ever stored.
pub async fn completed(
    source: &dyn MetadataSource,
    store: &Store,
    title_id: &TitleId,
    metadata: TitleMetadata,
) -> Result<TitleMetadata, StoreError> {
    if metadata.kind.is_show() {
        return with_tmdb_specials(source, store, title_id, metadata).await;
    }
    Ok(with_checked_premiere(source, metadata).await)
}

/// The premiere year stays only when a search for the film's name in that year finds the film
/// and no other of its name. With no answer it goes, until the next refresh.
async fn with_checked_premiere(
    source: &dyn MetadataSource,
    mut metadata: TitleMetadata,
) -> TitleMetadata {
    let Some(year) = metadata.facts.premiere_year else {
        return metadata;
    };
    match alone_in(source, &metadata, year).await {
        Ok(true) => {}
        Ok(false) => metadata.facts.premiere_year = None,
        Err(error) => {
            tracing::warn!(film = %metadata.name, %error, "checking the year of a premiere");
            metadata.facts.premiere_year = None;
        }
    }
    metadata
}

async fn alone_in(
    source: &dyn MetadataSource,
    film: &TitleMetadata,
    year: u16,
) -> Result<bool, OperationError> {
    let query = TitleQuery {
        kind: film.kind,
        name: film.name.clone(),
        year: Some(year),
    };
    let found = by_name::search(source, &query).await?;
    let names = release_names(std::iter::once(&film.name));
    let (own, others): (Vec<_>, Vec<_>) =
        (found.iter()).partition(|result| result.ids.same_title(&film.ids) == Some(true));
    let shared = (others.iter()).any(|other| names.iter().any(|name| agrees(name, other)));
    Ok(!own.is_empty() && !shared)
}

#[cfg(test)]
mod tests {
    use bowerbird_core::fake::FakeMetadataSource;
    use bowerbird_core::plugin::TitleFacts;
    use bowerbird_core::{ErrorKind, ExternalIds, Kind};
    use futures::future::{self, BoxFuture, FutureExt as _};

    use super::*;

    fn film(name: &str, year: u16, premiere_year: Option<u16>, tmdb_id: u64) -> TitleMetadata {
        TitleMetadata {
            ids: ExternalIds {
                tmdb_id: Some(tmdb_id),
                ..ExternalIds::default()
            },
            facts: TitleFacts {
                premiere_year,
                ..TitleFacts::default()
            },
            ..TitleMetadata::new(Kind::Film, name, Some(year))
        }
    }

    #[tokio::test]
    async fn a_premiere_year_stays_only_when_no_other_film_of_the_name_has_it() {
        let ours = || film("Lantern Bay", 2026, Some(2025), 1);
        let originally = TitleMetadata {
            original_name: Some("Lantern Bay".into()),
            ..film("La Baie", 2025, None, 2)
        };
        for (case, titles, expected) in [
            ("alone", vec![ours()], Some(2025)),
            ("the source does not find it", vec![], None),
            (
                "another film of that year",
                vec![ours(), film("Lantern Bay", 2025, None, 2)],
                None,
            ),
            (
                "another that premiered that year",
                vec![ours(), film("Lantern Bay", 2026, Some(2025), 2)],
                None,
            ),
            ("another's original name", vec![ours(), originally], None),
            (
                "a film of that name from 1969",
                vec![ours(), film("Lantern Bay", 1969, None, 2)],
                Some(2025),
            ),
            (
                "another name",
                vec![ours(), film("Lantern Bay Two", 2025, None, 2)],
                Some(2025),
            ),
        ] {
            let source = Lists(titles);
            let checked = with_checked_premiere(&source, ours()).await;
            assert_eq!(checked.facts.premiere_year, expected, "{case}");
        }
        let checked = with_checked_premiere(&Down, ours()).await;
        assert_eq!(checked.facts.premiere_year, None, "no answer");
    }

    /// Finds by year whatever the name, as a loose search does.
    struct Lists(Vec<TitleMetadata>);

    impl MetadataSource for Lists {
        fn search<'a>(
            &'a self,
            query: &'a TitleQuery,
        ) -> BoxFuture<'a, Result<Vec<TitleMetadata>, OperationError>> {
            let dated = |film: &&TitleMetadata| {
                film.year == query.year || film.facts.premiere_year == query.year
            };
            let found = self.0.iter().filter(dated).cloned().collect();
            future::ready(Ok(found)).boxed()
        }

        fn lookup<'a>(
            &'a self,
            kind: Kind,
            ids: &'a ExternalIds,
        ) -> BoxFuture<'a, Result<TitleMetadata, OperationError>> {
            async move {
                let known = FakeMetadataSource {
                    titles: self.0.clone(),
                };
                known.lookup(kind, ids).await
            }
            .boxed()
        }

        fn requests_sent(&self) -> u64 {
            0
        }
    }

    struct Down;

    impl MetadataSource for Down {
        fn search<'a>(
            &'a self,
            _query: &'a TitleQuery,
        ) -> BoxFuture<'a, Result<Vec<TitleMetadata>, OperationError>> {
            future::ready(Err(OperationError::new(ErrorKind::Unavailable, "down"))).boxed()
        }

        fn lookup<'a>(
            &'a self,
            _kind: Kind,
            _ids: &'a ExternalIds,
        ) -> BoxFuture<'a, Result<TitleMetadata, OperationError>> {
            future::ready(Err(OperationError::new(ErrorKind::Unavailable, "down"))).boxed()
        }

        fn requests_sent(&self) -> u64 {
            0
        }
    }
}
