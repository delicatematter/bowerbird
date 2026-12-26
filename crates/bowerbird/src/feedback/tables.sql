-- The reports sent. `body` is a `SentFeedback` without its id.
CREATE TABLE IF NOT EXISTS feedback (
    id TEXT PRIMARY KEY,
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;
