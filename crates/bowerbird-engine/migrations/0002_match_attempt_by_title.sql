-- Match attempts are kept per Title: a Title a scan adopted has none of its own Want, and a
-- Want has exactly one Title.
CREATE TABLE match_attempt_by_title (
    -- No foreign key: a match may drop the Title first; the worker sweeps such rows.
    title_id TEXT PRIMARY KEY,
    attempts INTEGER NOT NULL,
    reason TEXT NOT NULL,
    candidates TEXT NOT NULL,
    -- 1: the source answered and nothing fits; 0: the call failed.
    not_found INTEGER NOT NULL DEFAULT 0,
    attempted_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
) STRICT;

INSERT INTO match_attempt_by_title (title_id, attempts, reason, candidates, attempted_at)
SELECT want.title_id, attempts, reason, candidates, attempted_at
FROM match_attempt JOIN want ON want.id = match_attempt.want_id;

DROP TABLE match_attempt;
ALTER TABLE match_attempt_by_title RENAME TO match_attempt;
