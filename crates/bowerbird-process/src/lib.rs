//! The Process stage's plugins: `Unpack` extracts a Download's archives into the
//! Workspace, `HeaderReader` reads the container headers Verify checks.

mod avi;
mod header_reader;
mod mpeg_ts;
mod sequence_header;
mod unpack;

pub use header_reader::HeaderReader;
pub use unpack::Unpack;
