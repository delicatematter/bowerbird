-- `job_id` is the id in the placing file's name: a Job's, or a fresh one for `place_file`,
-- which has no Job; hence no foreign key. SQLite cannot drop one in place.
CREATE TABLE placing_new (
    -- Bytes: a path need not be UTF-8.
    path BLOB PRIMARY KEY,
    job_id TEXT NOT NULL
) STRICT;
INSERT INTO placing_new SELECT path, job_id FROM placing;
DROP TABLE placing;
ALTER TABLE placing_new RENAME TO placing;
