-- The worker's last try to match a pending Want on its own.
CREATE TABLE match_attempt (
    want_id INTEGER PRIMARY KEY REFERENCES want (id),
    -- In a row; the wait before the next try grows with it.
    attempts INTEGER NOT NULL,
    reason TEXT NOT NULL,
    -- TitleMetadata JSON array, best first, for an agent to pick from with want_match.
    candidates TEXT NOT NULL,
    attempted_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
) STRICT;
