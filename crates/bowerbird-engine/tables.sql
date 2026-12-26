-- `body` is its `JobRecord`.
CREATE TABLE IF NOT EXISTS job (
    id TEXT PRIMARY KEY,
    title_id TEXT NOT NULL REFERENCES title (id),
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;

CREATE INDEX IF NOT EXISTS job_title_id ON job (title_id);

-- The worker reads the running Jobs every round; finished ones only add up.
CREATE INDEX IF NOT EXISTS job_running ON job (id)
    WHERE json_extract(body, '$.state') = 'running';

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

-- Compare reads what a Job said of the Release it chose, and which choices were let go: one step
-- of the hundred a Job writes.
CREATE INDEX IF NOT EXISTS step_result_accepted
    ON step_result (job_id, json_extract(body, '$.release_name'))
    WHERE json_extract(body, '$.step') = 'rule chain'
        AND json_extract(body, '$.outcome') = 'accepted';
CREATE INDEX IF NOT EXISTS step_result_shadow ON step_result (job_id)
    WHERE json_extract(body, '$.step') = 'shadow';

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

-- No longer read or written: the backlog search it paced is gone. Kept so a store that holds it
-- opens.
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
-- The next queued Task and the running one, without reading the run.
CREATE INDEX IF NOT EXISTS task_state ON task (run, json_extract(body, '$.state'), id);
-- A Title's waiting move.
CREATE INDEX IF NOT EXISTS task_title_id ON task (json_extract(body, '$.change.title_id'), id);
-- A Media path's waiting scan.
CREATE INDEX IF NOT EXISTS task_media_path_id ON task (
    json_extract(body, '$.change.media_path_id'), id
);
-- The next queued Task of a kind that runs ahead of the bulk kinds.
CREATE INDEX IF NOT EXISTS task_kind ON task (
    run, json_extract(body, '$.state'), json_extract(body, '$.change.kind'), id
);
-- The next queued Task planned with no search while every searching place is taken.
CREATE INDEX IF NOT EXISTS task_searches ON task (
    run, json_extract(body, '$.state'), json_extract(body, '$.change.kind'),
    json_extract(body, '$.searches'), id
);
-- The queued Tasks put off to a later time.
CREATE INDEX IF NOT EXISTS task_not_before ON task (
    run, json_extract(body, '$.state'), json_extract(body, '$.not_before')
) WHERE json_extract(body, '$.not_before') IS NOT NULL;
-- The queued Tasks asked to run now.
CREATE INDEX IF NOT EXISTS task_run_now ON task (run, json_extract(body, '$.state'), id)
    WHERE json_extract(body, '$.run_now') = 1;

-- A run's counts by state, kept with each Task's change so counting reads one row; `ended_at`
-- is set once none waits, and a run ended 30 days is deleted with its Tasks.
CREATE TABLE IF NOT EXISTS task_counts (
    id TEXT PRIMARY KEY,
    queued INTEGER NOT NULL,
    running INTEGER NOT NULL,
    done INTEGER NOT NULL,
    failed INTEGER NOT NULL,
    canceled INTEGER NOT NULL,
    ended_at INTEGER
) STRICT;

-- Each Title's Tasks of a run, as the Organizer's row counts them: canceled ones left out.
-- `reason` is the last failed one's.
CREATE TABLE IF NOT EXISTS task_title_counts (
    run TEXT NOT NULL,
    title_id TEXT NOT NULL,
    tasks INTEGER NOT NULL,
    done INTEGER NOT NULL,
    failed INTEGER NOT NULL,
    reason TEXT,
    PRIMARY KEY (run, title_id)
) STRICT;

-- No longer read or written: `last_search_result` replaced it. Kept so a store that holds it opens.
CREATE TABLE IF NOT EXISTS tuner_search (
    title_id TEXT PRIMARY KEY,
    searched_at INTEGER NOT NULL,
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;

-- What the Trackers last answered for a Title, kept while the Title is (last_search.rs).
-- `asked_for` is a season (`s3`) or a Part's id. `links` are the download links of `body`'s
-- Releases, by id: set to null once 12 hours old, so an old row can never be acted on.
CREATE TABLE IF NOT EXISTS last_search_result (
    title_id TEXT NOT NULL,
    asked_for TEXT NOT NULL,
    searched_at INTEGER NOT NULL,
    body TEXT NOT NULL CHECK (json_valid(body)),
    links TEXT CHECK (json_valid(links)),
    PRIMARY KEY (title_id, asked_for)
) STRICT;

CREATE INDEX IF NOT EXISTS last_search_result_links ON last_search_result (searched_at)
    WHERE links IS NOT NULL;

-- The one search of the Library a tuning save offers (library_search.rs); no row, none is
-- offered. `body` is its `LibrarySearchRecord`.
CREATE TABLE IF NOT EXISTS library_search (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;

-- Each Title of that search; `body` is its `TitleSearched`.
CREATE TABLE IF NOT EXISTS library_search_title (
    title_id TEXT PRIMARY KEY,
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;

-- The Titles Tidy rules list to delete (tidy.rs), since when in Unix seconds, and the rule as it
-- was then: one edited since starts over.
CREATE TABLE IF NOT EXISTS tidy_listed (
    rule_id TEXT NOT NULL,
    title_id TEXT NOT NULL,
    since INTEGER NOT NULL,
    rule TEXT NOT NULL CHECK (json_valid(rule)),
    PRIMARY KEY (rule_id, title_id)
) STRICT;

-- What Tidy rules deleted, which their limit counts. `job_id` is the Job room was made for.
CREATE TABLE IF NOT EXISTS tidy_deleted (
    title_id TEXT NOT NULL,
    rule_id TEXT NOT NULL,
    job_id TEXT,
    at INTEGER NOT NULL,
    bytes INTEGER NOT NULL
) STRICT;

-- The files of a Release's torrent, each path and length, read once and kept while its Title is.
CREATE TABLE IF NOT EXISTS release_file_list (
    title_id TEXT NOT NULL,
    release_id TEXT NOT NULL,
    body TEXT NOT NULL CHECK (json_valid(body)),
    PRIMARY KEY (title_id, release_id)
) STRICT;
