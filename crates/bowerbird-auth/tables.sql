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

-- A removed Token's name, from its own Events (`token::logged_name`); without it, the read
-- walks the whole log. A query uses it only if it spells the expression and the WHERE the same.
-- Here, not in the store's tables.sql, because only auth reads it; the store's run first.
CREATE INDEX IF NOT EXISTS event_token_id ON event (json_extract(payload, '$.token_id'))
WHERE name IN ('token_added', 'token_revoked');
