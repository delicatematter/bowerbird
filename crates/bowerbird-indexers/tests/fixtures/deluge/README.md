# Deluge answers

Every file under `recorded-2.2.0/` was recorded from the real Deluge 2.2.0 (libtorrent 2.0.13), then put through the Fixture scrubber: `cargo run -p bowerbird-http --features testing --example scrub -- crates/bowerbird-indexers/tests/fixtures/deluge/recorded-2.2.0 <answer.json>...`.

Deluge containers of 2.2.0, 2.1.1 and 2.0.5 stood on a private Docker network with DHT, PeX and LSD off in each. A small announce server on the same machine named each to the others. The torrents were random bytes, and the fetching side had a speed limit.

- `torrents_downloading.json`, `torrents_seeding.json`: a two-file torrent on the way and done, with the fields the client asks for.
- `torrents_error.json`: the same torrent after its files were deleted and the daemon was restarted. `is_finished` and `progress` still say finished.
- `torrents_magnet.json`: a magnet without its file list. Its name was set empty just before, and stayed.
- `add_held.json`: an add of a torrent it has. `add_unreadable_file.json`, `add_unreadable_magnet.json`: a file without pieces, and a v2-only magnet. The answer quotes the whole magnet.
- `tracker_no_seeders.json`, `tracker_refused.json`, `tracker_unreachable.json`: what the announce server's answers read as.
- `not_signed_in.json`, `unknown_method.json`: a call without a session, and one for a plugin that is off.

Seen on 2.2.0, 2.1.1 and 2.0.5, and read by the client as-is:

- The web page answers every call with 200. `auth.login` answers `false` for a wrong password, each time, and refuses no address after many.
- After its own start or its daemon's restart, the web page is connected to no daemon until a person or `web.connect` connects it. Then a call for the daemon answers `Unknown method`, or never, so the client asks `web.connected` before each.
- `web.connect` answers `null` both for an id it does not know and for a daemon that does not answer.
- A daemon that restarted with 300 torrents listed all of them, with their labels, from its first answer on.
- The Label plugin comes with Deluge and is off at first. Then no torrent has a `label`, and a filter on `label` leaves none. `core.get_enabled_plugins` says which it is: a plugin turned off goes on answering `label.get_labels` until the daemon restarts. Turned on, it answers within two seconds and needs no restart.
- An add takes no label, and drops an option it does not know. Of what it takes, it keeps `name` over a restart, answers it as the torrent's name, and goes back to the torrent's own when it is set empty. A magnet without its file list has none of its own, and keeps the one it was added with.
- `core.get_torrents_status` leaves an unknown id out, and answers no torrent for an empty list of ids. `core.remove_torrent` of an unknown id is an error.
- Files have their final names and folder from the first byte. When `state` first read `Seeding`, every byte was there.
- A paused torrent on a recheck reads `Paused` with `is_finished` true, and its `progress` starts from 0.
- A folder it may not write puts no torrent in `Error`: the torrent stays `Downloading` and gets no further.

Seen on 2.2.0 and 2.1.1, for a torrent added over files another one seeds:

- Added with `add_paused`, then `core.force_recheck`: it reads `Checking` and not paused, then `Paused` with `progress` 100 or below. No file is renamed or written, and its date stays.
- Restarted during the check, Deluge (seen on 2.2.0) checks again and then seeds or downloads, no longer paused. A peer gave it the missing piece, and it wrote that into the file. With `max_download_speed` at 1/1024 (KiB a second) it wrote nothing in 45 seconds. 0 is no limit.
- With each `file_priorities` at 0 it fetches nothing either, but once they are 4 again each file has a new date.

`tests/deluge_live.rs` runs the client against such a Deluge with its Label plugin on. It is ignored by default:

```
BOWERBIRD_LIVE_DELUGE_URL=http://127.0.0.1:34941 \
BOWERBIRD_LIVE_DELUGE_PASSWORD=… \
BOWERBIRD_LIVE_DELUGE_FOLDER=/downloads \
BOWERBIRD_LIVE_DELUGE_FOLDER_HERE=/path/mounted/at/downloads \
cargo test -p bowerbird-indexers --test deluge_live -- --ignored
```

It adds with the labels `bowerbird-live` and `bowerbird-live-other` and tries one wrong password. Never point it at a Deluge in use.
