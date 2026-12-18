//! The plain types a metadata source's answer is read into, and the helpers that read it; and
//! the Build, which the relay states too. `bowerbird-core` re-exports each at its old path.

pub mod build;
pub mod date;
pub mod language;
pub mod metadata;
mod text_enum;
pub mod title;

pub use text_enum::{UnknownVariant, Word};
