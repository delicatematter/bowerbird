-- A Feed or search failing now marks the Indexer failing as a refused link does, so the
-- columns name the state, and `failing_cause` says which clears it.
ALTER TABLE feed RENAME COLUMN link_error TO failing;
ALTER TABLE feed RENAME COLUMN link_failed_at TO failed_at;
ALTER TABLE feed ADD COLUMN failing_cause TEXT;
-- Before this, a refused link or a signed-out Feed; either clears it now.
UPDATE feed SET failing_cause = 'refused' WHERE failing IS NOT NULL;
