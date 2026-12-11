use std::io;
use std::time::Instant;

use bowerbird_core::plugin::{DestinationPath, Fallback, PlacementMethod, SourcePath};
use bowerbird_core::{
    CallContext, Caller, ErrorKind, Operation, OperationError, Registry, RegistryError,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::placement::{Placement, PlacementError};

pub fn register(registry: &mut Registry) -> Result<(), RegistryError> {
    registry.register(PlaceFile)?;
    Ok(())
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlaceFileInput {
    pub source: SourcePath,
    /// Replaced atomically if it exists.
    pub destination: DestinationPath,
    /// Try only this method. Default: block_share, then hardlink, then copy.
    #[serde(default)]
    pub method: Option<PlacementMethod>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct PlaceFileOutput {
    pub method: PlacementMethod,
    pub bytes: u64,
    /// On ZFS, milliseconds for gigabytes means the blocks were shared, seconds means a copy.
    pub elapsed_ms: u64,
    pub fell_back: Vec<Fallback>,
}

pub struct PlaceFile;

impl Operation for PlaceFile {
    const NAME: &'static str = "place_file";
    const DESCRIPTION: &'static str = "Place a file at a destination by the first method the \
        filesystem supports and report which one ran. For checking block sharing on a real \
        pool; compare with `zpool get bcloneused`. Local callers only.";
    type Input = PlaceFileInput;
    type Output = PlaceFileOutput;

    async fn call(
        &self,
        context: CallContext,
        input: PlaceFileInput,
    ) -> Result<PlaceFileOutput, OperationError> {
        // Writes any path the process can: never over unauthenticated HTTP.
        if context.caller != Caller::Local {
            return Err(
                OperationError::new(ErrorKind::Forbidden, "place_file is local only")
                    .with_hint("run `bowerbird place-file` on the host, without --server"),
            );
        }
        let mut placement = Placement::new(input.source, input.destination);
        if let Some(method) = input.method {
            placement.methods = vec![method];
        }
        let started = Instant::now();
        let placed = placement.place().await?;
        Ok(PlaceFileOutput {
            method: placed.method,
            bytes: placed.bytes,
            elapsed_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
            fell_back: placed.fell_back,
        })
    }
}

impl From<PlacementError> for OperationError {
    fn from(error: PlacementError) -> Self {
        let kind = match &error {
            PlacementError::NoMethods
            | PlacementError::NotAFile(_)
            | PlacementError::NoFileName(_) => ErrorKind::InvalidInput,
            PlacementError::Io { source, .. } if source.kind() == io::ErrorKind::NotFound => {
                ErrorKind::NotFound
            }
            PlacementError::Unsupported(_) => ErrorKind::Unavailable,
            PlacementError::Io { .. }
            | PlacementError::Method { .. }
            | PlacementError::Panicked => ErrorKind::Internal,
        };
        OperationError::new(kind, error.to_string())
    }
}
