# Kept-state fixture

`store.sql` (a `sqlite3 .dump` of `bowerbird.db`), `state/`, `secrets/` and `key/` are what 9e687df6 (where the store is frozen) wrote, with made-up data. `tests/kept_state.rs` checks the fixture holds a row of every table, then starts the current binary on a copy and reads every row back through the operations pages use.

A failing `kept_state` test means the reader is wrong, not the fixture: fix it by the reader rules ([rust.md](../../../../../docs/conventions/rust.md#stored-records)). When stored records may be reset: [store.md](../../../../../docs/architecture/store.md).

The folders and the store were made in two parts, both 9e687df6's own code. 4d7c7929 removed the scripts that did it.

- Its binary, driven through its operations: one user and a second, three media paths (`standup` is never made), titles adopted from empty files, a want, tags, an ignore, every config kind, secrets, a retimed schedule and one saved setting. Every url is `127.0.0.1`, where nothing answers.
- Its crates' own writes, so serde wrote each row as that build does, for what no operation writes without a download client or a site that answers: jobs with their steps, refusal, collected releases and placing file, a seen release, a sign-in hold, a refused scan, tokens, and the event kinds left.

`key/` is a throwaway key made then. Its secrets are sealed with age, which a later build does not read: `kept_state.rs` seals them again as a move by hand would ([secrets.md](../../../../../docs/architecture/secrets.md#secrets-sealed-with-age)). No session signing key: `serve` makes a new one and the user signs in again.

## Add a row

- **A new table needs a row.** When an operation writes it, run `capture/extend.sh` with a build that has the table. Its copy has no trackers and default settings. Otherwise write the row by hand at the end of `store.sql`, in the shape the function that stores it writes, about the made-up titles already there.
- **A new event kind needs none.** The event rows keep the names their builds wrote, and this build shows none of them.

## Rows that are not what they seem

- `indexer_site_session` is sealed under a throwaway key. The test's new key does not open it, so the start drops it.
- `task_counts` and `task_title_counts` hold what the start of the build that added them counted on this fixture.
- `compare_record`, `compare_read` and `compare_cutoff` hold what the poller kept from the stand-in in `bowerbird-compare`'s tests. The rows of the other `compare_*` tables are made up.
- Salt Meridian's job has a second try of six hand-written steps. Their `compared` and `decided` hold retired reasons, such as `hdr_loss` and `distance`, which must still read.
- Tables `automation`, `automation_run`, `webhook`, `cleanup` and `cleanup_deleted` each hold a hand-written row: a made-up automation, when it last ran, a webhook not sent yet, a film marked and kept, and a film cleanup deleted.
- No build reads `tag_rule_set` or `lets_encrypt_failure` any more. The start drops them.
- "Example script" is a hand-written token with two rows in `token_scope`, as `token::add` writes them. The other tokens are from before scopes: they have no row there, no longer work and are not listed. No build reads `metrics_token` any more. The start drops it.
- The first tracker's id was renamed by hand. Its script is hand-written for a made-up site, in the file and in the event that saved it.

## Shadow state

It is three films, Lantern Harbor, Quiet Meadow and Ember Road, with their wants, parts, files, jobs, steps and events. It is written by the engine of the build that changes it, on a fake tracker, because the binary picks nothing without a metadata service and a tracker that answer: `sh <this folder>/capture/shadow.sh` from the root of that checkout. Lantern Harbor's 1080p pick is replaced by a 2160p one, Quiet Meadow's 1080p pick waits beside its 720p file, and Ember Road's pick ends once its file appears. Only those titles' rows are kept.
