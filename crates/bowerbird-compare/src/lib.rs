//! Compare: everything about the Sonarr and Radarr that Shadow runs beside. The engine never
//! calls this crate.

mod compare_list;
mod compare_record;
mod compare_search;
mod compare_settings;
pub mod import;
mod operations;
mod poller;
mod shadow_plan;
mod their_nothing;

pub use compare_list::{
    BowerbirdCell, BowerbirdLine, BowerbirdNothing, ChoiceKind, CompareConnected, CompareCounts,
    CompareDiff, CompareFirst, CompareListInput, CompareListOutput, CompareOutcome, CompareRead,
    CompareReads, CompareRow, CompareSide, CompareVerdict, RuledOutBy, TheirCell, TheirLine,
};
pub use compare_record::{CompareRecord, ComparedPart, GrabbedFrom, LinkHash, RecordKind, list};
pub use compare_search::{CompareSearch, searches};
pub use compare_settings::{CompareSettings, Connection};
pub use operations::{CompareTestOutput, register};
pub use poller::{IMPORT_EVERY, POLL_EVERY, Poller};
pub use their_nothing::TheirNothing;

pub const TABLES: bowerbird_core::store::Tables = bowerbird_core::store::Tables {
    area: "compare",
    sql: include_str!("../tables.sql"),
    at_open: None,
};
