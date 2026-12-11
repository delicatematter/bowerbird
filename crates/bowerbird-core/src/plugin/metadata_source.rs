use futures::future::BoxFuture;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::operation::OperationError;
use crate::title::{ExternalIds, Kind};

/// Title to Parts and release dates.
pub trait MetadataSource: Send + Sync {
    /// Best match first.
    fn search<'a>(
        &'a self,
        query: &'a TitleQuery,
    ) -> BoxFuture<'a, Result<Vec<TitleMetadata>, OperationError>>;

    /// `not_found` when no Title has these ids.
    fn lookup<'a>(
        &'a self,
        ids: &'a ExternalIds,
    ) -> BoxFuture<'a, Result<TitleMetadata, OperationError>>;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TitleQuery {
    pub kind: Kind,
    pub name: String,
    pub year: Option<u16>,
}

/// What a metadata source knows about a Title.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TitleMetadata {
    pub kind: Kind,
    pub name: String,
    pub year: Option<u16>,
    pub ids: ExternalIds,
    /// A film has exactly one.
    pub parts: Vec<PartMetadata>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PartMetadata {
    /// `None` for a film, as on `Part`.
    pub season: Option<u32>,
    pub number: Option<u32>,
    pub name: Option<String>,
    pub release_dates: ReleaseDates,
}

/// `YYYY-MM-DD`, `None` when not announced. A film is out for us at its digital or
/// physical date; the cinema date alone means only cams exist.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ReleaseDates {
    pub cinema: Option<String>,
    pub digital: Option<String>,
    pub physical: Option<String>,
}
