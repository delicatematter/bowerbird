-- Each running Sink's place in the event log and how its sending goes; `sink_list` reads it.
CREATE TABLE IF NOT EXISTS sink_cursor (
    -- The Sink's Config kind and id, e.g. `jellyfin_sink` and `home`.
    kind TEXT NOT NULL,
    id TEXT NOT NULL,
    -- The last Event the Sink is done with, delivered or given up on; NULL before the first.
    event_id TEXT REFERENCES event (id),
    -- Why the last try failed; NULL once a send works.
    failing TEXT,
    failed_at TEXT,
    sent_at TEXT,
    -- Why the last announce refreshed the whole library: the status code Jellyfin refused
    -- the folder refresh with, or `too_many_folders`.
    fallback TEXT,
    PRIMARY KEY (kind, id)
) STRICT;
