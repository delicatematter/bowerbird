//! Each upstream's JSON read into `TitleMetadata`, and the relay's answer format. Both the
//! own-keys path and the relay read an upstream answer here, so they cannot disagree.

pub mod codes;
pub mod metadata_types;
pub mod relay;
pub mod tmdb;
pub mod tvdb;
