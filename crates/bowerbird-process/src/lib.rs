//! The Process stage's plugins: `Unpack` extracts a Download's archives into the
//! Unpack folder, `HeaderReader` reads the container headers Verify checks.

mod avi;
mod bounded_file;
mod header_reader;
mod matroska;
mod mp4;
mod mpeg_ts;
mod sequence_header;
mod unpack;

pub use header_reader::HeaderReader;
pub use unpack::Unpack;
