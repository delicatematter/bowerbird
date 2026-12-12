# Backing up and restoring

A Backup is a folder under `backups.dir` (default `<data_dir>/backups`), named by when it was made and the schema version, e.g. `2026-12-12T101500Z-schema5`:

- `bowerbird.db`: a consistent copy of the database, safe to take while Jobs run.
- `config/`: a copy of the Config directory.

`settings.yaml` and the secrets it references are not in it; keep those with your deployment.

Make one with `backup_create` (CLI `bowerbird backup-create`). The `backup` Schedule makes one daily at 03:00 by default (`schedule_set` to change it) and keeps the newest `backups.keep` (default 7, 0 keeps all). `backup_list` and `backup_remove` manage them.

## Restore

1. Check the Backup with the binary you will run: `bowerbird backup-check <backup folder>`. It opens the copy read-only, checks its integrity and that this binary can run its schema, and prints how many Titles, Wants, Jobs and Events it holds and when the newest Event happened.
2. Stop Bowerbird.
3. Delete `bowerbird.db`, `bowerbird.db-wal` and `bowerbird.db-shm` from the data directory (or move them aside), then copy the Backup's `bowerbird.db` there, at `store.path`.
4. Replace the Config directory (`config.dir`, default `<data_dir>/config`) with the Backup's `config/`.
5. Start Bowerbird. A Backup from an older binary is migrated on start; one from a newer binary is refused by `backup-check` and at start.
