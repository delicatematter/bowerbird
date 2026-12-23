-- At most one row: Bowerbird started with no Media path, so Onboarding asks until it is ended.
CREATE TABLE IF NOT EXISTS onboarding_begun (
    id INTEGER PRIMARY KEY CHECK (id = 1)
) STRICT;

-- At most one row: Onboarding was ended, or skipped. The `onboarding_skipped` Event says by whom and when.
CREATE TABLE IF NOT EXISTS onboarding_skipped (
    id INTEGER PRIMARY KEY CHECK (id = 1)
) STRICT;

-- One row per step a person went on from, with its setting or without it.
CREATE TABLE IF NOT EXISTS onboarding_step_passed (
    step TEXT PRIMARY KEY
) STRICT, WITHOUT ROWID;

-- At most one row: the step that asks about the Profiles was answered.
CREATE TABLE IF NOT EXISTS onboarding_profiles_answered (
    id INTEGER PRIMARY KEY CHECK (id = 1)
) STRICT;
