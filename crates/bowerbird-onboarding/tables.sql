-- At most one row: Onboarding was skipped. The `onboarding_skipped` Event says by whom and when.
CREATE TABLE IF NOT EXISTS onboarding_skipped (
    id INTEGER PRIMARY KEY CHECK (id = 1)
) STRICT;
