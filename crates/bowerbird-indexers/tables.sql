-- Each Indexer's Rate limit, written a burst ahead: a restart starts from here. `body` is
-- its `RateLimitRecord`.
CREATE TABLE IF NOT EXISTS indexer_rate_limit (
    indexer_id TEXT PRIMARY KEY,
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;
