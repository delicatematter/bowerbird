// Every area's tables, as `serve` opens the store: `Store::open` refuses a store with
// tables it was not given.
macro_rules! area {
    ($area:literal, $folder:literal) => {
        bowerbird_core::store::Tables {
            area: $area,
            sql: include_str!(concat!("../../", $folder, "/tables.sql")),
            at_open: None,
        }
    };
}

const AREAS: &[bowerbird_core::store::Tables] = &[
    area!("events", "bowerbird/src/events"),
    area!("wants", "bowerbird-wants"),
    area!("auth", "bowerbird-auth"),
    area!("engine", "bowerbird-engine"),
    area!("library", "bowerbird-library"),
    area!("schedules", "bowerbird-engine/src/schedules"),
    area!("onboarding", "bowerbird/src/onboarding"),
    area!("indexers", "bowerbird-indexers"),
];
