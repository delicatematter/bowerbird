-- The Indexer an `indexer_failing` Warning is about; NULL for every other kind.
ALTER TABLE warning ADD COLUMN indexer_id TEXT;
