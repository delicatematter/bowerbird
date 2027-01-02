-- Nothing reads or writes it: the Rate limit is kept in memory. It stays because a store that
-- holds a table no file defines refuses to open.
CREATE TABLE IF NOT EXISTS tracker_rate_limit (
    tracker_id TEXT PRIMARY KEY,
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;

-- Each Tracker's Sign-in hold, so a restart cannot post a password the site may have
-- counted. `body` is its `SignInHoldRecord`.
CREATE TABLE IF NOT EXISTS tracker_sign_in_hold (
    tracker_id TEXT PRIMARY KEY,
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;

-- Each Tracker's Site session, sealed, so a restart goes on with it. `body` is its
-- `StoredSession`.
CREATE TABLE IF NOT EXISTS tracker_site_session (
    tracker_id TEXT PRIMARY KEY,
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;

-- Each Adapter's fixtures. `body` is its `FixtureRecord`.
CREATE TABLE IF NOT EXISTS adapter_fixture (
    adapter_id TEXT NOT NULL,
    name TEXT NOT NULL,
    body TEXT NOT NULL CHECK (json_valid(body)),
    PRIMARY KEY (adapter_id, name)
) STRICT;

-- Each site switched on in the connected Prowlarr that is no Tracker here, by its number there.
-- `body` is its `SiteNotUsed`.
CREATE TABLE IF NOT EXISTS prowlarr_left_out (
    site TEXT PRIMARY KEY,
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;

-- Each site of the connected Prowlarr that a shipped Adapter reads without it and that has a
-- Tracker, by its number there. `body` is its `KeptSite`.
CREATE TABLE IF NOT EXISTS prowlarr_direct_site (
    site TEXT PRIMARY KEY,
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;
