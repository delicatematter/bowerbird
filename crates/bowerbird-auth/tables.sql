-- A user's `body` is its `UserRecord`; `email` is copied from it.
CREATE TABLE IF NOT EXISTS user (
    id TEXT PRIMARY KEY,
    email TEXT NOT NULL UNIQUE,
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;

-- Sessions signed out before they expire; a row goes once its Session has expired anyway.
CREATE TABLE IF NOT EXISTS revoked_session (
    id TEXT PRIMARY KEY,
    expires_at INTEGER NOT NULL
) STRICT;

-- A Token is a JWT; `body` is its `TokenRecord`, what the list shows. A Token is live
-- while its row is: Revoke deletes it.
CREATE TABLE IF NOT EXISTS token (
    id TEXT PRIMARY KEY,
    user_id TEXT NOT NULL REFERENCES user (id) ON DELETE CASCADE,
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;
