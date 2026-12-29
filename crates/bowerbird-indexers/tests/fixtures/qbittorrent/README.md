# qBittorrent answers

Every file under `recorded-5.3.1/` was recorded from the real qBittorrent v5.3.1 (Web API 2.16.2), then put through the Fixture scrubber ([how](../README.md#record-an-answer)). How the client reads each answer, on every version, is in [qbittorrent.md](../../../../../docs/architecture/qbittorrent.md).

Written by hand, not recorded: `hand-written/torrents_info_seeding.json` and `torrents_files.json`. They hold a finished single-file private torrent while it seeds (`stalledUP`, `eta` 8640000, `ratio` 0), in the shape 5.3.1 sends with `tracker` and `comment` empty. Name, hash and sizes are invented.

`hand-written/torrents_trackers_unreachable.json` is a private torrent's `torrents/trackers` while its one Tracker cannot be reached: the DHT, PeX and LSD rows qBittorrent lists first, then the Tracker `not working` (4) with libtorrent's message. URL and passkey are invented.

For finding a download by its id, from a qBittorrent of its own with DHT, PeX and LSD off and tiny trackerless torrents of random bytes, so it talked to nobody. Nothing is edited: they hold no tracker, password or cookie.

- `torrents_info_states.json`: one torrent per state reached without a peer, in the order `torrent.rs`'s test lists them. Data in place gives `checkingResumeData`, `checkingDL` then `stalledUP`; a recheck `checkingUP` (with `progress` 0); half the pieces in the incomplete folder `stalledDL` at 0.5 with `download_path` set; no data `stalledDL` at 0; a trackerless magnet `metaDL` (`size` 0, `total_size` -1); force start `forcedDL`, `forcedUP`, `forcedMetaDL`; stop `stoppedDL`, `stoppedUP`; queueing `queuedDL`, `queuedUP`; a move to another disk `moving`; a file that is a folder `error`; a file deleted before a restart `missingFiles`. Every `eta` is 8640000 and every `ratio` 0.
- `torrents_files_folder.json`, `torrents_files_partial.json`: a two-file torrent's folder names, and the half-there torrent. A magnet without metadata answers `[]`, an unknown hash 404.
- `hybrid.torrent`, `torrents_info_hybrid.json`: a hybrid v1+v2 torrent is listed under its SHA-256 info hash cut to 20 bytes, and `torrents/info?hashes=` does not find it by its v1 hash. A v2-only torrent and a hybrid magnet (`btih` and `btmh`) are listed the same way.

For a download in progress, `torrents_info_downloading.json` and `torrents_info_uploading.json`: from two qBittorrent containers on a private Docker network, DHT, PeX and LSD off in both, with a private torrent of 96 MiB of random bytes and no announce URL. One seeded it; the other fetched it under a 512 KiB/s limit, its only peer added by hand (`torrents/addPeers`). `downloading` is the fetching side 8 s after the peer was added; `uploading` the seeding side later. No tracker, so no passkey, and no session id in any answer: every value is as qBittorrent sent it. Seen there:

- `hashes=a|b` lists both torrents, and leaves out a hash qBittorrent does not hold.
- Polled every 500 ms for 20 s while downloading, `progress`, `dlspeed`, `eta`, `amount_left`, `completed` and `downloaded_session` took 12 to 14 distinct values: qBittorrent refreshes them about every 1.5 s. `num_seeds`, `num_leechs`, `upspeed`, `uploaded` and `ratio` held one value (nothing uploaded, one peer).
- `downloaded` and `uploaded` are all-time: after both containers restarted they kept their values while `downloaded_session` and `uploaded_session` went to 0. `downloaded` lags `downloaded_session` by up to a refresh.
- A save path qBittorrent may not write puts the torrent in `error` at once, with the reason only in `log/main`.

Seen on 5.3.1 and read by the client as-is:

- `auth/login`: the cookie is named `QBT_SID_<port>`. Once the fail count is reached, 403 `Your IP address has been banned after too many failed authentication attempts.` to every request until the ban ends. A login sent with a live session's cookie answers 204 with no cookie. A `Host` header naming another port than the Web UI's (a remapped container port) answers 401.
- `torrents/add`: `{"added_torrent_ids":[…],"failure_count":0,"pending_count":0,"success_count":1}` for a file or a magnet; `pending_count` 1 for a URL qBittorrent must fetch. A torrent it already holds gets a 409, in the same category or another. Every answer has no `Content-Type`.
- The add to `torrents/info` gap: listed 0.4 to 96 ms after the add answered, over a dozen adds; once 759 ms, on a busy instance.
- `torrents/delete`: 200 and empty, with `deleteFiles` true or false.

Not reached: a negative `eta` and a `ratio` of -1 need a peer to take a share past its limit; `Ok.`, `Fails.` and the `paused*` states are 5.0 and 5.1 only; a 409 for a torrent qBittorrent does not then list was only ever the hybrid torrent above.

Seen on 5.3.2, 5.0.4 and 4.6.7 (Web API 2.16, 2.11 and 2.9), for a torrent added over files another one seeds:

- Added with `stopped` or `paused`, then `torrents/recheck`: a full match ends at `progress` 1 and seeds once started. No file is renamed or written, also with an incomplete folder on.
- Short of a piece it ends below 1 and stays stopped. No byte is written, but with `.!qB` on the file is renamed to `<name>.!qB`, under the other torrent too, and a remove does not name it back. So Bowerbird reads the files against the torrent before the add.
- After a recheck 5.x says `checkingResumeData` at once. 4.6.7 still says `pausedDL` for over a second.
- `torrents/start` is 404 on 4.6.7, which has `torrents/resume`. `useDownloadPath` is there since 4.4.0 (Web API 2.8.4).

[How to run the live test](../README.md#run-a-live-test), with these differences:

- Give `SAVE_PATH` and `SAVE_PATH_HERE` instead of `FOLDER` and `FOLDER_HERE`, and an `API_KEY`. There is no `USERNAME`.
- The Web UI port must be the published one.
- It also tries a few wrong keys.
