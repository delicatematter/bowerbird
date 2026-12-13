-- One row per file per Part it holds; `body` is its `MediaFile`. `path` is relative to
-- its Media path, so moving a Media path is a Config change only. A multi-episode file is one row
-- per Part, so a path is unique per Part.
CREATE TABLE IF NOT EXISTS media_file (
    id TEXT PRIMARY KEY,
    part_id TEXT NOT NULL REFERENCES part (id),
    media_path_id TEXT NOT NULL,
    path TEXT NOT NULL,
    body TEXT NOT NULL CHECK (json_valid(body)),
    UNIQUE (media_path_id, path, part_id)
) STRICT;

-- Live (not replaced, not gone) by Part and by Media path without reading the body. A query
-- uses them only when it spells each expression exactly as here (store.md).
-- By Part, also `title_list`'s bytes, lowest resolution and size sort.
CREATE INDEX IF NOT EXISTS media_file_live_bytes ON media_file (
    part_id,
    json_extract(body, '$.replaced_by'),
    json_extract(body, '$.gone_at'),
    json_extract(body, '$.quality.resolution'),
    media_path_id,
    path,
    json_extract(body, '$.bytes')
);

CREATE INDEX IF NOT EXISTS media_file_live_media_path ON media_file (
    json_extract(body, '$.replaced_by'),
    json_extract(body, '$.gone_at'),
    media_path_id,
    path,
    json_extract(body, '$.bytes')
);

-- `media_path_list`'s Titles per Media path: live files by Media path with their Part, from the index alone.
CREATE INDEX IF NOT EXISTS media_file_live_media_path_part ON media_file (
    json_extract(body, '$.replaced_by'),
    json_extract(body, '$.gone_at'),
    media_path_id,
    part_id
);

-- What each Media path's last scan could not match; each scan replaces its Media path's rows. `body`
-- is its `MediaPathUnmatched`.
CREATE TABLE IF NOT EXISTS library_unmatched (
    media_path_id TEXT NOT NULL,
    path TEXT NOT NULL,
    body TEXT NOT NULL CHECK (json_valid(body)),
    PRIMARY KEY (media_path_id, path)
) STRICT;

-- Each Media path's last scan that was not refused, quiet or not; `body` is its `Scanned`.
CREATE TABLE IF NOT EXISTS library_last_scan (
    media_path_id TEXT PRIMARY KEY,
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;

-- Each Media path's latest Scan refusal while its `scan_refused` Warning is open; `body` is its
-- `KeptRefusal`.
CREATE TABLE IF NOT EXISTS library_scan_refusal (
    media_path_id TEXT PRIMARY KEY,
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;

-- Paths a person said are not media, and everything under them: no scan lists or adopts
-- them again.
CREATE TABLE IF NOT EXISTS library_ignored (
    media_path_id TEXT NOT NULL,
    path TEXT NOT NULL,
    ignored_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now')),
    PRIMARY KEY (media_path_id, path)
) STRICT;

-- What the worker's probe found placing a file in each Media path can do; a Media path's Config
-- storage wins over it. `body` is its `MediaPathProbe`.
CREATE TABLE IF NOT EXISTS media_path_storage (
    media_path_id TEXT PRIMARY KEY,
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;
