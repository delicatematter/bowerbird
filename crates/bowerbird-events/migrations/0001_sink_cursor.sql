-- The last Event each Sink is done with, delivered or given up on.
CREATE TABLE sink_cursor (
    sink TEXT PRIMARY KEY,
    event_id INTEGER NOT NULL
) STRICT;
