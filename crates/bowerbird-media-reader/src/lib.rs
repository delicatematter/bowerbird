//! Reads the headers of a video file: its tracks, its size on screen and how long it runs, behind
//! core's `ContainerReader`.

// The module's name and depth are in the readers' source, and a change there reads every held
// file again: `bowerbird-library/build.rs`.
mod process;

pub use process::HeaderReader;
#[cfg(any(test, feature = "testing"))]
pub use process::testing;
