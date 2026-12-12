# qBittorrent

### Bowerbird fetches the torrent file and hashes it
**Chose:** the Indexer fetches the link (indexers.md); for a torrent file this crate computes the info hash and uploads the file to qBittorrent; for a magnet, or a URL that redirected to one (Prowlarr does this), the hash comes from `xt` and qBittorrent gets the magnet.
**Over:** passing the URL to qBittorrent and finding the new torrent afterwards by name or time.
**Because:** `torrents/add` answers `Ok.` without the hash, so finding it after is a guess that two similar Releases can break. Fetching it ourselves also means qBittorrent never needs to reach the Indexer or see its API key.
**Revisit if:** the oldest supported qBittorrent's `torrents/add` returns the hash.

### An unknown state is `queued`, with a message
**Chose:** a qBittorrent state this crate does not know maps to `queued`, with the raw state in the message.
**Over:** `failed`.
**Because:** a new state in a newer qBittorrent should make the engine wait, not give up on a working Download.
**Revisit if:** the engine starts timing out Downloads that sit in `queued`.

### Settings section until Config holds Download clients
**Chose:** one qBittorrent from the `qbittorrent` settings section.
**Over:** a Config kind for Download clients now.
**Because:** the engine needs one client to run the film flow, and a Config kind needs the engine to pick among several.
**Revisit if:** a second Download client, or a second qBittorrent, is wanted.

### `Fails.` on add is a duplicate only inside our category
**Chose:** when `torrents/add` answers `Fails.`, look the hash up; claim it only if it sits in Bowerbird's category, `conflict` if it sits elsewhere.
**Over:** claiming any torrent with that hash.
**Because:** a later remove with files would delete data the user or another tool owns.
**Revisit if:** qBittorrent 5.1+ answers add failures with JSON or a non-2xx status instead of `Fails.`; a JSON failure would pass as success here until status reports `not_found`.
