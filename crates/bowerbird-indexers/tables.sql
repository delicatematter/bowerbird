-- Each Indexer's Rate limit, written a burst ahead: a restart starts from here.
CREATE TABLE IF NOT EXISTS indexer_rate_limit (
    indexer_id TEXT PRIMARY KEY,
    due_at INTEGER NOT NULL,
    paused_until INTEGER,
    quota_day INTEGER NOT NULL,
    quota_used INTEGER NOT NULL
) STRICT;
