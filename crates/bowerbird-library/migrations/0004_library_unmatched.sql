-- What each Library's last library_scan could not match; each scan replaces its Library's rows.
CREATE TABLE library_unmatched (
    library_id TEXT NOT NULL,
    path TEXT NOT NULL,
    reason TEXT NOT NULL,
    PRIMARY KEY (library_id, path)
) STRICT;
