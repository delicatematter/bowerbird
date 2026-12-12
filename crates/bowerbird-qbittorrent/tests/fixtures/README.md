# qBittorrent answers

`written-5.0/`: written by hand from qBittorrent 5.0.0's serializer field list (`src/webui/api/serialize/serialize_torrent.h`), not recorded. Each `torrents/info` entry has the 57 keys it emits, with values it can emit for that state: a magnet still fetching metadata has `size` 0, `total_size` -1, an empty `content_path` and `private` null. Hashes, names and the tracker are made up. Recordings from a real qBittorrent replace them: #457.
