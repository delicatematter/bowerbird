# Model

### Rowid ids for state, string ids for config
**Chose:** `i64` newtypes for rows (`WantId`, `PartId`, …); `String` newtypes for things defined in config files (`IndexerId`, `ProfileId`, `LibraryId`).
**Over:** UUIDs everywhere.
**Because:** SQLite rowids are free and readable in an agent transcript; config authors already name their Indexers and Profiles.
**Revisit if:** rows must be created outside this process and merged.
