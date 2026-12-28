-- Ids are entity ids (bowerbird_core::id): TEXT, sorting by creation time.

-- `body` is its `TitleRecord`. No UNIQUE on outside ids: `find_title` decides sameness.
CREATE TABLE IF NOT EXISTS title (
    id TEXT PRIMARY KEY,
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;

-- What each List reads whose id a Title's `lists` holds. Another place or account under the same id
-- is another list: `listed::settle` takes the id off every Title then.
CREATE TABLE IF NOT EXISTS list_identity (
    list_id TEXT PRIMARY KEY,
    place TEXT NOT NULL,
    account TEXT
) STRICT;

-- `body` is its `PartRecord`.
CREATE TABLE IF NOT EXISTS part (
    id TEXT PRIMARY KEY,
    title_id TEXT NOT NULL REFERENCES title (id),
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;

-- State by Title and Title by state without reading the body: `title_list`'s counts and
-- the gauges, measured over 50,000 Parts. Queries spell the expression exactly so.
-- `part_title_state` also serves the foreign key and `title_id = ?`: no `title_id` index.
CREATE INDEX IF NOT EXISTS part_title_state ON part (title_id, json_extract(body, '$.state'));
CREATE INDEX IF NOT EXISTS part_state ON part (json_extract(body, '$.state'), title_id);
-- `title_list`'s Downloads: the few Parts in one, without reading every Part's body.
CREATE INDEX IF NOT EXISTS part_download ON part (title_id)
    WHERE json_extract(body, '$.download') IS NOT NULL;

-- A row until canceled, done ones too: a canceled Want is deleted and the event
-- log keeps it. `body` is its `WantRecord`; one Want per Title.
CREATE TABLE IF NOT EXISTS want (
    id TEXT PRIMARY KEY,
    title_id TEXT NOT NULL UNIQUE REFERENCES title (id),
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;

-- Open Warnings only: answering one deletes it, and the event log keeps it. `body` is its
-- `WarningRecord`; `title_id` is null for a Warning about a Media path, Metadata source or Indexer.
CREATE TABLE IF NOT EXISTS warning (
    id TEXT PRIMARY KEY,
    title_id TEXT REFERENCES title (id),
    want_id TEXT REFERENCES want (id) ON DELETE CASCADE,
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;

CREATE INDEX IF NOT EXISTS warning_title_id ON warning (title_id);

-- Watch data: what a player last said was watched, one row per Title a player lists, played or
-- not. `body` is its `StoredWatch`; each `watch_sync` pass replaces the table whole.
CREATE TABLE IF NOT EXISTS watched (
    title_id TEXT PRIMARY KEY REFERENCES title (id) ON DELETE CASCADE,
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;

-- What is marked for cleanup, approved and kept: a film or a whole show where `season` is null,
-- else one season. `body` is its `Cleanup`; a row that says nothing is deleted. Apart from the
-- Title's `body`, which a refresh writes whole.
CREATE TABLE IF NOT EXISTS cleanup (
    title_id TEXT NOT NULL REFERENCES title (id) ON DELETE CASCADE,
    season INTEGER,
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;

-- SQLite takes nulls as different, so a film's or show's own row counts as season -1.
CREATE UNIQUE INDEX IF NOT EXISTS cleanup_of ON cleanup (title_id, coalesce(season, -1));

-- No build writes it now. A start refuses a table no file defines, and an installed store has it.
CREATE TABLE IF NOT EXISTS tag_rule_set (
    id   TEXT PRIMARY KEY,
    body TEXT NOT NULL
) STRICT;

-- The Automations, so a step reads them in its own transaction. Config owns them: a save writes
-- the row with the file, and each start replaces the table. `body` is an `Automation`.
CREATE TABLE IF NOT EXISTS automation (
    id TEXT PRIMARY KEY,
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;

-- When each Automation last ran. `body` is a `LastRun`.
CREATE TABLE IF NOT EXISTS automation_run (
    id TEXT PRIMARY KEY,
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;

-- What the webhooks not sent yet say, written with the step that asked. `queued` once its
-- `webhook.send` Task is. `body` is a `WaitingWebhook`.
CREATE TABLE IF NOT EXISTS webhook (
    id TEXT PRIMARY KEY,
    automation_id TEXT NOT NULL,
    queued INTEGER NOT NULL DEFAULT 0,
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;

-- Read every second.
CREATE INDEX IF NOT EXISTS webhook_not_queued ON webhook (id) WHERE queued = 0;
