//! The Process stage's plugins: `Unpack` extracts a Download's archives into the
//! Unpack folder, `HeaderReader` reads the container headers Verify checks.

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
mod unpack;

pub use header_reader::HeaderReader;
pub use unpack::Unpack;
