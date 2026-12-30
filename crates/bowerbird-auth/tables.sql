-- A user's `body` is its `UserRecord`; `email` is copied from it.
CREATE TABLE IF NOT EXISTS user (
    id TEXT PRIMARY KEY,
    email TEXT NOT NULL UNIQUE,
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;

-- Emails of removed users: OIDC adds none of them again. `user_add` takes the row out.
CREATE TABLE IF NOT EXISTS removed_user (
    email TEXT PRIMARY KEY
) STRICT;

-- Every Session and Token: valid while its row is there, not revoked and not expired.
-- Sign-out and a password change delete Session rows; Revoke marks a Token's row, which
-- keeps its name for Activity until retention forgets it. Times are Unix seconds.
CREATE TABLE IF NOT EXISTS credential (
    id TEXT PRIMARY KEY,
    user_id TEXT NOT NULL REFERENCES user (id) ON DELETE CASCADE,
    kind TEXT NOT NULL CHECK (kind IN ('session', 'token')),
    name TEXT CHECK ((kind = 'token') = (name IS NOT NULL)),
    added_at INTEGER NOT NULL,
    expires_at INTEGER NOT NULL,
    revoked INTEGER NOT NULL DEFAULT 0 CHECK (revoked IN (0, 1))
) STRICT;

-- What each Token may do. One without a row, from before scopes, is refused.
CREATE TABLE IF NOT EXISTS token_scope (
    id TEXT NOT NULL REFERENCES credential (id) ON DELETE CASCADE,
    scope TEXT NOT NULL,
    PRIMARY KEY (id, scope)
) STRICT, WITHOUT ROWID;

-- Let's Encrypt's last failed request, until one succeeds; `body` is its `Failure`.
-- In the store, not memory, so a restart never shortens the back-off.
CREATE TABLE IF NOT EXISTS lets_encrypt_failure (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;
