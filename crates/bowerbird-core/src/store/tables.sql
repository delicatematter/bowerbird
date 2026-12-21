-- Ids are entity ids (bowerbird_core::id): TEXT, sorting by creation time.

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

-- Retention deletes old Events (`pruning.keep_activity`, at least a day); nothing else may.
CREATE TRIGGER IF NOT EXISTS event_no_delete BEFORE DELETE ON event
WHEN old.happened_at > strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-1 day')
BEGIN
    SELECT RAISE(ABORT, 'the event log is append-only');
END;

-- A Feed Release Decide turned down for a Title with an open Want, so the comparison can
-- judge it again; `body` is its `FeedReject`. Retention deletes rows after 14 days; at most
-- 200 per Title. No foreign key: Retention, not the Title, decides when a row goes.
CREATE TABLE IF NOT EXISTS feed_reject (
    title_id TEXT NOT NULL,
    release_id TEXT NOT NULL,
    seen_at TEXT NOT NULL,
    body TEXT NOT NULL CHECK (json_valid(body)),
    PRIMARY KEY (title_id, release_id)
) STRICT;

CREATE INDEX IF NOT EXISTS feed_reject_seen_at ON feed_reject (seen_at);
