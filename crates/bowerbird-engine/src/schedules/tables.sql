-- One row per Schedule, made the first time a process sees its name: its next run. `body` is its
-- `ScheduleRecord`.
CREATE TABLE IF NOT EXISTS schedule (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL UNIQUE,
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;

-- The last few runs of each Schedule; `body` is its `ScheduleRun`.
CREATE TABLE IF NOT EXISTS schedule_run (
    id TEXT PRIMARY KEY,
    schedule_id TEXT NOT NULL REFERENCES schedule (id),
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;

CREATE INDEX IF NOT EXISTS schedule_run_schedule_id ON schedule_run (schedule_id);
