-- `body` is its `JobRecord`.
CREATE TABLE IF NOT EXISTS job (
    id TEXT PRIMARY KEY,
    title_id TEXT NOT NULL REFERENCES title (id),
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;

CREATE INDEX IF NOT EXISTS job_title_id ON job (title_id);

-- The Parts a Job is for: one, or a season's.
CREATE TABLE IF NOT EXISTS job_part (
    job_id TEXT NOT NULL REFERENCES job (id),
    part_id TEXT NOT NULL REFERENCES part (id),
    PRIMARY KEY (job_id, part_id)
) STRICT;

CREATE INDEX IF NOT EXISTS job_part_part_id ON job_part (part_id);

-- `body` is its `StepRecord`.
CREATE TABLE IF NOT EXISTS step_result (
    id TEXT PRIMARY KEY,
    job_id TEXT NOT NULL REFERENCES job (id),
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;

CREATE INDEX IF NOT EXISTS step_result_job_id ON step_result (job_id);

-- `body` is its `MatchAttemptRecord`. Kept per Title: a Title a scan adopted has no Want
-- of its own, and a Want has exactly one Title. No foreign key: a match may drop the
-- Title first; the worker sweeps such rows.
CREATE TABLE IF NOT EXISTS match_attempt (
    title_id TEXT PRIMARY KEY,
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;

-- `body` is its `Refusal`.
CREATE TABLE IF NOT EXISTS refusal (
    id TEXT PRIMARY KEY,
    part_id TEXT NOT NULL REFERENCES part (id),
    job_id TEXT NOT NULL REFERENCES job (id),
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;

CREATE INDEX IF NOT EXISTS refusal_part_id ON refusal (part_id);
CREATE INDEX IF NOT EXISTS refusal_job_id ON refusal (job_id);

-- Where each Indexer's Feed was left off; `body` is its `FeedRecord`.
CREATE TABLE IF NOT EXISTS feed (
    indexer_id TEXT PRIMARY KEY,
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;

-- Every Release a Feed showed, so none is judged twice.
CREATE TABLE IF NOT EXISTS release_seen (
    release_id TEXT PRIMARY KEY,
    seen_at TEXT NOT NULL
) STRICT;

CREATE INDEX IF NOT EXISTS release_seen_seen_at ON release_seen (seen_at);

-- Releases a choosing Job keeps for each of its Parts until it chooses; `body` is its
-- `CollectedRecord`. Emptied when the Job chooses or ends, and swept of rows no choosing Job
-- holds; at most 100 per Part.
CREATE TABLE IF NOT EXISTS collected_release (
    part_id TEXT NOT NULL REFERENCES part (id),
    release_id TEXT NOT NULL,
    body TEXT NOT NULL CHECK (json_valid(body)),
    PRIMARY KEY (part_id, release_id)
) STRICT;

-- A placement's placing file in the Library (`DestinationPath::placing_path`), recorded
-- before it is written and dropped once it is gone, so startup removes what a crash left.
-- Retention keeps a Job while a row names it: the record outlives the file, never the reverse.
CREATE TABLE IF NOT EXISTS placing (
    -- Bytes: a path need not be UTF-8.
    path BLOB PRIMARY KEY,
    -- The id in the placing file's name: a Job's, or a fresh one for `place_file`, which has
    -- no Job; hence no foreign key.
    job_id TEXT NOT NULL
) STRICT;

-- The backlog search's one row; `body` is its `BacklogSearch`: when it last searched, and what
-- each season search left to search alone.
CREATE TABLE IF NOT EXISTS comb (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;

-- `body` is its `TaskRecord`. `run` is the first Task of its run (task.rs).
CREATE TABLE IF NOT EXISTS task (
    id TEXT PRIMARY KEY,
    run TEXT NOT NULL,
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;

CREATE INDEX IF NOT EXISTS task_run ON task (run, id);
