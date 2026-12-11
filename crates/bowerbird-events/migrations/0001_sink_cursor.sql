-- The last Event each Sink is done with, delivered or given up on; NULL before the first.
CREATE TABLE sink_cursor (
    sink TEXT PRIMARY KEY,
    event_id TEXT REFERENCES event (id)
) STRICT;
