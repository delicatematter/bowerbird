-- A multi-episode file is one row per Part it holds, so a path is unique per Part.
-- SQLite cannot change a constraint in place: the table is rebuilt with its ids.
PRAGMA defer_foreign_keys = ON;

CREATE TABLE media_file_new (
    id INTEGER PRIMARY KEY,
    part_id INTEGER NOT NULL REFERENCES part (id),
    library_id TEXT NOT NULL,
    path TEXT NOT NULL,
    bytes INTEGER NOT NULL,
    quality TEXT NOT NULL,
    added_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now')),
    revision TEXT NOT NULL DEFAULT '{"version":1,"repack":false}',
    -- Set when an upgrade took this file's place; its file is gone from the Library. Kept so
    -- a Part's history and a rescan both see the path.
    replaced_by INTEGER REFERENCES media_file_new (id),
    UNIQUE (library_id, path, part_id)
) STRICT;

INSERT INTO media_file_new (id, part_id, library_id, path, bytes, quality, added_at, revision,
        replaced_by)
    SELECT id, part_id, library_id, path, bytes, quality, added_at, revision, replaced_by
    FROM media_file;

DROP TABLE media_file;
ALTER TABLE media_file_new RENAME TO media_file;

CREATE INDEX media_file_part_id ON media_file (part_id);
