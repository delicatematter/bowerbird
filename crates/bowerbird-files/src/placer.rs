//! Putting one file at a destination without doubling disk space where the filesystem allows.

mod copy_check;
mod filesystem;
mod placement;

pub use filesystem::{Blocks, one_disk};
pub use placement::{FilePlacer, Placement, PlacementError};
