//! Lists: a person follows one, and each film and show on it becomes a wanted Title
//! (docs/architecture/lists.md).

mod barred;
mod follow;
mod list_config;
pub mod list_config_patches;
mod operations;
mod read;

pub use barred::bar;
pub use follow::{Followed, Handles, Lists};
pub use list_config::{List, ListSource, validate_list};
pub use operations::register;
pub use read::{Addresses, ReadError, Readers};

pub const TABLES: bowerbird_core::store::Tables = bowerbird_core::store::Tables {
    area: "lists",
    sql: include_str!("../tables.sql"),
};
