-- One row per built-in Schedule, seeded the first time a process sees its name.
-- `timing` is the When as JSON; `next_run_at` is Unix seconds, NULL while off.
CREATE TABLE schedule (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL UNIQUE,
    enabled INTEGER NOT NULL,
    timing TEXT NOT NULL,
    next_run_at INTEGER
) STRICT;

-- The last few runs of each Schedule; `finished_at` NULL while one runs.
CREATE TABLE schedule_run (
    id TEXT PRIMARY KEY,
    schedule_id TEXT NOT NULL REFERENCES schedule (id),
    started_at INTEGER NOT NULL,
    finished_at INTEGER,
    failed INTEGER NOT NULL DEFAULT 0,
    outcome TEXT,
    by TEXT
) STRICT;

CREATE INDEX schedule_run_schedule ON schedule_run (schedule_id, started_at);
