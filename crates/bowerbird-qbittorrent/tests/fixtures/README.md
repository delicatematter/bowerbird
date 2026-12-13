# qBittorrent answers

`recorded-5.3.1/`: recorded from the real qBittorrent v5.3.1 (Web API 2.16.2) in `local/`, the image server runs, during #527's download: `torrents/info` (67 keys) and `torrents/files` for a finished single-file private torrent while it seeds (`stalledUP`, `eta` 8640000, `ratio` 0). `tracker` and `comment` are emptied and `magnet_uri` cut to its hash, since a private tracker's announce URL carries the account's passkey; every other value is as qBittorrent sent it.

`written-5.0/`: written by hand from qBittorrent 5.0.0's serializer field list (`src/webui/api/serialize/serialize_torrent.h`), not recorded. Each `torrents/info` entry has the 57 keys it emits, with values it can emit for that state: a magnet still fetching metadata has `size` 0, `total_size` -1, an empty `content_path` and `private` null. Hashes, names and the tracker are made up. Recordings of a torrent while it downloads, and of each state, replace them: #457.
