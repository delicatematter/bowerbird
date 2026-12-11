-- path is relative to the Library's root, so moving the root is a Config change only. A
-- multi-episode file is one row per Part it holds, so a path is unique per Part.
CREATE TABLE media_file (
    id TEXT PRIMARY KEY,
    part_id TEXT NOT NULL REFERENCES part (id),
    library_id TEXT NOT NULL,
    path TEXT NOT NULL,
    bytes INTEGER NOT NULL,
    quality TEXT NOT NULL,
    added_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now')),
    revision TEXT NOT NULL DEFAULT '{"version":1,"repack":false}',
    -- Set when an upgrade took this file's place; its file is gone from the Library. Kept so
    -- a Part's history and a rescan both see the path.
    replaced_by TEXT REFERENCES media_file (id),
    -- Set when a library_scan found the file missing from disk. Kept, like a replaced row, so
    -- the Part's history stays and the file is known again if it comes back.
    gone_at TEXT,
    UNIQUE (library_id, path, part_id)
) STRICT;

CREATE INDEX media_file_part_id ON media_file (part_id);

-- What each Library's last library_scan could not match; each scan replaces its Library's rows.
CREATE TABLE library_unmatched (
    library_id TEXT NOT NULL,
    path TEXT NOT NULL,
    reason TEXT NOT NULL,
    PRIMARY KEY (library_id, path)
) STRICT;
