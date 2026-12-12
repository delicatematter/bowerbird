-- The Profile of the Want each caller added last: adding the next one offers it first, in
-- any browser. `caller` is the Caller as Events name it.
CREATE TABLE last_profile (
    caller TEXT PRIMARY KEY,
    profile_id TEXT NOT NULL
) STRICT;
