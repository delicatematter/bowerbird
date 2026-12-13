-- A user is an email, lowercased. No password: they sign in through OIDC only.
-- display_name stays NULL until they choose one at their first sign-in.
-- sessions_ended_through: a Session id; every Session whose id sorts at or before it is
-- ended (a password reset). Ids sort by creation, finer than a JWT's whole-second iat.
-- new_want_profile_id: the Profile their last want_add named; the store sets and reads it.
CREATE TABLE user (
    id TEXT PRIMARY KEY,
    email TEXT NOT NULL UNIQUE,
    display_name TEXT,
    password_hash TEXT,
    sessions_ended_through TEXT,
    new_want_profile_id TEXT,
    added_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
) STRICT;

-- Sessions signed out before they expire; a row goes once its Session has expired anyway.
CREATE TABLE revoked_session (
    id TEXT PRIMARY KEY,
    expires_at INTEGER NOT NULL
) STRICT;

-- Values are stored as their SHA-256 only: they are random, so a slow hash adds nothing.
CREATE TABLE token (
    id TEXT PRIMARY KEY,
    user_id TEXT NOT NULL REFERENCES user (id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    value_hash TEXT NOT NULL UNIQUE,
    added_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now')),
    UNIQUE (user_id, name)
) STRICT;
