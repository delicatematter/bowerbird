//! Compare: everything about the Sonarr and Radarr that Shadow runs beside. The engine never
//! calls this crate.

mod compare_list;
mod compare_record;
mod compare_search;
mod compare_settings;
pub mod import;
mod operations;
mod poller;
mod their_nothing;

pub use compare_list::{
    BowerbirdCell, BowerbirdLine, BowerbirdNothing, BowerbirdNothingCounts, ChoiceKind,
    ChoiceKindCounts, CompareConnected, CompareCounts, CompareDiff, CompareDiffCounts,
    CompareFirst, CompareListInput, CompareListOutput, CompareOutcome, CompareRead, CompareReads,
    CompareRow, CompareSide, CompareVerdict, CompareVerdictCounts, RuledOutBy, TheirCell,
    TheirLine, TheirNothingCounts, TurnedDownCount,
};
pub use compare_record::{CompareRecord, ComparedPart, GrabbedFrom, RecordKind, list};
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
