-- A Release given up on for a Part, so Decide skips it. Keyed by name: every Indexer
-- that lists the same release names it alike.
CREATE TABLE refusal (
    id INTEGER PRIMARY KEY,
    part_id INTEGER NOT NULL REFERENCES part (id),
    job_id INTEGER NOT NULL REFERENCES job (id),
    release_name TEXT NOT NULL,
    -- The client's id for the Download, a torrent's info hash; NULL when it never got one.
    client_download_id TEXT,
    reason TEXT NOT NULL,
    refused_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
) STRICT;

CREATE INDEX refusal_part_id ON refusal (part_id);
