use std::path::PathBuf;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::id::PartId;
use crate::part::Part;
use crate::plugin::download_client::DownloadFile;
use crate::title::Title;

/// Files to Parts.
pub trait Matcher: Send + Sync {
    /// Files no Part claims (samples, extras, NFOs) are left out; a Part with no file is
    /// one the Download did not deliver.
    fn match_files(&self, title: &Title, parts: &[Part], files: &[DownloadFile]) -> Vec<FileMatch>;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct FileMatch {
    pub path: PathBuf,
    pub part_id: PartId,
}
