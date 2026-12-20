//! Putting one file at a destination without doubling disk space where the filesystem allows.

mod filesystem;
mod placement;

pub use placement::{FilePlacer, Placement, PlacementError};
