// Every area's tables, as `serve` opens the store: `Store::open` refuses a store with
// tables it was not given.
macro_rules! area {
    ($area:literal) => {
        bowerbird_store::Tables {
            area: $area,
            sql: include_str!(concat!("../../bowerbird-", $area, "/tables.sql")),
            at_open: None,
        }
    };
}

const AREAS: &[bowerbird_store::Tables] = &[
    area!("events"),
    area!("wants"),
    area!("auth"),
    area!("engine"),
    area!("library"),
    area!("schedules"),
    area!("onboarding"),
    area!("indexers"),
];
