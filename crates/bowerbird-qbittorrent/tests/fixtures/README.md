# qBittorrent answers

Every fixture here was recorded from the real qBittorrent v5.3.1 (Web API 2.16.2), the image `local/` pins.

`recorded-5.3.1/torrents_info_seeding.json` and `torrents_files.json`: a finished single-file private torrent while it seeds (`stalledUP`, `eta` 8640000, `ratio` 0). `tracker` and `comment` are emptied and `magnet_uri` cut to its hash, since a private tracker's announce URL carries the account's passkey; every other value is as qBittorrent sent it.

The rest, for #457, from a qBittorrent of its own with DHT, PeX and LSD off and tiny trackerless torrents of random bytes, so it talked to nobody. Nothing is edited: they hold no tracker, password or cookie.

- `torrents_info_states.json`: one torrent per state reached without a peer, in the order `torrent.rs`'s test lists them. Data in place gives `checkingResumeData`, `checkingDL` then `stalledUP`; a recheck `checkingUP` (with `progress` 0); half the pieces in the incomplete folder `stalledDL` at 0.5 with `download_path` set; no data `stalledDL` at 0; a trackerless magnet `metaDL` (`size` 0, `total_size` -1); force start `forcedDL`, `forcedUP`, `forcedMetaDL`; stop `stoppedDL`, `stoppedUP`; queueing `queuedDL`, `queuedUP`; a move to another disk `moving`; a file that is a folder `error`; a file deleted before a restart `missingFiles`. Every `eta` is 8640000 and every `ratio` 0.
- `torrents_files_folder.json`, `torrents_files_partial.json`: a two-file torrent's folder names, and the half-there torrent. A magnet without metadata answers `[]`, an unknown hash 404.
- `hybrid.torrent`, `torrents_info_hybrid.json`: a hybrid v1+v2 torrent is listed under its SHA-256 info hash cut to 20 bytes, and `torrents/info?hashes=` does not find it by its v1 hash. A v2-only torrent and a hybrid magnet (`btih` and `btmh`) are listed the same way.

Seen on 5.3.1 and read by the client as-is:

- `auth/login`: 204 with `Set-Cookie: QBT_SID_<port>=…`; a wrong password 401 `Unauthorized`; once the fail count is reached, 403 `Your IP address has been banned after too many failed authentication attempts.` to every request until the ban ends. A login sent with a live session's cookie answers 204 with no cookie. A `Host` header naming another port than the Web UI's (a remapped container port) answers 401 too.
- `torrents/add`: 200 `{"added_torrent_ids":[…],"failure_count":0,"pending_count":0,"success_count":1}` for a file or a magnet; 202 with `pending_count` 1 for a URL qBittorrent must fetch; 409 `Conflict` for a torrent it already holds, in the same category or another; 415 `Error: '<name>' is not a valid torrent file.`. Every answer has no `Content-Type`.
- The add to `torrents/info` gap: listed 0.4 to 96 ms after the add answered, over a dozen adds; once 759 ms, on a busy instance.
- `torrents/delete`: 200 and empty, with `deleteFiles` true or false.

Not reached: `downloading`, `uploading`, a negative `eta` and a `ratio` of -1 need a peer; `Ok.`, `Fails.` and the `paused*` states are 5.0 and 5.1 only; a 409 for a torrent qBittorrent does not then list was only ever the hybrid torrent above.

`tests/live.rs` runs the client against such a qBittorrent. It is ignored by default; with a qBittorrent whose Web UI port is the published one and whose DHT, PeX and LSD are off:

```
BOWERBIRD_LIVE_QBITTORRENT_URL=http://127.0.0.1:34860 \
BOWERBIRD_LIVE_QBITTORRENT_PASSWORD=… \
BOWERBIRD_LIVE_QBITTORRENT_SAVE_PATH=/downloads \
BOWERBIRD_LIVE_QBITTORRENT_SAVE_PATH_HERE=/path/mounted/at/downloads \
cargo test -p bowerbird-qbittorrent --test live -- --ignored
```

It adds under the categories `bowerbird-live` and `bowerbird-live-other` and tries one wrong password. Never point it at a qBittorrent in use.
