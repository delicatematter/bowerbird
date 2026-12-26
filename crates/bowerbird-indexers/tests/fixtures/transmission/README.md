# Transmission answers

Every file under `recorded-4.1.5/` was recorded from the real Transmission 4.1.5 (RPC version 19), then put through the Fixture scrubber: `cargo run -p bowerbird-http --features testing --example scrub -- crates/bowerbird-indexers/tests/fixtures/transmission/recorded-4.1.5 <answer.json>...`.

Two Transmission containers, 4.1.5 and 4.0.6, stood on a private Docker network with DHT, PeX and LPD off in both. A small announce server on the same machine named each to the other. The torrents were random bytes. The fetching side had a speed limit and an incomplete folder.

- `torrent_get_downloading.json`, `torrent_get_seeding.json`: a two-file torrent on the way and done, with the fields the client asks for and its labels. `torrent_get_files.json`: its files on the way.
- `torrent_get_missing.json`: the same torrent after its files were deleted and it was started again. `error` is 3, with `status` 0 and `leftUntilDone` 0.
- `tracker_stats_no_seeders.json`, `tracker_stats_unreachable.json`: `trackerStats` of a torrent whose announce server names no peer, and of one with nothing at the address.

Seen on both 4.1.5 and 4.0.6 (RPC version 17), and read by the client as-is:

- A call without the current `X-Transmission-Session-Id` answers 409 with it in a header. No password or a wrong one answers 401 before that.
- `torrent-add` answers `torrent-added` or `torrent-duplicate`, each with `hashString`. A torrent is listed at once. A hybrid is listed under its v1 hash. A v2-only file or magnet and an unreadable file answer `unrecognized info`. A relative `download-dir` answers `download directory path is not absolute`. A folder it may not write is accepted.
- `torrent-get` leaves an unknown hash out, and answers no torrent for an empty `ids`. `torrent-remove` of an unknown hash succeeds.
- With an incomplete folder, the files are there while `status` is 4, and in `downloadDir` from the first answer with `status` 6.
- A magnet without its file list has `metadataPercentComplete`, `leftUntilDone` and `sizeWhenDone` 0.
- 4.0.6 sends whole numbers without a fraction (`"percentDone": 1`), and says `status` 2 right after an add.

Seen on 4.1.5 and 4.0.6, for a torrent added over files another one seeds:

- Added with `paused`, then `torrent-verify`: a full match ends at `percentDone` 1 and seeds once started. No file is renamed or written, also with an incomplete folder on.
- Short of a piece it ends below 1 and stays stopped. No byte is written, but 4.1.5 renames the file to `<name>.part`, under the other torrent too, and a remove does not name it back. So Bowerbird reads the files against the torrent before the add.

`tests/transmission_live.rs` runs the client against such a Transmission. It is ignored by default:

```
BOWERBIRD_LIVE_TRANSMISSION_URL=http://127.0.0.1:34891 \
BOWERBIRD_LIVE_TRANSMISSION_USERNAME=… \
BOWERBIRD_LIVE_TRANSMISSION_PASSWORD=… \
BOWERBIRD_LIVE_TRANSMISSION_FOLDER=/downloads \
BOWERBIRD_LIVE_TRANSMISSION_FOLDER_HERE=/path/mounted/at/downloads \
cargo test -p bowerbird-indexers --test transmission_live -- --ignored
```

It adds with the labels `bowerbird-live` and `bowerbird-live-other` and tries one wrong password. Never point it at a Transmission in use.
