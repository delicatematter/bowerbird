//! Compare: everything about the Sonarr and Radarr that Shadow runs beside. The engine never
//! calls this crate.

mod compare_list;
mod compare_record;
mod compare_settings;
mod operations;
mod poller;

pub use compare_list::{
    CompareConnected, CompareCounts, CompareFirst, CompareListInput, CompareListOutput,
    CompareMissCause, CompareMissCounts, CompareOutcome, CompareRead, CompareReads, CompareRow,
    CompareSide, OurLine, RuledOutBy, TheirLine,
};
pub use compare_record::{CompareRecord, ComparedPart, RecordKind, list};
pub use compare_settings::{CompareSettings, Connection};
pub use operations::{CompareTestOutput, register};
pub use poller::{IMPORT_EVERY, POLL_EVERY, Poller};

pub const TABLES: bowerbird_store::Tables = bowerbird_store::Tables {
    area: "compare",
    sql: include_str!("../tables.sql"),
    at_open: None,
};
