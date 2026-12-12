# Stubs

### HTTP Stubs beside the in-process Fakes
**Chose:** Stubs that speak each service's HTTP API, used by the Playground and by `stubs_flow.rs`, the one end-to-end test: the built binary against the Stubs over REST.
**Over:** only the Fakes in `bowerbird_core::fake`, or recorded fixtures replayed per test.
**Because:** a Fake replaces the client, so settings, URLs, auth, paging and the client code go untested, and nobody can click through the UI with one. Fixtures answer only the requests they recorded, and an end-to-end test wired from them breaks on every struct change. The Fakes stay for the engine's own flow test and unit tests, which need control and no sockets; recorded real responses stay as fixtures in the client crates, where they check real response shapes.
**Revisit if:** a Stub grows logic of its own worth testing; that is the sign it is turning into a second implementation.

### A second binary, outside hard rule 1
**Chose:** crate `bowerbird-stubs` with a library (tests start it in-process on ephemeral ports) and a thin binary, shipped as image `bowerbird-stubs`.
**Over:** a hidden `bowerbird stubs` subcommand.
**Because:** stand-ins compiled into the product would ship to every user. Hard rule 1 describes the product binary.

### Downloads leave tiny Matroska files, some packed
**Chose:** a download is a timer, one at a time in the order added, that leaves a Matroska file of a few hundred bytes per video named after the Release (one per episode for a season pack): headers only, with the picture size the name claims and a film's or an episode's running time. Alien's Releases come as a stored RAR set (`.rar`, `.r00`, `.r01`), Arrival's behind a password. The file list and packing ride in the magnet (`x.file`, `x.pack`), so the Indexer and torrent client Stubs share no state.
**Over:** real torrent payloads or an embedded fixture video; a flag on each request to choose the packing.
**Because:** Verify reads the headers, not the frames, and a generated file needs no fixture with a licence to track. A per-film packing needs no new request shape for Bowerbird's real clients to carry.
**Revisit if:** a check starts decoding frames.

### The Playground's Bowerbird shares the Stubs' network
**Chose:** `network_mode: service:stubs`, so one `settings.yaml` and one Config, all on `127.0.0.1`, serve both Compose and two local `cargo run`s.
**Over:** service hostnames in Compose and a second set of files for a local run.
**Because:** one copy cannot drift. Download and Library paths sit under `/tmp/bowerbird-playground` in both for the same reason.

### Misbehaving Releases by name, on by default
**Chose:** the torrent client Stub stalls with no data, stalls a third done with no seeders, errors, leaves only a sample or will not add a Release whose group is `STALL`, `NOSEEDS`, `ERROR`, `SAMPLE` or `REJECT`. Gladiator, Pulp Fiction, Inception, Interstellar and Whiplash each get one such Release that wins Decide.
**Over:** a Stubs flag that turns misbehaviour on.
**Because:** the marker rides in the name, so the two Stubs still share no state, and the Playground shows recovery with no setup. Every other film takes the happy path, so the tests that use them stay steady.
**Revisit if:** a test needs one of those films to behave.

### A generated catalogue beside the hand-written one
**Chose:** `GeneratedCatalogue`, films and shows made from a seed with our own SplitMix64, served by `Stubs::start_generated` or `--generate-films`/`--generate-shows`; built whole at start, names leaked to the `&'static str` the hand-written catalogue uses. `bowerbird-stubs library` writes the matching tree.
**Over:** a `rand` dependency; generating lazily per request; changing the catalogue types to owned strings.
**Because:** a crate's generator may change its numbers between releases, and the rehearsal must be repeatable. At 500 films and 6,000 episodes the whole catalogue is a few megabytes, so laziness buys nothing; leaking a few hundred kilobytes once per process beats touching every Stub that reads a name. The hand-written catalogue stays the default, so no test that names a film changes.
**Revisit if:** a test starts many generated Stubs in one process, or a catalogue grows past tens of thousands of entries.

### Tests wait for a condition, never for a time
**Chose:** one wait, `bowerbird_stubs::wait::until`, that checks the product's own state until a deadline; tests start Bowerbird on port 0 and wait out its startup scan.
**Over:** fixed sleeps; picking a free port in the test; a setting that holds the startup scan; listening to the Live stream instead of polling.
**Because:** a sleep is too short on a loaded machine and too long everywhere else, and a "nothing happened" sleep passes without the worker having looked. A port picked by the test can be taken before Bowerbird binds it, by another test's server the test would then call. Waiting out the startup scan changes no default that other tests assert. Polling every 50 ms costs a few requests a second; a stream would need a client in every test for no steadier result.
**Revisit if:** a wait's deadline (20 s) is reached by something slow but correct; that is a slow product path, not a reason for a longer deadline.

### A Playground clock, not short intervals, for the soak
**Chose:** `--playground-clock RATE@SINCE` on `serve` and `--clock` on the Stubs: `date::now_seconds`, `date::instant` and SQL's `'now'` run RATE times real time, and the worker's sleeps shrink by RATE. SQL follows through `strftime` and `unixepoch` overridden on each connection.
**Over:** short intervals for every schedule; replacing SQLite's VFS clock; binding the time into every statement.
**Because:** short intervals skip the real ones (the 15-minute Feed, the daily search, the comb, retention by days, six-month still-wanted) and several are not settings. The VFS needs `unsafe`, and binding touches every table's defaults in five crates. Without the flag nothing is overridden, so a normal run pays nothing.
**Revisit if:** a timer measured with `Instant` and not `date::instant` (rate limits, sink retries, the Root probe's retry) starts to matter to a soak; those still run in real time.
