//! The readers: one per container, and `HeaderReader`, which picks one by the file's first bytes.

pub(crate) mod audio_frame;
mod avi;
mod bounded_file;
mod color;
mod first_frame;
mod header_reader;
mod matroska;
mod mp4;
mod mpeg_ts;
mod sequence_header;
#[cfg(any(test, feature = "testing"))]
pub mod testing;
mod tracks;
#[cfg(test)]
mod tracks_tests;

pub use header_reader::HeaderReader;
