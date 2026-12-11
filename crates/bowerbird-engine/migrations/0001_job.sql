CREATE TABLE job (
    id INTEGER PRIMARY KEY,
    want_id INTEGER NOT NULL REFERENCES want (id),
    part_id INTEGER NOT NULL REFERENCES part (id),
    stage TEXT NOT NULL,
    state TEXT NOT NULL,
    -- Set when the Job starts, so changing the setting never strands a Job halfway.
    shadow INTEGER NOT NULL,
    -- The chosen Release as JSON. Its link can hold an Indexer's API key: never return it.
    release TEXT,
    client_download_id TEXT,
    started_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now')),
    updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
) STRICT;

CREATE UNIQUE INDEX job_running_part ON job (part_id) WHERE state = 'running';
CREATE INDEX job_want_id ON job (want_id);

CREATE TABLE step_result (
    id INTEGER PRIMARY KEY,
    job_id INTEGER NOT NULL REFERENCES job (id),
    stage TEXT NOT NULL,
    step TEXT NOT NULL,
    outcome TEXT NOT NULL,
    reason TEXT NOT NULL,
    release_name TEXT,
    detail TEXT,
    happened_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
) STRICT;

CREATE INDEX step_result_job_id ON step_result (job_id);
