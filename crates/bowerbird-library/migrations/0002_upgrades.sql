ALTER TABLE media_file ADD COLUMN revision TEXT NOT NULL DEFAULT '{"version":1,"repack":false}';
-- Set when an upgrade took this file's place; its file is gone from the Library. Kept so
-- a Part's history and a rescan both see the path.
ALTER TABLE media_file ADD COLUMN replaced_by INTEGER REFERENCES media_file (id);
