-- Ids are entity ids (bowerbird_core::id): TEXT, sorting by creation time.

-- `body` is its `TitleRecord`. No UNIQUE on outside ids: `find_title` decides sameness (#570).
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
-- the gauges, measured over 50,000 Parts (#617). Queries spell the expression exactly so.
-- `part_title_state` also serves the foreign key and `title_id = ?`: no `title_id` index.
CREATE INDEX IF NOT EXISTS part_title_state ON part (title_id, json_extract(body, '$.state'));
CREATE INDEX IF NOT EXISTS part_state ON part (json_extract(body, '$.state'), title_id);

-- A row only while something it asked for is missing: fulfilled or cancelled, it is
-- deleted and the event log keeps it. `body` is its `WantRecord`; one Want per Title.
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

-- `seq` is the log's order, not `id`: a clock that steps back across a restart writes ids
-- out of order, and a Sink's cursor must never skip an Event.
CREATE TABLE IF NOT EXISTS event (
    id TEXT PRIMARY KEY,
    seq INTEGER NOT NULL UNIQUE,
    happened_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now')),
    name TEXT NOT NULL,
    payload TEXT NOT NULL
) STRICT;

CREATE INDEX IF NOT EXISTS event_name ON event (name);
CREATE INDEX IF NOT EXISTS event_happened_at ON event (happened_at);
-- `event_list`'s name filter reads a page newest first without sorting every Event of that
-- name; `event_name` above, kept because tables.sql only adds, is its prefix.
CREATE INDEX IF NOT EXISTS event_name_seq ON event (name, seq);
-- `event_list`'s Title filter; event_log.rs's `TITLE_ID` must spell the expression the same.
CREATE INDEX IF NOT EXISTS event_title ON event (
    coalesce(json_extract(payload, '$.title.id'), json_extract(payload, '$.want.title.id'),
        json_extract(payload, '$.warning.title.id')),
    seq
);

CREATE TRIGGER IF NOT EXISTS event_no_update BEFORE UPDATE ON event
BEGIN
    SELECT RAISE(ABORT, 'the event log is append-only');
END;

-- Retention deletes old Events (`retention.events_days`, at least a day); nothing else may.
CREATE TRIGGER IF NOT EXISTS event_no_delete BEFORE DELETE ON event
WHEN old.happened_at > strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-1 day')
BEGIN
    SELECT RAISE(ABORT, 'the event log is append-only');
END;
