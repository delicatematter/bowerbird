-- Backups were removed (docs/architecture/store.md), and with them the `backup` Schedule.
DELETE FROM schedule_run WHERE schedule_id IN (SELECT id FROM schedule WHERE name = 'backup');
DELETE FROM schedule WHERE name = 'backup';
