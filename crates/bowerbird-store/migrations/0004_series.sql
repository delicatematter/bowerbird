ALTER TABLE title ADD COLUMN tvdb_id INTEGER;

-- ReleaseDates.air, YYYY-MM-DD.
ALTER TABLE part ADD COLUMN air TEXT;
