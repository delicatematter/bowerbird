# Kept-state fixture: every kind

`bowerbird.db` is a store bfe6efea (#649, the freeze) wrote through its own write paths, with at least one row of every table that commit has: each document kind with its optional fields present and absent, every kept table, and every Event kind in `event`. The [first fixture](../kept_state/README.md) holds rows of only some kinds, so a reader that cannot read an older match attempt passed CI (#685, #697).

Each area's `reads_every_*` test opens a copy with today's code, so the open-time check runs, and reads every row of its tables that hold a body through that kind's own read function and the list reads that serve it; tables without one get only the open-time check. `bowerbird_store`'s `kept_state_all` tests fail when a table in the fixture has no row, or a table made since is not named in `AFTER_KEPT_STATE_ALL` with the PR that added it.

Rows keep fields later removed, such as a Sink status's `fallback`; readers ignore them.

Test values only: `example.com` and `example.org` addresses, `/tmp/bowerbird-kept-state` paths, the hash of a made-up password, and a Secret marker in place of the one Indexer key.

Frozen like the first. A failing test means the reader is wrong, not the fixture: fix it by the reader rules ([rust.md](../../../../../docs/conventions/rust.md#stored-records)). `capture/` holds one test module per area, written against bfe6efea's code; `capture.sh` adds each to its crate as a child of the file whose private write it calls, runs them in an order the foreign keys allow, and writes `bowerbird.db` here. From the root of a checkout of bfe6efea (needs `sqlite3`):

```sh
sh <this repo>/crates/bowerbird/tests/fixtures/kept_state_all/capture.sh
```
