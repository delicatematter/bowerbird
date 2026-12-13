-- path is relative to its Root, so moving a Root is a Config change only. A
-- multi-episode file is one row per Part it holds, so a path is unique per Part.
CREATE TABLE IF NOT EXISTS media_file (
    id TEXT PRIMARY KEY,
    part_id TEXT NOT NULL REFERENCES part (id),
    root_id TEXT NOT NULL,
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
    -- An Unchecked word when the file went in without its container read.
    unchecked TEXT,
    -- 1, 2, ... for a film stored in several files (cd1, cd2): together they are its file.
    piece INTEGER,
    -- What made the pieces certainly one film (a Joined word). An upgrade retires a piece
    -- only when this is set: a guess could be a second film.
    joined TEXT,
    UNIQUE (root_id, path, part_id)
) STRICT;

CREATE INDEX IF NOT EXISTS media_file_part_id ON media_file (part_id);

-- What each Root's last scan could not match; each scan replaces its Root's rows.
CREATE TABLE IF NOT EXISTS library_unmatched (
    root_id TEXT NOT NULL,
    path TEXT NOT NULL,
    reason TEXT NOT NULL,
    PRIMARY KEY (root_id, path)
) STRICT;

-- Paths a person said are not media, and everything under them: no scan lists or adopts
-- them again.
CREATE TABLE IF NOT EXISTS library_ignored (
    root_id TEXT NOT NULL,
    path TEXT NOT NULL,
    ignored_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now')),
    PRIMARY KEY (root_id, path)
) STRICT;

-- What the worker's probe found placing a file in each Root can do; a Root's Config
-- storage wins over it.
CREATE TABLE IF NOT EXISTS root_storage (
    root_id TEXT PRIMARY KEY,
    path TEXT NOT NULL,
    -- A StorageProbe (JSON), or NULL when the probe could not write there.
    found TEXT,
    error TEXT,
    probed_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
) STRICT;
