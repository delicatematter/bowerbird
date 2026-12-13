# Kept-state fixture

`state/`, `secrets/` and `key/` are what `serve` wrote with #635 (#629, one stored time format, 13 Dec 2026), captured by `capture.sh`; `tests/kept_state.rs` starts the current binary on a copy. Synthetic: one user, three Roots, Titles adopted from empty files, one Want, a retimed Schedule, an Indexer pointed at `127.0.0.1:9` with a dummy Secret, and one saved setting. `key/` is a throwaway key made at the capture. No session signing key: `serve` makes a new one and the user signs in again.

The Root paths name `/tmp/bowerbird-kept-state`, which only exists during a capture; the test checks them as stored. Its Schedules fall due a few hours after the capture: `library_scan` then finds the Roots missing and `missing_search` asks `127.0.0.1:9`, which refuses. Neither changes what the test checks.

A PR that changes a stored shape or where the store lives re-captures, until #569's step 7 freezes the fixture. From the repo root (needs `curl` and `jq`):

```sh
cargo build -p bowerbird && sh crates/bowerbird/tests/fixtures/kept_state/capture.sh target/debug/bowerbird
```

then update the build named above.
