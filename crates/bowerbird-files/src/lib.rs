//! The file plugins behind core's traits: `placer` puts a file at its destination, `process`
//! unpacks archives and reads container headers. The engine sees only the traits.

pub mod owner;
pub mod placer;
pub mod process;
