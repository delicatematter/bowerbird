use bowerbird_core::Title;
use bowerbird_core::plugin::MetadataSource;
use bowerbird_core::store::{Store, StoreError};
use bowerbird_library::{FilesName, files_name, media_file};
use bowerbird_titles::want;

use crate::completed::completed;
use crate::pick::{Matched, NoMatch, find_adopted};

/// The one way an adopted Title is matched without a picked id, so the worker and
/// `title_refresh` cannot disagree: [`find_adopted`] fed the episodes and files' name the
/// store holds for `title`, plus Namesakes for a Title from a plain folder. The outer `Err`
/// is the store's.
pub async fn find_for_adopted(
    source: &dyn MetadataSource,
    store: &Store,
    title: &Title,
) -> Result<Result<Matched, NoMatch>, StoreError> {
    let (id, kind, no_ids) = (title.id.clone(), title.kind, title.ids.is_empty());
    let (on_disk, files) = store
        .call(move |c| {
            let on_disk: Vec<(u32, u32)> = if kind.is_show() {
                // Specials are numbered too differently between sources to rule a show out.
                (want::parts(c, &id)?.iter())
                    .filter_map(|p| Some((p.season.filter(|s| *s > 0)?, p.number?)))
                    .collect()
            } else {
                Vec::new()
            };
            let files = if no_ids {
                let files = media_file::live_of_title(c, &id)?;
                files_name(kind, files.iter().map(|file| file.path.as_str()))
            } else {
                FilesName::Nothing
            };
            Ok((on_disk, files))
        })
        .await?;
    let found = find_adopted(source, title, &on_disk, files).await;
    let Ok(Matched {
        metadata,
        namesakes,
    }) = found
    else {
        return Ok(found);
    };
    Ok(Ok(Matched {
        metadata: completed(source, store, &title.id, metadata).await?,
        namesakes,
    }))
}
