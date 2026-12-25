-- One row per record of a Sonarr's or Radarr's history, keyed by the source and its own
-- record id; `body` is its `CompareRecord`.
CREATE TABLE IF NOT EXISTS compare_record (
    source TEXT NOT NULL,
    id INTEGER NOT NULL,
    body TEXT NOT NULL CHECK (json_valid(body)),
    PRIMARY KEY (source, id)
) STRICT;

-- How far each source's history is read: the newest record kept, or when reading began.
CREATE TABLE IF NOT EXISTS compare_read (
    source TEXT PRIMARY KEY,
    read_to TEXT NOT NULL
) STRICT;

-- When each source's history last answered, moved with `compare_read`.
CREATE TABLE IF NOT EXISTS compare_last_read (
    source TEXT PRIMARY KEY,
    read_at TEXT NOT NULL
) STRICT;

-- `compare_list` reads a window of records by time without walking the history.
CREATE INDEX IF NOT EXISTS compare_record_at ON compare_record (json_extract(body, '$.at'));

-- Whether each file a Sonarr or Radarr holds meets its quality cutoff, by film or episode,
-- as the hourly Import last read it; `part` is its `ComparedPart` as JSON.
CREATE TABLE IF NOT EXISTS compare_cutoff (
    source TEXT NOT NULL,
    part TEXT NOT NULL,
    met INTEGER NOT NULL,
    PRIMARY KEY (source, part)
) STRICT;

-- When an Import last read all of a source's files: before it, `compare_cutoff`
-- holds nothing to judge their side by.
CREATE TABLE IF NOT EXISTS compare_cutoff_read (
    source TEXT PRIMARY KEY,
    read_at TEXT NOT NULL
) STRICT;

-- No longer read or written: `compare_from` replaced it. Kept so a store that holds it opens.
CREATE TABLE IF NOT EXISTS compare_began (
    source TEXT PRIMARY KEY,
    began_at TEXT NOT NULL
) STRICT;

-- From when each source's grabs are compared, set once: its import was in and a Feed was read. A
-- grab before it is no row and is never searched for.
CREATE TABLE IF NOT EXISTS compare_from (
    source TEXT PRIMARY KEY,
    compared_from TEXT NOT NULL
) STRICT;

-- Compare's own search for a grab of theirs, keyed by the grab's record; `body` is its
-- `CompareSearch`. A pack's records share one search.
CREATE TABLE IF NOT EXISTS compare_search (
    source TEXT NOT NULL,
    id INTEGER NOT NULL,
    body TEXT NOT NULL CHECK (json_valid(body)),
    PRIMARY KEY (source, id)
) STRICT;

-- The Profile a person confirmed at an Import for each of a source's quality profiles, by
-- its name there. The Imports Shadow runs take it.
CREATE TABLE IF NOT EXISTS import_profile (
    source TEXT NOT NULL,
    name TEXT NOT NULL,
    profile_id TEXT NOT NULL,
    PRIMARY KEY (source, name)
) STRICT;

-- The Media path a person confirmed at an Import for each of a source's root folders, by the
-- folder's path there. The Imports Shadow runs take it.
CREATE TABLE IF NOT EXISTS import_root_folder (
    source TEXT NOT NULL,
    folder TEXT NOT NULL,
    media_path_id TEXT NOT NULL,
    PRIMARY KEY (source, folder)
) STRICT;

-- What a person said in setup of a source's folder none of whose files was found: `inside` is
-- where it is in its `import_root_folder` Media path, empty for the Media path itself, and null
-- when they set it aside. A folder with no row here is the Media path itself.
CREATE TABLE IF NOT EXISTS import_unseen_folder (
    source TEXT NOT NULL,
    folder TEXT NOT NULL,
    inside TEXT,
    PRIMARY KEY (source, folder)
) STRICT;

-- What setup's last import read of each source, so its step shows it again; `body` is a
-- `SourceFound`.
CREATE TABLE IF NOT EXISTS import_found (
    source TEXT PRIMARY KEY,
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;

-- Every film or show a source held at its last whole read, by its TMDB or TVDB id. Only older
-- builds filled `path`.
CREATE TABLE IF NOT EXISTS import_title (
    source TEXT NOT NULL,
    external_id INTEGER NOT NULL,
    path TEXT,
    PRIMARY KEY (source, external_id)
) STRICT;

-- Setup's Import from when it has read its sources until all of it is in, so a restart goes on
-- with it; `body` is its `Kept`. No API key is in it.
CREATE TABLE IF NOT EXISTS import_waiting (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;

-- Each film or show that Import read, in the source's order; `body` is its `SourceItem`.
CREATE TABLE IF NOT EXISTS import_waiting_item (
    source TEXT NOT NULL,
    position INTEGER NOT NULL,
    body TEXT NOT NULL CHECK (json_valid(body)),
    PRIMARY KEY (source, position)
) STRICT;

-- The download client and Trackers a source uses, as setup's last Import read them; `body` is its
-- `Offered`. It has no password or key field; an address is as the source holds it.
CREATE TABLE IF NOT EXISTS import_offered (
    source TEXT PRIMARY KEY,
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;
