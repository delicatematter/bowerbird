-- The Metadata source a `metadata_unavailable` Warning is about; NULL for every other kind.
ALTER TABLE warning ADD COLUMN metadata_source TEXT;
-- A person answered keep on a `parts_unlisted` naming this Part: refreshes stop asking.
ALTER TABLE part ADD COLUMN unlisted_kept INTEGER NOT NULL DEFAULT 0;
