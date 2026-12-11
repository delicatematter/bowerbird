CREATE TABLE job (
    id TEXT PRIMARY KEY,
    title_id TEXT NOT NULL REFERENCES title (id),
    -- The Want it was started for, NULL for an upgrade. No foreign key: a Want is deleted
    -- once fulfilled or cancelled, and its Jobs stay as history.
    want_id TEXT,
    stage TEXT NOT NULL,
    state TEXT NOT NULL,
    -- Set when the Job starts, so changing the setting never strands a Job halfway.
    shadow INTEGER NOT NULL,
    -- The chosen Release as JSON. Its link can hold an Indexer's API key: never return it.
    release TEXT,
    client_download_id TEXT,
    -- Set when the Job ends with files placed from a Download left in the client; cleared
    -- once Bowerbird removes it or the client no longer has it.
    seeding_since TEXT,
    started_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now')),
    updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
) STRICT;

CREATE INDEX job_title_id ON job (title_id);
CREATE INDEX job_want_id ON job (want_id);
CREATE INDEX job_state ON job (state);
CREATE INDEX job_seeding ON job (seeding_since) WHERE seeding_since IS NOT NULL;

-- The Parts a Job is for: one, or a season's.
CREATE TABLE job_part (
    job_id TEXT NOT NULL REFERENCES job (id),
    part_id TEXT NOT NULL REFERENCES part (id),
    PRIMARY KEY (job_id, part_id)
) STRICT;

CREATE INDEX job_part_part_id ON job_part (part_id);

CREATE TABLE step_result (
    id TEXT PRIMARY KEY,
    job_id TEXT NOT NULL REFERENCES job (id),
    stage TEXT NOT NULL,
    step TEXT NOT NULL,
    outcome TEXT NOT NULL,
    reason TEXT NOT NULL,
    release_name TEXT,
    detail TEXT,
    happened_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
) STRICT;

CREATE INDEX step_result_job_id ON step_result (job_id);

-- Why a Want could not be matched to metadata yet.
CREATE TABLE match_attempt (
    -- No foreign key: the Want may be deleted first; the worker sweeps such rows.
    want_id TEXT PRIMARY KEY,
    -- In a row; the wait before the next try grows with it.
    attempts INTEGER NOT NULL,
    reason TEXT NOT NULL,
    -- TitleMetadata JSON array, best first, for an agent to pick from with want_match.
    candidates TEXT NOT NULL,
    attempted_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
) STRICT;

-- A Release given up on for a Part, so Decide skips it. Decide matches by name, not
-- release_id: every Indexer that lists the same upload names it alike.
CREATE TABLE refusal (
    id TEXT PRIMARY KEY,
    part_id TEXT NOT NULL REFERENCES part (id),
    job_id TEXT NOT NULL REFERENCES job (id),
    release_id TEXT NOT NULL,
    release_name TEXT NOT NULL,
    -- The client's id for the Download, a torrent's info hash; NULL when it never got one.
    client_download_id TEXT,
    reason TEXT NOT NULL,
    refused_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
) STRICT;

CREATE INDEX refusal_part_id ON refusal (part_id);
