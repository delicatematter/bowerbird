-- Filled when a metadata source matches the Title.
ALTER TABLE title ADD COLUMN tmdb_id INTEGER;
ALTER TABLE title ADD COLUMN imdb_id TEXT;

-- ReleaseDates, YYYY-MM-DD.
ALTER TABLE part ADD COLUMN cinema TEXT;
ALTER TABLE part ADD COLUMN digital TEXT;
ALTER TABLE part ADD COLUMN physical TEXT;
