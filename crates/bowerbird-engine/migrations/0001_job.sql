CREATE TABLE job (
    id TEXT PRIMARY KEY,
    title_id TEXT NOT NULL REFERENCES title (id),
    -- The Want it was started for, NULL for an upgrade. No foreign key: a Want is deleted
    -- once fulfilled or cancelled, and its Jobs stay as history.
    want_id TEXT,
    stage TEXT NOT NULL,
    state TEXT NOT NULL,
    -- Set when the Job starts, so changing the setting never strands a Job halfway.
    shadow INTEGER NOT NULL,
    -- The chosen Release as JSON. Its link holds Secret markers, never a key.
    release TEXT,
    -- A shadowed Job's choice (`WouldTake`) as JSON. Kept for good, unlike the Parts' copy,
    -- which a placed file or a cancelled Want clears: `would_take_list` reads a whole run.
    would_take TEXT,
    -- Releases a Feed offered, as a JSON array: Search judges these instead of asking the
    -- Indexers. Cleared once a Release is chosen, so a Refusal searches for real.
    offered TEXT,
    -- The name of the one Release a person asked for (`want_search` with `release_name`):
    -- Search judges only that, and a season pack is taken even for one missing episode.
    -- Kept after a choice: if that Release is refused, the Job ends rather than search wider.
    take TEXT,
    -- When it chooses among what it collects (`collected_release`): set once something better
    -- than what is held appeared.
    choose_at TEXT,
    client_download_id TEXT,
    -- Set when the Job ends with files placed from a Download left in the client; cleared
    -- once Bowerbird removes it or the client no longer has it.
    seeding_since TEXT,
    -- Searches this Job stands for: one that ends as the last did, failed with nothing
    -- chosen for the same Parts, folds into it (`job::fold`).
    searches INTEGER NOT NULL DEFAULT 1,
    started_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now')),
    updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
) STRICT;

CREATE INDEX job_title_id ON job (title_id);
CREATE INDEX job_want_id ON job (want_id);
CREATE INDEX job_state ON job (state);
CREATE INDEX job_seeding ON job (seeding_since) WHERE seeding_since IS NOT NULL;

-- The Parts a Job is for: one, or a season's.
CREATE TABLE job_part (
    job_id TEXT NOT NULL REFERENCES job (id),
    part_id TEXT NOT NULL REFERENCES part (id),
    PRIMARY KEY (job_id, part_id)
) STRICT;

CREATE INDEX job_part_part_id ON job_part (part_id);

CREATE TABLE step_result (
    id TEXT PRIMARY KEY,
    job_id TEXT NOT NULL REFERENCES job (id),
    stage TEXT NOT NULL,
    step TEXT NOT NULL,
    outcome TEXT NOT NULL,
    reason TEXT NOT NULL,
    -- The ErrorKind of a plugin's error the Step failed on; `reason` is its message.
    error_kind TEXT,
    release_name TEXT,
    detail TEXT,
    happened_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
) STRICT;

CREATE INDEX step_result_job_id ON step_result (job_id);

-- Why a Title could not be matched to metadata yet. Kept per Title: a Title a scan adopted
-- has no Want of its own, and a Want has exactly one Title.
CREATE TABLE match_attempt (
    -- No foreign key: a match may drop the Title first; the worker sweeps such rows.
    title_id TEXT PRIMARY KEY,
    -- In a row; the wait before the next try grows with it.
    attempts INTEGER NOT NULL,
    reason TEXT NOT NULL,
    -- TitleMetadata JSON array, best first, for an agent to pick from with want_match.
    candidates TEXT NOT NULL,
    -- 1: the source answered and nothing fits; 0: the call failed.
    not_found INTEGER NOT NULL DEFAULT 0,
    attempted_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
) STRICT;

-- A Release given up on for a Part, so Decide skips it. Decide matches by name, not
-- release_id: every Indexer that lists the same upload names it alike.
CREATE TABLE refusal (
    id TEXT PRIMARY KEY,
    part_id TEXT NOT NULL REFERENCES part (id),
    job_id TEXT NOT NULL REFERENCES job (id),
    release_id TEXT NOT NULL,
    release_name TEXT NOT NULL,
    -- The client's id for the Download, a torrent's info hash; NULL when it never got one.
    client_download_id TEXT,
    reason TEXT NOT NULL,
    refused_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
) STRICT;

CREATE INDEX refusal_part_id ON refusal (part_id);

-- Where each Indexer's Feed was left off.
CREATE TABLE feed (
    indexer_id TEXT PRIMARY KEY,
    -- The newest Release the last complete poll processed, and when it was published.
    cursor TEXT,
    cursor_published_at TEXT,
    -- The last poll, whether it worked, and the last one that did.
    polled_at TEXT,
    error TEXT,
    succeeded_at TEXT,
    -- What the last poll read: Releases not seen before, and those that started a Job.
    seen INTEGER NOT NULL DEFAULT 0,
    matched INTEGER NOT NULL DEFAULT 0,
    -- Set when a poll did not reach the Cursor.
    gap_opened_at TEXT,
    -- Set while the Indexer is failing; `failing_cause` says what clears it. Apart from
    -- `error`: the Feed may still work.
    failing TEXT,
    failed_at TEXT,
    failing_cause TEXT,
    -- JSON: the Listings the last poll's contract check dropped, by reason.
    dropped TEXT
) STRICT;

-- Every Release a Feed showed, so none is judged twice.
CREATE TABLE release_seen (
    release_id TEXT PRIMARY KEY,
    seen_at TEXT NOT NULL
) STRICT;

CREATE INDEX release_seen_seen_at ON release_seen (seen_at);

-- Releases a collecting Job keeps for each of its Parts until it chooses (`job.choose_at`).
-- Emptied when the Job chooses or ends, and swept of rows no collecting Job holds; at most
-- 100 per Part.
CREATE TABLE collected_release (
    part_id TEXT NOT NULL REFERENCES part (id),
    release_id TEXT NOT NULL,
    -- The Release as JSON. Its link holds Secret markers, never a key.
    release TEXT NOT NULL,
    indexer_id TEXT NOT NULL,
    -- Its publish time, else when it was first seen: choosing counts from the earliest.
    published_at TEXT NOT NULL,
    -- The Level it meets, 0 best, whether on target, and how far from the target in bytes
    -- per hour: which 100 are kept.
    level INTEGER NOT NULL,
    on_target INTEGER NOT NULL,
    distance INTEGER,
    -- What a Want's page shows: its Quality (size per Part) as JSON, and its bytes per hour,
    -- which needs the running time Decide had in hand.
    bytes_per_hour INTEGER,
    quality TEXT NOT NULL,
    collected_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now')),
    PRIMARY KEY (part_id, release_id)
) STRICT;

-- A placement's placing file in the Library (`DestinationPath::placing_path`), recorded
-- before it is written and dropped once it is gone, so startup removes what a crash left.
-- Retention keeps a Job while a row names it: the record outlives the file, never the reverse.
CREATE TABLE placing (
    -- Bytes: a path need not be UTF-8.
    path BLOB PRIMARY KEY,
    -- The id in the placing file's name: a Job's, or a fresh one for `place_file`, which has
    -- no Job; hence no foreign key.
    job_id TEXT NOT NULL
) STRICT;
