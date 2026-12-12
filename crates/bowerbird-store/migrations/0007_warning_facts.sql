-- What a Warning shows as values besides its Title, Root, source or Indexer: the files it
-- is about (a JSON array of paths relative to their Root) and why.
ALTER TABLE warning ADD COLUMN paths TEXT NOT NULL DEFAULT '[]';
ALTER TABLE warning ADD COLUMN reason TEXT;
