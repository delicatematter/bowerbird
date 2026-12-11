//! Putting one file at a destination without doubling disk space where the filesystem allows.

mod place_file;
mod placement;

pub use place_file::{PlaceFile, PlaceFileInput, PlaceFileOutput, register};
pub use placement::{
    DestinationPath, Fallback, Placed, Placement, PlacementError, PlacementMethod, SourcePath,
};
