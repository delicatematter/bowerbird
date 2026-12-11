-- part.name: an episode's name from the metadata source.
-- part.download: the latest DownloadProgress (JSON) of the Download holding the Part, while
-- it is `downloading`.
ALTER TABLE part ADD COLUMN name TEXT;
ALTER TABLE part ADD COLUMN download TEXT;
