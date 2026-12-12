-- Takeover became setup's Import (#393): its Event no longer parses. As in 0002, a Sink's
-- cursor on one moves back to the nearest Event kept, which it has already sent.
UPDATE sink_cursor SET event_id = (
    SELECT kept.id FROM event AS kept
    WHERE kept.seq < (SELECT seq FROM event WHERE id = sink_cursor.event_id)
      AND kept.name != 'takeover_applied'
    ORDER BY kept.seq DESC LIMIT 1
)
WHERE event_id IN (SELECT id FROM event WHERE name = 'takeover_applied');

DROP TRIGGER event_no_delete;
DELETE FROM event WHERE name = 'takeover_applied';
-- Copy of crates/bowerbird-store/migrations/0001_model.sql: keep them identical.
CREATE TRIGGER event_no_delete BEFORE DELETE ON event
WHEN old.happened_at > strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-1 day')
BEGIN
    SELECT RAISE(ABORT, 'the event log is append-only');
END;
