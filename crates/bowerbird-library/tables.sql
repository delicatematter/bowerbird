-- One row per file per Part it holds; `body` is its `MediaFile`. `path` is relative to
-- its Root, so moving a Root is a Config change only. A multi-episode file is one row
-- per Part, so a path is unique per Part.
CREATE TABLE IF NOT EXISTS media_file (
    id TEXT PRIMARY KEY,
    part_id TEXT NOT NULL REFERENCES part (id),
    root_id TEXT NOT NULL,
    path TEXT NOT NULL,
    body TEXT NOT NULL CHECK (json_valid(body)),
    UNIQUE (root_id, path, part_id)
) STRICT;

-- Live (not replaced, not gone) by Part and by Root without reading the body. A query
-- uses them only when it spells each expression exactly as here (store.md).
-- By Part, also `title_list`'s bytes, lowest resolution and size sort.
CREATE INDEX IF NOT EXISTS media_file_live_bytes ON media_file (
    part_id,
    json_extract(body, '$.replaced_by'),
    json_extract(body, '$.gone_at'),
    json_extract(body, '$.quality.resolution'),
    root_id,
    path,
    json_extract(body, '$.bytes')
);

CREATE INDEX IF NOT EXISTS media_file_live_root ON media_file (
    json_extract(body, '$.replaced_by'),
    json_extract(body, '$.gone_at'),
    root_id,
    path,
    json_extract(body, '$.bytes')
);

-- `root_list`'s Titles per Root: live files by Root with their Part, from the index alone.
CREATE INDEX IF NOT EXISTS media_file_live_root_part ON media_file (
    json_extract(body, '$.replaced_by'),
    json_extract(body, '$.gone_at'),
    root_id,
    part_id
);

-- What each Root's last scan could not match; each scan replaces its Root's rows. `body`
-- is its `RootUnmatched`.
CREATE TABLE IF NOT EXISTS library_unmatched (
    root_id TEXT NOT NULL,
    path TEXT NOT NULL,
    body TEXT NOT NULL CHECK (json_valid(body)),
    PRIMARY KEY (root_id, path)
) STRICT;

-- Each Root's last scan that was not refused, quiet or not; `body` is its `Scanned`.
CREATE TABLE IF NOT EXISTS library_last_scan (
    root_id TEXT PRIMARY KEY,
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;

-- Each Root's latest Scan refusal while its `scan_refused` Warning is open; `body` is its
-- `KeptRefusal`.
CREATE TABLE IF NOT EXISTS library_scan_refusal (
    root_id TEXT PRIMARY KEY,
    body TEXT NOT NULL CHECK (json_valid(body))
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
-- storage wins over it. `body` is its `RootProbe`.
CREATE TABLE IF NOT EXISTS root_storage (
    root_id TEXT PRIMARY KEY,
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;
