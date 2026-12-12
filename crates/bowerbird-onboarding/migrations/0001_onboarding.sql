-- At most one row: Onboarding was skipped, by whom.
CREATE TABLE onboarding_skipped (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    skipped_at INTEGER NOT NULL,
    by TEXT NOT NULL
) STRICT;
