CREATE TABLE title (
    id INTEGER PRIMARY KEY,
    kind TEXT NOT NULL,
    name TEXT NOT NULL,
    year INTEGER
) STRICT;

CREATE TABLE part (
    id INTEGER PRIMARY KEY,
    title_id INTEGER NOT NULL REFERENCES title (id),
    state TEXT NOT NULL,
    season INTEGER,
    number INTEGER
) STRICT;

CREATE INDEX part_title_id ON part (title_id);

-- NULL state: derived from the Parts (docs/architecture/foundations.md).
CREATE TABLE want (
    id INTEGER PRIMARY KEY,
    title_id INTEGER NOT NULL REFERENCES title (id),
    scope TEXT NOT NULL,
    profile_id TEXT NOT NULL,
    library_id TEXT NOT NULL,
    state TEXT CHECK (state IN ('pending', 'paused', 'cancelled')),
    added_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
) STRICT;

CREATE TABLE event (
    id INTEGER PRIMARY KEY,
    happened_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now')),
    name TEXT NOT NULL,
    payload TEXT NOT NULL
) STRICT;

CREATE INDEX event_name ON event (name);

CREATE TRIGGER event_no_update BEFORE UPDATE ON event
BEGIN
    SELECT RAISE(ABORT, 'the event log is append-only');
END;

CREATE TRIGGER event_no_delete BEFORE DELETE ON event
BEGIN
    SELECT RAISE(ABORT, 'the event log is append-only');
END;
