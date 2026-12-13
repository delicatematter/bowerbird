-- Each running Sink's place in the event log and how its sending goes; `body` is its
-- `SinkStatus`, which `sink_list` serves.
CREATE TABLE IF NOT EXISTS sink_cursor (
    -- The Sink's Config kind and id, e.g. `jellyfin_sink` and `home`.
    kind TEXT NOT NULL,
    id TEXT NOT NULL,
    body TEXT NOT NULL CHECK (json_valid(body)),
    PRIMARY KEY (kind, id)
) STRICT;
