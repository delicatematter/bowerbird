-- Shadow mode is gone (#519).
ALTER TABLE job DROP COLUMN shadow;
ALTER TABLE job DROP COLUMN would_take;
