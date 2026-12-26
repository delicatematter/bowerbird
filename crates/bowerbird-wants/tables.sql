-- Ids are entity ids (bowerbird_core::id): TEXT, sorting by creation time.

-- `body` is its `TitleRecord`. No UNIQUE on outside ids: `find_title` decides sameness.
CREATE TABLE IF NOT EXISTS title (
    id TEXT PRIMARY KEY,
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;

-- `body` is its `PartRecord`.
CREATE TABLE IF NOT EXISTS part (
    id TEXT PRIMARY KEY,
    title_id TEXT NOT NULL REFERENCES title (id),
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;

-- State by Title and Title by state without reading the body: `title_list`'s counts and
-- the gauges, measured over 50,000 Parts. Queries spell the expression exactly so.
-- `part_title_state` also serves the foreign key and `title_id = ?`: no `title_id` index.
CREATE INDEX IF NOT EXISTS part_title_state ON part (title_id, json_extract(body, '$.state'));
CREATE INDEX IF NOT EXISTS part_state ON part (json_extract(body, '$.state'), title_id);
-- `title_list`'s Downloads: the few Parts in one, without reading every Part's body.
CREATE INDEX IF NOT EXISTS part_download ON part (title_id)
    WHERE json_extract(body, '$.download') IS NOT NULL;

-- A row until canceled, done ones too: a canceled Want is deleted and the event
-- log keeps it. `body` is its `WantRecord`; one Want per Title.
CREATE TABLE IF NOT EXISTS want (
    id TEXT PRIMARY KEY,
    title_id TEXT NOT NULL UNIQUE REFERENCES title (id),
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;

-- Open Warnings only: answering one deletes it, and the event log keeps it. `body` is its
-- `WarningRecord`; `title_id` is null for a Warning about a Media path, Metadata source or Indexer.
CREATE TABLE IF NOT EXISTS warning (
    id TEXT PRIMARY KEY,
    title_id TEXT REFERENCES title (id),
    want_id TEXT REFERENCES want (id) ON DELETE CASCADE,
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;

CREATE INDEX IF NOT EXISTS warning_title_id ON warning (title_id);

-- Watch data: what a player last said was watched, one row per Title watched. `body`
-- is its `WatchData`; each `watch_sync` pass replaces the table whole.
CREATE TABLE IF NOT EXISTS watched (
    title_id TEXT PRIMARY KEY REFERENCES title (id) ON DELETE CASCADE,
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;

-- What a Tidy rule reads of a player: one row per Title a syncing player holds, watched or not.
-- `body` is its `OnPlayer`; each `watch_sync` pass replaces the table whole.
CREATE TABLE IF NOT EXISTS on_player (
    title_id TEXT PRIMARY KEY REFERENCES title (id) ON DELETE CASCADE,
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;

-- Whether the last `watch_sync` pass read every syncing player; no row while none syncs, and
-- until the first pass.
CREATE TABLE IF NOT EXISTS plays_read (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    fresh INTEGER NOT NULL
) STRICT;

-- The Tag rule sets, so a match or refresh reads them in its own transaction. Config owns
-- them: a save writes the row with the file, and each start replaces the table. `body` is a
-- `TagRuleSet`.
CREATE TABLE IF NOT EXISTS tag_rule_set (
    id TEXT PRIMARY KEY,
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;
