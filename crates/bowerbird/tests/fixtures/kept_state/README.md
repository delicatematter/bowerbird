# Kept-state fixture

`store.sql` (a `sqlite3 .dump` of `bowerbird.db`), `state/`, `secrets/` and `key/` are what 4ae39ba5 (#816, where the store is frozen) wrote, with made-up data. `tests/kept_state.rs` checks the fixture holds a row of every table and every Event kind, then starts the current binary on a copy and reads every row back through the operations pages use.

`capture/capture.sh` makes them in two parts, both 4ae39ba5's own code:

- Its binary, driven through its operations: one user and a second, three Media paths (`standup` is never made), Titles adopted from empty files, a Want, Tags, an ignore, every Config kind, Secrets, a retimed Schedule and one saved setting. Every url is `127.0.0.1`, where nothing answers.
- What no operation writes without a download client or a site that answers: Jobs with their steps, Refusal, collected Releases and placing file, a seen Release, a Sign-in hold, a refused scan, Tokens, and the Event kinds left. Each `capture/<area>.rs` joins its crate at 4ae39ba5 as a test module and calls that crate's own writes, so serde writes each row as that build does.

Run it from the root of a checkout of 4ae39ba5 (needs `curl`, `jq` and `sqlite3`): `sh <this folder>/capture/capture.sh`. `key/` is a throwaway key made then. Its Secrets are sealed with age, which a later build does not read: `kept_state.rs` seals them again as a move by hand would ([secrets.md](../../../../../docs/architecture/secrets.md#secrets-sealed-with-age)). No session signing key: `serve` makes a new one and the user signs in again.

A kind made after 4ae39ba5 gets its row from the build that adds it: `capture/extend.sh <that build's binary> <kind> <operation> '<input>' ...` starts it on the fixture, makes the calls and appends only that kind's new rows. `user_added`, `user_changed`, `user_removed` and `library_unignored` were written so by 92d7a457. No operation writes `download_replaced` (#1055) without a download client: its row is one that build's engine wrote on the fake client, moved onto the fixture's refused Job, Title and Release. Nor does any write `release_shadowed` (#1236) without a Tracker that answers: its row is the fixture's `release_chosen` in the shape that build's engine logs. No operation writes `compare_record` or `compare_read` (#1240): their rows are what that build's poller kept from the stand-in in `bowerbird-compare`'s tests.

A failing `kept_state` test means the reader is wrong, not the fixture: fix it by the reader rules ([rust.md](../../../../../docs/conventions/rust.md#stored-records)). Re-capture only at a planned reset ([store.md](../../../../../docs/architecture/store.md)).
