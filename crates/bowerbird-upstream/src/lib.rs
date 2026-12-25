//! The requests to each upstream, its JSON read into `TitleMetadata`, and the relay's answer format. Both the
//! own-keys path and the relay ask and read an upstream here, so they cannot disagree.

pub mod codes;
pub mod metadata_types;
pub mod relay;
pub mod request;
pub mod tmdb;
pub mod tvdb;
