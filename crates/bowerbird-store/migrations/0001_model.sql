-- Ids are entity ids (bowerbird_core::id): TEXT, sorting by creation time.

CREATE TABLE title (
    id TEXT PRIMARY KEY,
    kind TEXT NOT NULL,
    name TEXT NOT NULL,
    year INTEGER,
    -- Filled when a metadata source matches the Title.
    tmdb_id INTEGER,
    imdb_id TEXT,
    tvdb_id INTEGER,
    -- An image URL from the metadata source.
    poster TEXT,
    -- A JSON array of the other names the metadata source knows the Title by.
    aliases TEXT,
    -- A show's ShowType as of the last match or refresh.
    show_type TEXT,
    -- Set by a Want and kept after it; NULL for a Title only adopted from disk.
    profile_id TEXT,
    -- No Profile on purpose: a scan's adopted_profile passes it by.
    never_upgrade INTEGER NOT NULL DEFAULT 0 CHECK (never_upgrade = 0 OR profile_id IS NULL),
    -- The Root a person picked at want_add; files already in a Root win over it.
    picked_root_id TEXT,
    -- A show whose newly announced episodes get a Want by themselves.
    follow INTEGER NOT NULL DEFAULT 0,
    -- Taken out of the Library; a scan does not take its files in again.
    removed_at TEXT,
    -- 1 when the name matched several Titles and nothing narrowed them: the worker stops
    -- trying until want_match picks one or want_add asks again. On the Title, since one a
    -- scan adopted has no Want and can need one too.
    needs_pick INTEGER NOT NULL DEFAULT 0,
    -- When a metadata source last filled the Title in; NULL for one a scan adopted that has
    -- not been matched yet. Ids alone do not say so: a scan reads them from containers and
    -- .nfo files.
    metadata_at TEXT
) STRICT;

CREATE TABLE part (
    id TEXT PRIMARY KEY,
    title_id TEXT NOT NULL REFERENCES title (id),
    state TEXT NOT NULL,
    season INTEGER,
    number INTEGER,
    -- ReleaseDates, YYYY-MM-DD.
    cinema TEXT,
    digital TEXT,
    physical TEXT,
    air TEXT,
    -- An episode's name from the metadata source.
    name TEXT,
    -- The metadata source's running time in minutes: what a Level's sizes per hour are
    -- measured against.
    running_minutes INTEGER,
    -- The latest DownloadProgress (JSON) of the Download holding the Part, while it is
    -- `downloading`.
    download TEXT,
    -- WouldTake (JSON): the Release a shadowed Job chose for it, until a file is recorded.
    would_take TEXT,
    -- When a Job last searched for it, or judged what a Feed offered for it.
    searched_at TEXT,
    -- A person answered keep on a `parts_unlisted` naming this Part: refreshes stop asking.
    unlisted_kept INTEGER NOT NULL DEFAULT 0,
    -- The episode's number across seasons as the metadata source gives it; NULL where it
    -- gives none, and Absolute numbers are counted.
    absolute INTEGER
) STRICT;

CREATE INDEX part_title_id ON part (title_id);

-- A Title's Tags. A refresh replaces the `classifier` rows only; `removed` keeps a Tag the
-- Classifier would give from coming back.
CREATE TABLE title_tag (
    title_id TEXT NOT NULL REFERENCES title (id) ON DELETE CASCADE,
    tag TEXT NOT NULL,
    origin TEXT NOT NULL CHECK (origin IN ('classifier', 'added', 'removed')),
    PRIMARY KEY (title_id, tag)
) STRICT;

-- A row only while something it asked for is missing: fulfilled or cancelled, it is
-- deleted and the event log keeps it. Its Profile is the Title's.
CREATE TABLE want (
    id TEXT PRIMARY KEY,
    title_id TEXT NOT NULL UNIQUE REFERENCES title (id),
    scope TEXT NOT NULL,
    -- NULL until a metadata source matches the Title.
    matched_at TEXT,
    -- 1 when its Jobs grab for real while engine.shadow is on.
    live INTEGER NOT NULL DEFAULT 0,
    -- When a person last said it is still wanted; the next ask waits from here.
    kept_at TEXT,
    added_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
) STRICT;

-- Open Warnings only: answering one deletes it, and the event log keeps it.
CREATE TABLE warning (
    id TEXT PRIMARY KEY,
    kind TEXT NOT NULL,
    -- Null for a `scan_refused`, which names a Root instead.
    title_id TEXT REFERENCES title (id),
    root_id TEXT,
    want_id TEXT REFERENCES want (id) ON DELETE CASCADE,
    -- A JSON array of part ids.
    part_ids TEXT NOT NULL,
    message TEXT NOT NULL,
    -- The Metadata source a `metadata_unavailable` is about; NULL for every other kind.
    metadata_source TEXT,
    -- The Indexer an `indexer_failing` is about; NULL for every other kind.
    indexer_id TEXT,
    -- A JSON array of the files it is about, relative to their Root.
    paths TEXT NOT NULL,
    -- Why, for a `scan_refused`, `metadata_unavailable` or `indexer_failing`.
    reason TEXT,
    raised_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now')),
    -- Set together by warning_dismiss; cleared when it is raised again.
    dismissed_by TEXT,
    dismissed_at TEXT
) STRICT;

CREATE INDEX warning_title_id ON warning (title_id);

-- The Profile of the Want each caller added last: adding the next one offers it first, in
-- any browser. `caller` is the Caller as Events name it.
CREATE TABLE last_profile (
    caller TEXT PRIMARY KEY,
    profile_id TEXT NOT NULL
) STRICT;

-- `seq` is the log's order, not `id`: two processes (the CLI and `serve`) can write ids
-- out of order, and a Sink's cursor must never skip an Event.
CREATE TABLE event (
    id TEXT PRIMARY KEY,
    seq INTEGER NOT NULL UNIQUE,
    happened_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now')),
    name TEXT NOT NULL,
    payload TEXT NOT NULL
) STRICT;

CREATE INDEX event_name ON event (name);
CREATE INDEX event_happened_at ON event (happened_at);

CREATE TRIGGER event_no_update BEFORE UPDATE ON event
BEGIN
    SELECT RAISE(ABORT, 'the event log is append-only');
END;

-- Retention deletes old Events (`events.keep_days`, at least a day); nothing else may.
CREATE TRIGGER event_no_delete BEFORE DELETE ON event
WHEN old.happened_at > strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-1 day')
BEGIN
    SELECT RAISE(ABORT, 'the event log is append-only');
END;
