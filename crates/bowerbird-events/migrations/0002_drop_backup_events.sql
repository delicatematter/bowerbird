-- Backups were removed (docs/architecture/store.md): their Events, and those of the
-- `backup` Schedule, no longer parse, and reading the log stops at the first one. Here
-- rather than in the store's area because a Sink's cursor may point at one: it moves
-- back to the nearest Event kept, which it has already sent (or to none).
CREATE TEMP TABLE doomed AS
SELECT seq FROM event
WHERE name IN ('backup_created', 'backup_failed', 'backup_removed')
   OR (name IN ('schedule_ran', 'schedule_changed')
       AND json_extract(payload, '$.schedule') = 'backup');

UPDATE sink_cursor SET event_id = (
    SELECT kept.id FROM event AS kept
    WHERE kept.seq < (SELECT seq FROM event WHERE id = sink_cursor.event_id)
      AND kept.seq NOT IN (SELECT seq FROM doomed)
    ORDER BY kept.seq DESC LIMIT 1
)
WHERE event_id IN (SELECT id FROM event WHERE seq IN (SELECT seq FROM doomed));

DROP TRIGGER event_no_delete;
DELETE FROM event WHERE seq IN (SELECT seq FROM doomed);
-- Copy of crates/bowerbird-store/migrations/0001_model.sql: keep them identical.
CREATE TRIGGER event_no_delete BEFORE DELETE ON event
WHEN old.happened_at > strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-1 day')
BEGIN
    SELECT RAISE(ABORT, 'the event log is append-only');
END;

DROP TABLE doomed;
