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

### Downloads leave placeholder files
**Chose:** a download is a timer, one at a time in the order added, that leaves a few bytes per video named after the Release, one per episode for a season pack. The file list rides in the magnet (`x.file`), so the Indexer and torrent client Stubs share no state.
**Over:** real torrent payloads, or a Download that completes with no files.
**Because:** Process, Match and Place need real paths to act on; bytes on disk are what they check, not content.
**Revisit if:** a Processor starts reading content (probe, verify): the placeholder then needs a real container header.

### The Playground's Bowerbird shares the Stubs' network
**Chose:** `network_mode: service:stubs`, so one `settings.yaml` and one Config, all on `127.0.0.1`, serve both Compose and two local `cargo run`s.
**Over:** service hostnames in Compose and a second set of files for a local run.
**Because:** one copy cannot drift. Download and Library paths sit under `/tmp/bowerbird-playground` in both for the same reason.
