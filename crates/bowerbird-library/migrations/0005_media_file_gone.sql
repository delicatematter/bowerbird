-- Set when a library_scan found the file missing from disk. Kept, like a replaced row, so
-- the Part's history stays and the file is known again if it comes back.
ALTER TABLE media_file ADD COLUMN gone_at TEXT;
