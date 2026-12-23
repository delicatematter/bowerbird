//! For other crates' tests: a Library whose files on disk are Titles nobody asked for.

use bowerbird_core::id::MediaPathId;
use bowerbird_core::store::StoreError;
use bowerbird_core::{Kind, OperationError, TagOrigin};
use bowerbird_wants::{tag, want};
use rusqlite::Connection;

use crate::film_matcher::Unmatchable;
use crate::folder_id;
use crate::library_scan::{
    LibraryScan, LibraryScanInput, LibraryScanOutput, MediaPathUnmatched, counted, read_unmatched,
};
use crate::media_file::{self, Adoption, Joins};
use crate::unmatched::{self, settle};

impl LibraryScan {
    /// [`Self::scan`], then [`take_found`], as if the scan had made the Titles itself. A second
    /// scan reads the taken files' headers.
    pub async fn scan_taking(
        &self,
        input: LibraryScanInput,
    ) -> Result<LibraryScanOutput, OperationError> {
        let mut output = self.scan(input).await?;
        let mut took = false;
        for (media_path_id, scanned) in &mut output.media_paths {
            let id = media_path_id.clone();
            let taken = (self.store.clone())
                .call(move |connection| {
                    let transaction = connection.transaction()?;
                    let taken = take_found(&transaction, &id)?;
                    transaction.commit()?;
                    Ok(taken)
                })
                .await?;
            took |= !taken.adopted.is_empty();
            scanned.adopted_list.extend(taken.adopted);
            scanned.adopted = scanned.adopted_list.len().try_into().unwrap_or(u32::MAX);
            let listed = &mut scanned.unmatched_list;
            listed.retain(|u| u.reason != Unmatchable::NotImported);
            listed.extend(taken.unmatched);
            listed.sort_by(|a, b| a.path.cmp(&b.path));
            scanned.unmatched = counted(listed);
        }
        if took {
            self.scan(LibraryScanInput::default()).await?;
        }
        Ok(output)
    }
}

/// Makes a Title with no Want of every film and show the scans found in `media_path_id`, by its
/// name on disk, as the scans of older builds did.
pub fn take_found(
    connection: &Connection,
    media_path_id: &MediaPathId,
) -> Result<Adoption, StoreError> {
    let rows = read_unmatched(
        connection,
        &format!(
            "SELECT path, body FROM library_unmatched WHERE media_path_id = ?1 AND {} ORDER BY path",
            unmatched::NOT_IGNORED
        ),
        [media_path_id.as_str()],
    )?;
    let mut taken = Adoption::default();
    for row in rows {
        let MediaPathUnmatched {
            path,
            stored: Some(stored),
            ..
        } = row
        else {
            continue;
        };
        let served = stored.served();
        let (kind, name, year, ids) = (served.kind, &served.name, served.year, &served.ids);
        let folder = match kind {
            Kind::Show => Some(path.as_str()),
            Kind::Film => path.as_str().rsplit_once('/').map(|(folder, _)| folder),
        };
        let by_folder = folder.is_some_and(|folder| folder_id::read(folder).1.is_some());
        let found = if by_folder {
            want::title_for_folder_id(connection, kind, name, year, ids)?
        } else {
            want::title_for(connection, kind, name, year, ids)?
        };
        let Some((title_id, created)) = found else {
            continue;
        };
        if let Some(numbering) = stored.numbering().tag().filter(|_| created) {
            tag::set(connection, &title_id, &numbering, TagOrigin::Added)?;
        }
        settle(connection, media_path_id, &path)?;
        let (films, shows) = stored.into_found(&path);
        let joins = Joins::Picked(&title_id);
        let mut adoption = media_file::adopt(connection, media_path_id, films, shows, joins, &[])?;
        if let Some(first) = adoption.adopted.first_mut() {
            first.title_created = created;
        }
        taken.extend(adoption);
    }
    unmatched::warn_not_imported(connection)?;
    Ok(taken)
}
