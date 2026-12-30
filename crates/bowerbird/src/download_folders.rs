//! The folders setup and a new Media path offer as `download_folder`.

use std::path::PathBuf;
use std::sync::Arc;

use bowerbird_compare::import::ImportSource;
use bowerbird_core::store::Store;
use bowerbird_core::{CallContext, ErrorKind, NoInput, Operation, OperationError, ToolClass};
use bowerbird_engine::DownloadClientNow;
use schemars::JsonSchema;
use serde::Serialize;

#[derive(Debug, Default, PartialEq, Serialize, JsonSchema)]
pub(crate) struct DownloadFolderListOutput {
    /// Where the download client saves with no `download_folder`. Null, as each, with no client
    /// and for a folder no path mapping gives Bowerbird.
    pub(crate) default: Option<PathBuf>,
    /// Where the downloads of the Radarr last imported go: its category's folder.
    pub(crate) radarr: Option<PathBuf>,
    /// As `radarr`, for Sonarr.
    pub(crate) sonarr: Option<PathBuf>,
}

pub(crate) struct DownloadFolderList {
    pub(crate) client: Arc<DownloadClientNow>,
    pub(crate) store: Store,
}

impl Operation for DownloadFolderList {
    const NAME: &'static str = "download_folder_list";
    const AS_WRITTEN: bool = true;
    const DESCRIPTION: &'static str = "The folders downloads are saved in now, as Bowerbird sees \
        them, to give a media path as its download_folder. Asks the download client.";
    const READ_ONLY: bool = true;
    const CLASS: ToolClass = ToolClass::LiveRead;
    type Input = NoInput;
    type Output = DownloadFolderListOutput;

    async fn call(
        &self,
        _: CallContext,
        _: NoInput,
    ) -> Result<DownloadFolderListOutput, OperationError> {
        let Some(client) = (self.client)() else {
            return Ok(DownloadFolderListOutput::default());
        };
        let kind = client.kind();
        let categories = (self.store)
            .call(move |connection| {
                Ok([ImportSource::Radarr, ImportSource::Sonarr]
                    .map(|source| bowerbird_compare::import::category(connection, source, kind)))
            })
            .await?;
        let [radarr, sonarr] = categories;
        let folder = async |category: Option<String>| match category {
            Some(category) => seen(client.category_folder(&category).await),
            None => Ok(None),
        };
        Ok(DownloadFolderListOutput {
            default: seen(client.default_folder().await)?,
            radarr: folder(radarr?).await?,
            sonarr: folder(sonarr?).await?,
        })
    }
}

/// `None` for a folder Bowerbird does not see.
fn seen(
    folder: Result<Option<PathBuf>, OperationError>,
) -> Result<Option<PathBuf>, OperationError> {
    match folder {
        Err(error) if error.kind == ErrorKind::InvalidInput => Ok(None),
        folder => folder,
    }
}
