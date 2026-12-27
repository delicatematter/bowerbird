# rTorrent answers

Every file here was recorded from a real rTorrent, 0.16.29 and 0.9.8, then put through the Fixture scrubber: `cargo run -p bowerbird-http --features testing --example scrub -- crates/bowerbird-indexers/tests/fixtures/rtorrent/recorded-0.16.29 <answer.json>...`. The answers are XML-RPC, kept as the JSON they read as.

Both ran in containers on a private Docker network, with nginx in front. A small announce server on the same machine named their peers, and DHT knew none. The torrents were random bytes, and the fetching side had a speed limit.

- `torrents.json`: a two-file torrent in each state, with the commands the client asks. `magnet` is one without its file list, `checked` a file of 300 MB being hashed, `no folder` one whose download folder is missing.
- `trackers.json`: what a failing Tracker leaves. `trackers` are the figures the client asks, `errors` is `t.error_message`, which 0.9.8 does not have, and `message` is `d.message`.

Seen on both, and read by the client as-is:

- `load.raw_start` and `load.start` answer 0 for a new torrent, for one it has, for a page of HTML and for a file without pieces. The torrent is there for the next call, with what the add's commands set. One it had keeps its old values.
- A command's value in quotes is taken as it is, with `\` before `"` and `\`. Commas, brackets, `;` and `$` in it do nothing.
- A hybrid torrent is known by its v1 hash.
- A magnet writes an empty `<HASH>.meta` in the download folder. It goes once the file list is there, and stays when the magnet is erased.
- `d.erase` leaves every file.
- `d.directory` ends in the torrent's own folder when it has more than one file, and `f.path` starts below it. An rTorrent set to move what is finished answers the new folder by the time `d.complete` is 1.
- 0.9.8 says `Could not find info-hash.`, 0.16.29 `invalid parameters: info-hash not found`.
- A call larger than the web server's limit is answered with 413. One larger than rTorrent's own limit gets a fault: `XML-RPC request too large` on 0.9.8, `Content size exceeds maximum XML-RPC limit` on 0.16.29.
- Loaded with `load.raw` over files another torrent seeds, then `d.check_hash`: `d.hashing` is 3, then 0 with `d.complete` 1, or 0 where a piece is missing. It stays stopped until `d.start`. No file is renamed or written, and its date stays. A restart during the check leaves it stopped, with only the pieces checked by then in `d.completed_bytes`.

`tests/rtorrent_live.rs` runs the client against such an rTorrent. It is ignored by default:

```
BOWERBIRD_LIVE_RTORRENT_URL=http://127.0.0.1:34946 \
BOWERBIRD_LIVE_RTORRENT_USERNAME=admin \
BOWERBIRD_LIVE_RTORRENT_PASSWORD=… \
BOWERBIRD_LIVE_RTORRENT_FOLDER=/downloads \
BOWERBIRD_LIVE_RTORRENT_FOLDER_HERE=/path/mounted/at/downloads \
cargo test -p bowerbird-indexers --test rtorrent_live -- --ignored
```

It adds with the labels `bowerbird-live` and `bowerbird-live-other` and tries one wrong password. Never point it at an rTorrent in use. On 0.9.8 add `--test-threads=1`: with both tests at once it crashed in 3 of 5 runs.
