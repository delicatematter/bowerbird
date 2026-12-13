# Kept-state fixture

`store.sql` (a `sqlite3 .dump` of `bowerbird.db`), `state/`, `secrets/` and `key/` are what `serve` wrote with #757 (#396, 13 Dec 2026), captured by `capture.sh`; `tests/kept_state.rs` loads the dump into a copy of the folders and starts the current binary on them. Synthetic: one user, three Media paths, Titles adopted from empty files, one Want, a retimed Schedule, an Indexer pointed at `127.0.0.1:9` with a dummy Secret, and one saved setting. `key/` is a throwaway key made at the capture. No session signing key: `serve` makes a new one and the user signs in again.

The Media paths name `/tmp/bowerbird-kept-state`, which only exists during a capture; the test checks them as stored. Its Schedules fall due a few hours after the capture: `library_scan` then finds the Media paths missing and `missing_search` asks `127.0.0.1:9`, which refuses. Neither changes what the test checks.

Frozen at #757; that capture added the Media paths by three `media_path_add` calls, which `capture.sh` now makes one `settings_save`, so a re-capture stores different Events. A failing `kept_state` test means the reader is wrong, not the fixture: fix it by the reader rules ([rust.md](../../../../../docs/conventions/rust.md#stored-records)).

The one stored-state fixture, re-captured only at a planned reset ([store.md](../../../../../docs/architecture/store.md)). From the repo root (needs `curl`, `jq` and `sqlite3`):

```sh
cargo build -p bowerbird && sh crates/bowerbird/tests/fixtures/kept_state/capture.sh target/debug/bowerbird
```

then update the build named above.
