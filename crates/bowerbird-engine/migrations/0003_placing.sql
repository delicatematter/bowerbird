-- A placement's placing file in the Library (`DestinationPath::placing_path`), recorded
-- before it is written and dropped once it is gone, so startup removes what a crash left.
-- Retention keeps a Job while a row names it: the record outlives the file, never the reverse.
CREATE TABLE placing (
    -- Bytes: a path need not be UTF-8.
    path BLOB PRIMARY KEY,
    job_id TEXT NOT NULL REFERENCES job (id)
) STRICT;
