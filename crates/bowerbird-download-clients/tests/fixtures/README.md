# Download client answers

Each folder holds answers recorded from one download client. Its README says what they show and what else was seen while recording.

## Record an answer

Put every new answer through the fixture scrubber, which writes it into the folder you name:

```
cargo run -p bowerbird-http --features testing --example scrub -- crates/bowerbird-download-clients/tests/fixtures/<client>/recorded-<version> <answer.json>...
```

## Run a live test

`tests/<client>_live.rs` runs the client against a real one and is ignored by default. Never point it at a client in use: it adds torrents marked `bowerbird-live` and `bowerbird-live-other`, and tries one wrong password. Turn DHT, PeX and LSD (LPD in Transmission) off in it, so that it talks to nobody.

```
BOWERBIRD_LIVE_<CLIENT>_URL=http://127.0.0.1:<port> \
BOWERBIRD_LIVE_<CLIENT>_USERNAME=… \
BOWERBIRD_LIVE_<CLIENT>_PASSWORD=… \
BOWERBIRD_LIVE_<CLIENT>_FOLDER=/downloads \
BOWERBIRD_LIVE_<CLIENT>_FOLDER_HERE=/path/mounted/at/downloads \
cargo test -p bowerbird-download-clients --test <client>_live -- --ignored
```

`FOLDER` is the download folder as the client sees it, `FOLDER_HERE` the same folder on this machine.
