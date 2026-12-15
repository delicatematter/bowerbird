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

-- Each Indexer's Site session, so a restart costs no sign-in (#1799). `body` is its
-- `KeptSession`: the cookies sealed with the Secrets' key.
CREATE TABLE IF NOT EXISTS indexer_site_session (
    indexer_id TEXT PRIMARY KEY,
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;
