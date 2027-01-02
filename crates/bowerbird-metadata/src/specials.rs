use bowerbird_core::id::TitleId;
use bowerbird_core::plugin::{MetadataSource, TitleMetadata};
use bowerbird_core::store::{Store, StoreError};
use bowerbird_titles::want;

/// `metadata` with TMDB's list beside it when the Title holds a special `metadata` has no
/// number for, so the match or refresh that takes it can tell which episode that file is.
/// With no answer from TMDB it comes back as it was, and the Warning names the file.
pub(crate) async fn with_tmdb_specials(
    source: &dyn MetadataSource,
    store: &Store,
    title_id: &TitleId,
    metadata: TitleMetadata,
) -> Result<TitleMetadata, StoreError> {
    // A list with no TheTVDB ids is TMDB's own.
    if !metadata.kind.is_show() || metadata.parts.iter().all(|part| part.tvdb_id.is_none()) {
        return Ok(metadata);
    }
    let id = title_id.clone();
    let (mut metadata, asks) = store
        .call(move |connection| {
            let asks = want::holds_unlisted_special(connection, &id, &metadata.parts)?;
            Ok((metadata, asks))
        })
        .await?;
    if asks {
        match source.tmdb_show(&metadata.ids).await {
            Ok(show) => metadata.tmdb_parts = show.map(|show| show.parts).unwrap_or_default(),
            Err(error) => tracing::warn!(%title_id, %error, "asking TMDB for a show's specials"),
        }
    }
    Ok(metadata)
}
