# Kept-state fixture

`data/` is what `serve` wrote at b50e035f (main, 13 Dec 2026, before #541), captured by `capture.sh`; `tests/kept_state.rs` starts the current binary on a copy. Synthetic: one user, three Roots, Titles adopted from empty files, one Want, a retimed Schedule, an Indexer pointed at `127.0.0.1:9` with its Secret an environment variable, and one saved setting. No session signing key: `serve` makes a new one and the user signs in again.

The Root paths name `/tmp/bowerbird-kept-state`, which only exists during a capture; the test checks them as stored. Its Schedules fall due a few hours after the capture: `library_scan` then finds the Roots missing and `missing_search` asks `127.0.0.1:9`, which refuses. Neither changes what the test checks.

A PR that changes a stored shape re-captures, until #569's step 7 freezes the fixture. From the repo root (needs `curl` and `jq`):

```sh
cargo build -p bowerbird && sh crates/bowerbird/tests/fixtures/kept_state/capture.sh target/debug/bowerbird
```

then update the commit above.
