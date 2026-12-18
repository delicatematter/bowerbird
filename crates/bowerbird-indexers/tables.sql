-- Each Indexer's Rate limit, written a burst ahead: a restart starts from here. `body` is
-- its `RateLimitRecord`.
CREATE TABLE IF NOT EXISTS indexer_rate_limit (
    indexer_id TEXT PRIMARY KEY,
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;

-- Each Indexer's Sign-in hold, so a restart cannot post a password the site may have
-- counted. `body` is its `SignInHoldRecord`.
CREATE TABLE IF NOT EXISTS indexer_sign_in_hold (
    indexer_id TEXT PRIMARY KEY,
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;

-- Each Indexer's day's sign-ins, so a restart keeps them (#1801). `body` is its
-- `KeptSession`. The Site session itself is never stored (#2662).
CREATE TABLE IF NOT EXISTS indexer_site_session (
    indexer_id TEXT PRIMARY KEY,
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;

-- Each added Adapter's fixtures (#1816); a built-in's come from the binary. `body` is its
-- `FixtureRecord`.
CREATE TABLE IF NOT EXISTS adapter_fixture (
    adapter_id TEXT NOT NULL,
    name TEXT NOT NULL,
    body TEXT NOT NULL CHECK (json_valid(body)),
    PRIMARY KEY (adapter_id, name)
) STRICT;
