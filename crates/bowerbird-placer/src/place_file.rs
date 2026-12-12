use std::io;
use std::time::Instant;

use bowerbird_core::id::JobId;
use bowerbird_core::plugin::{DestinationPath, Fallback, PlacementMethod, SourcePath};
use bowerbird_core::{
    CallContext, Caller, ErrorKind, FilesystemPreset, Operation, OperationError, Registry,
    RegistryError, Storage,
};
use bowerbird_store::{Store, placing};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::filesystem::filesystem;
use crate::placement::{Placement, PlacementError};

pub fn register(registry: &mut Registry, store: &Store) -> Result<(), RegistryError> {
    registry.register(PlaceFile {
        store: store.clone(),
    })?;
    Ok(())
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlaceFileInput {
    pub source: SourcePath,
    /// Must not exist: placing never replaces a file.
    pub destination: DestinationPath,
    /// The preset to try, as a Library would. Default: zfs.
    #[serde(default)]
    pub filesystem: FilesystemPreset,
    /// Wins over `filesystem`.
    #[serde(default)]
    pub placement_methods: Option<Vec<PlacementMethod>>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct PlaceFileOutput {
    pub method: PlacementMethod,
    pub bytes: u64,
    /// On ZFS, milliseconds for gigabytes means the blocks were shared, seconds means a copy.
    pub elapsed_ms: u64,
    pub fell_back: Vec<Fallback>,
    /// The order tried; those after `method` did not run.
    pub placement_methods: Vec<PlacementMethod>,
    /// Found under each path, e.g. `zfs` or `ext4`; `unknown` off Linux.
    pub source_filesystem: String,
    pub destination_filesystem: String,
}

/// Records its placing file in `placing` like a Job's placement, under a fresh id, so the
/// next start removes what a crash left.
pub struct PlaceFile {
    store: Store,
}

impl Operation for PlaceFile {
    const NAME: &'static str = "place_file";
    const DESCRIPTION: &'static str = "Place a file at a destination by the first method the \
        filesystem supports and report which one ran, what each skipped one said, and the \
        filesystem under both paths. For checking a Library's `storage` on a real pool; \
        compare with `zpool get bcloneused`. Local callers only.";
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
        let storage = Storage {
            filesystem: Some(input.filesystem),
            placement_methods: input.placement_methods,
        };
        let errors = storage.validate("input");
        if let Some(error) = errors.first() {
            return Err(OperationError::new(
                ErrorKind::InvalidInput,
                format!("{}: {}", error.field, error.message),
            ));
        }
        let methods = storage.methods().to_vec();
        let placement = Placement {
            source: input.source,
            destination: input.destination,
            job: JobId::generate(),
            methods: methods.clone(),
        };
        let temp = placement
            .destination
            .placing_path(&placement.job)
            .ok_or_else(|| {
                OperationError::new(ErrorKind::InvalidInput, "destination has no file name")
            })?;
        let job = placement.job.clone();
        let recording = temp.clone();
        self.store
            .call(move |c| placing::record(c, &job, &recording))
            .await
            .map_err(|error| {
                OperationError::new(
                    ErrorKind::Unavailable,
                    format!("recording the placing file: {error}"),
                )
            })?;
        let paths = (
            placement.source.as_path().to_path_buf(),
            placement.destination.as_path().to_path_buf(),
        );
        let started = Instant::now();
        let placed = placement.place().await;
        let elapsed_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        // Kept recorded while the file is there, for the next start.
        if matches!(tokio::fs::try_exists(&temp).await, Ok(false)) {
            let _ = self.store.call(move |c| placing::forget(c, &temp)).await;
        }
        // After placing, so the destination's directory exists.
        let (source_filesystem, destination_filesystem) =
            tokio::task::spawn_blocking(move || (filesystem(&paths.0), filesystem(&paths.1)))
                .await
                .map_err(|_| OperationError::new(ErrorKind::Internal, "statfs panicked"))?;
        let placed = placed.map_err(|error| {
            OperationError::from(error).with_hint(format!(
                "source is on {source_filesystem}, destination on {destination_filesystem}"
            ))
        })?;
        Ok(PlaceFileOutput {
            method: placed.method,
            bytes: placed.bytes,
            elapsed_ms,
            fell_back: placed.fell_back,
            placement_methods: methods,
            source_filesystem,
            destination_filesystem,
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
            PlacementError::Taken(_) => ErrorKind::Conflict,
            PlacementError::Io { .. }
            | PlacementError::Method { .. }
            | PlacementError::Retire { .. }
            | PlacementError::Panicked => ErrorKind::Internal,
        };
        OperationError::new(kind, error.to_string())
    }
}
