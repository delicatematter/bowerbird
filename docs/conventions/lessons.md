# Lessons

What has bitten us, one line each, and what to do instead. Lessons, not rules: nothing checks a pull request against them. At most 25: past that, merge two or drop the least useful, and drop one a test has made impossible.

## Stored state

- A field added to a stored record without a default stopped every older row decoding (#685, #682): `Option` or `#[serde(default)]` ([rust.md](rust.md#stored-records)), with a test on a body lacking the key. #1076's `relink` rebuilt a media file field by field and dropped #1068's new `declared_bytes`, merged the same hour: copy a stored row with `..row.clone()`. A strict contract type merged into a stored one brought `deny_unknown_fields` into the store (#869): the contract keeps its own type. Installed stores are kept, so "rebuild the store" is never the fix.
- Making `title_changed.change` required broke `event_list` on a kept store (#711), a review that dropped `release_placed.replaced`'s default as a "shim" hid every older placement (#894), one that dropped a Job record's as "old dev data" stopped every older Job reading (#909), and #685 and #894 passed CI because `kept_state` held no row of that kind (#697): an Event's fields, and those of the served structs it embeds, are stored fields too, and a new table or Event kind adds its row to `kept_state`.
- A `tables.sql` edited in place failed every Job insert on a kept store (#580): follow [store.md](../architecture/store.md), which only adds.

## Races and invariants

- An unreadable stored Rate limit gave a fresh burst (#624), and a Live stream outlived its Session (#683): a read that fails refuses, and a long-lived connection checks its credential again every tick.
- A worker wrote a choice judged under the old Profile (#679, #674): a write resting on a read made before an await reads it again in its transaction and starts over if it moved.
- A row keyed by its list index showed the next item's key as removed once an earlier item went (#709), and replaced files deduped on their relative path alone made two Media paths' files one (#914): follow a list item by its whole identity, never by its index or part of its key. A folder added again moved its files to the new Media path id but left its Titles' picks on the old one (#1926): moving an id moves every table that stores it. A removed Adapter left its fixtures for the next one saved under its id (#2396): removing an item deletes the rows it owns, through `Config::delete_with`.
- `read_only` Warnings were raised by the reads that met the Media path, so which ones showed depended on the pages someone had opened (#776), and a `metadata_unavailable` that only its source's next answer closed stayed open for good once settings sent no call there (#1723): the change of state raises a Warning, every way out of that state closes it, and a read writes nothing.
- A Media path's last scan lived in statics, so a restart showed an older one (#682), and a Tracker's daily sign-in cap counted in memory gave three more at each restart (#1801): what a page shows, and any limit promised to a site, lives in the store.
- Splitting `send_limited` left a public half that skipped the limit (#696), and removing a Title deleted in a Media path that placing refused (#992): let the type carry the proof.
- A wall-clock read where the caller passed `now` turned main red (#510), and a match stamped by the wall clock hid its own round's search (#1986): use the `now` you were handed, in every helper too. A UI test read the real clock and failed in the half hour after midnight (#1894): a test whose expected text depends on the date pins the clock. Tests bounded by a real-time deadline, or reading a count or the last call before a poll or render settled, flaked under the full suite on a loaded Mac (#1940, #1957, #1959, #1967): wait on the event the test is about, never on elapsed time.
- A refused setting or Config value came back in `config_list`, `settings_get` and log lines, and it was a key typed into the wrong field (#933, #934, #935), then again through serde's messages and a kind's own checks (#984): an error names the field and why, never the value.

## One place

- The same rule written twice drifted apart (#676, #648, #643, #700, #707), and #1501 moved test helpers into `test_router.rs` but wrote a second MCP request builder beside the one it left behind; #2056 wrote a second dotted-key diff beside the settings', and #2058 gave Profiles a copy of Adapters' origin enum: search for the rule before writing it, then one function, moved whole; the server serves the result a page needs.
- Merged changes left the old word or behavior in docs and operation descriptions (#458, #605; #1108 left Want states' "for an hour" after the stall limits went to days; #1199's review renamed `refused` to `refusals` and `want_get`'s description kept the old name; #1417 brought back `fulfil` in the hour #1415 renamed it): the pull request fixes every text it makes false. #1647 merged its `BEHAVIORS.md` lines and vocabulary row twice, and #2143 renumbered its statement to 8.33 but still pointed at 8.32: after a rebase, read the doc diff once more. A behavior statement was rewritten to match faulty code (#651): where code and [`BEHAVIORS.md`](../../BEHAVIORS.md) disagree, file the fault.
- Never upgrade rode in the Profile select as a fake Profile id, so a held film with no Want could pick only it, and every focused field was drawn red like an error (#1802); Media path rules drawn as Tag chips read as a Title's Tag `film` (#1823): a second setting gets its own control, red means only an error, and one concept never wears another's look.

## Outside services

- Tracker Two's unasked gzip read as signed out (#602), Tracker One's empty 200 as no results (#477), and the relay's own 404 as TMDB's not found, because the stand-in relay answered a bare 404 (#2152): compare with what the site documents, or the relay's code, and record the real answer as a fixture first.
- A retried sign-in can lock a private tracker account (#599): once a request carrying the Access has left, the attempt is spent.
- A passkey in a path slipped past a redactor that knew parameter names (#328), and a recorded Sonarr and Radarr listing is a list of what someone owns (#916): redact by the Access's values, and never record a listing of what the operator owns. Twelve Tracker fixtures kept real titles, groups, ids and info hashes, and #2424 rewrote them: a kept fixture gets made-up ones in the recorded shape.
- reqwest sent `X-Api-Key` on across a redirect to another host (#855), and `matroska` allocated from sizes in the file, so 30 bytes aborted the process (#853): check what a crate does with hostile input before it sees an outside answer or file.
- An unknown Config key stopped `serve` or silently dropped its item (#568, #652): drop the key, never the item, and log it by name.

## Size and process

- A Media path filter fine on the sample took 72 s at 5,000 Titles (#649), and a new index made the Title page's files walk every live file (#704): a page's queries and every new index go in [`query_plans.rs`](../../crates/bowerbird/src/query_plans.rs), which fails a plan that walks a growing table.
- Two green pull requests can make main red together: rebase onto current main and run the full gate on the exact tree you push before merging.
- #1397 changed only `ci-image.yml`'s triggers and merged with its image build canceled; `tag.sh` hashes that file, so every later PR failed "the CI image matches its inputs" (#1409): a PR touching a file `tag.sh` hashes builds the image and repins it before it merges.
- A check nobody had seen fail reported wrong (#659, #697): show a new check failing on its fault before trusting it. A per-test tracing `set_default` lost a log line whenever another test thread hit its callsite first (#1088): capture through the global subscriber in [`logs.rs`](../../crates/bowerbird/src/logs.rs).
- Inbound and outbound Webhooks, Profile `except`, MPEG-TS parsers and Adapter helpers no Adapter called took four PRs and about 3,500 lines to delete (#748, #749, #750, #915): build only what `BEHAVIORS.md` or the issue asks for, against a real answer.
