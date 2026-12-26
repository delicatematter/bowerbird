-- One row per report (worker/feedback.ts). `day` is the UTC day it came.
CREATE TABLE feedback (
  id INTEGER PRIMARY KEY,
  -- Bowerbird's id of it: one sent again after a lost answer is stored once.
  report TEXT NOT NULL UNIQUE,
  day TEXT NOT NULL,
  install TEXT NOT NULL,
  version TEXT NOT NULL,
  about TEXT,
  kind TEXT,
  doing TEXT,
  happened TEXT,
  expected TEXT,
  feedback TEXT
) STRICT;

-- The day's counts and the daily delete.
CREATE INDEX feedback_day ON feedback (day, install);
