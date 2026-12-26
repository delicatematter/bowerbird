//! Lists: a person follows one, and each film and show on it becomes a wanted Title
//! (docs/architecture/lists.md).

mod barred;
mod follow;
mod list;
mod operations;
mod read;

pub use barred::{bar, barred_count};
pub use follow::{Followed, Handles, Lists};
pub use list::{List, ListSource, validate_list};
pub use operations::register;
pub use read::{Addresses, ReadError, Readers};

pub const TABLES: bowerbird_core::store::Tables = bowerbird_core::store::Tables {
    area: "lists",
    sql: include_str!("../tables.sql"),
    at_open: None,
};
