-- Needs a pick moves from the Want to its Title: a Title a scan adopted has no Want and can
-- need one too.
ALTER TABLE title ADD COLUMN needs_pick INTEGER NOT NULL DEFAULT 0;
UPDATE title SET needs_pick = 1 WHERE id IN (SELECT title_id FROM want WHERE needs_pick = 1);
ALTER TABLE want DROP COLUMN needs_pick;

-- When a metadata source last filled the Title in; NULL for one a scan adopted that has not
-- been matched yet. Ids alone do not say so: a scan reads them from containers and .nfo files.
ALTER TABLE title ADD COLUMN metadata_at TEXT;
-- Before this column, only a match or refresh set a poster.
UPDATE title SET metadata_at = strftime('%Y-%m-%dT%H:%M:%SZ', 'now')
WHERE poster IS NOT NULL
    OR id IN (SELECT title_id FROM want WHERE matched_at IS NOT NULL);
