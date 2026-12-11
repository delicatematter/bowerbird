-- Ids are entity ids (bowerbird_core::id): TEXT, sorting by creation time.

CREATE TABLE title (
    id TEXT PRIMARY KEY,
    kind TEXT NOT NULL,
    name TEXT NOT NULL,
    year INTEGER,
    -- Filled when a metadata source matches the Title.
    tmdb_id INTEGER,
    imdb_id TEXT,
    tvdb_id INTEGER,
    -- An image URL from the metadata source.
    poster TEXT,
    -- A JSON array of the other names the metadata source knows the Title by.
    aliases TEXT
) STRICT;

CREATE TABLE part (
    id TEXT PRIMARY KEY,
    title_id TEXT NOT NULL REFERENCES title (id),
    state TEXT NOT NULL,
    season INTEGER,
    number INTEGER,
    -- ReleaseDates, YYYY-MM-DD.
    cinema TEXT,
    digital TEXT,
    physical TEXT,
    air TEXT,
    -- An episode's name from the metadata source.
    name TEXT,
    -- The latest DownloadProgress (JSON) of the Download holding the Part, while it is
    -- `downloading`.
    download TEXT
) STRICT;

CREATE INDEX part_title_id ON part (title_id);

-- NULL state: derived from the Parts (docs/architecture/foundations.md).
CREATE TABLE want (
    id TEXT PRIMARY KEY,
    title_id TEXT NOT NULL REFERENCES title (id),
    scope TEXT NOT NULL,
    profile_id TEXT NOT NULL,
    library_id TEXT NOT NULL,
    state TEXT CHECK (state IN ('pending', 'paused', 'cancelled')),
    added_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
) STRICT;

-- `seq` is the log's order, not `id`: two processes (the CLI and `serve`) can write ids
-- out of order, and a Sink's cursor must never skip an Event.
CREATE TABLE event (
    id TEXT PRIMARY KEY,
    seq INTEGER NOT NULL UNIQUE,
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
