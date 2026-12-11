-- A Job holds every Part its Release holds. SQLite cannot drop a column with a foreign
-- key, so `job` is rebuilt. Children point at `job_new` and `step_result` is rebuilt
-- too: dropping `job` with a row still pointing at it fails the COMMIT. The renames
-- rewrite the `job_new` references to `job`.
CREATE TABLE job_new (
    id INTEGER PRIMARY KEY,
    want_id INTEGER NOT NULL REFERENCES want (id),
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

INSERT INTO job_new (id, want_id, stage, state, shadow, release, client_download_id,
        started_at, updated_at)
    SELECT id, want_id, stage, state, shadow, release, client_download_id, started_at,
        updated_at
    FROM job;

CREATE TABLE job_part (
    job_id INTEGER NOT NULL REFERENCES job_new (id),
    part_id INTEGER NOT NULL REFERENCES part (id),
    PRIMARY KEY (job_id, part_id)
) STRICT;

INSERT INTO job_part (job_id, part_id) SELECT id, part_id FROM job;

CREATE TABLE step_result_new (
    id INTEGER PRIMARY KEY,
    job_id INTEGER NOT NULL REFERENCES job_new (id),
    stage TEXT NOT NULL,
    step TEXT NOT NULL,
    outcome TEXT NOT NULL,
    reason TEXT NOT NULL,
    release_name TEXT,
    detail TEXT,
    happened_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
) STRICT;

INSERT INTO step_result_new SELECT * FROM step_result;

DROP TABLE step_result;
DROP TABLE job;
ALTER TABLE job_new RENAME TO job;
ALTER TABLE step_result_new RENAME TO step_result;

CREATE INDEX job_want_id ON job (want_id);
CREATE INDEX job_state ON job (state);
CREATE INDEX job_part_part_id ON job_part (part_id);
CREATE INDEX step_result_job_id ON step_result (job_id);
