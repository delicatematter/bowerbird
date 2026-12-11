-- path is relative to the Library's root, so moving the root is a Config change only.
CREATE TABLE media_file (
    id INTEGER PRIMARY KEY,
    part_id INTEGER NOT NULL REFERENCES part (id),
    library_id TEXT NOT NULL,
    path TEXT NOT NULL,
    bytes INTEGER NOT NULL,
    quality TEXT NOT NULL,
    added_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now')),
    UNIQUE (library_id, path)
) STRICT;

CREATE INDEX media_file_part_id ON media_file (part_id);
