-- Each running Sink's place in the event log and how its sending goes; `sink_list` reads it.
CREATE TABLE sink_cursor (
    -- `<config kind>/<id>`, e.g. `jellyfin_sink/home`.
    sink TEXT PRIMARY KEY,
    -- The last Event the Sink is done with, delivered or given up on; NULL before the first.
    event_id TEXT REFERENCES event (id),
    -- Why the last try failed; NULL once a send works.
    failing TEXT,
    failed_at TEXT,
    sent_at TEXT,
    -- Why the last announce fell back to refreshing the whole library.
    fallback TEXT
) STRICT;
