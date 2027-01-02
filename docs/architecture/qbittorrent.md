# qBittorrent

This doc records how Bowerbird works with qBittorrent, one of its four download clients, and what qBittorrent really answers. Read it before you change how a torrent is added, polled or removed, or when a client problem becomes a warning. qBittorrent's answers differ by version and often say less than they seem to. A wrong guess here loses a download, refuses good releases, or deletes files another program owns.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../diagrams/qbittorrent-add-dark.svg">
  <img src="../diagrams/qbittorrent-add-light.svg" alt="Bowerbird fetches the link, works out the torrent's id itself, and adds it to qBittorrent. An added torrent is followed by that id. When nothing was added, Bowerbird looks the id up: a torrent in its own category is claimed, one elsewhere refuses the release, and one that is not there makes the job wait. An unreadable file refuses the release. Each poll then reads the state: downloading or done moves on, a state Bowerbird does not know waits, and a file error waits for a person.">
</picture>

Bowerbird knows a torrent's id before it adds it, so it never has to search for what it added.

## Adding a torrent

### Bowerbird fetches the torrent file and works out its id
**Chose:** the tracker fetches the link ([trackers.md](trackers.md#the-tracker-fetches-its-own-link)). For a torrent file, Bowerbird works out the id qBittorrent will give it and uploads the file. For a magnet, or a URL that redirected to one, the id comes from `xt` and qBittorrent gets the magnet. The id is the info hash. For a v2 or hybrid torrent it is the SHA-256 info hash cut to 20 bytes, because qBittorrent lists it by nothing else.
**Over:** handing qBittorrent the URL and then finding the new torrent by name or time.
**Because:** `torrents/add` answers `Ok.` without the hash. Finding the torrent after that is a guess, which two similar releases can break. This way qBittorrent also never needs to reach the tracker or see its key.
**Revisit if:** the oldest supported qBittorrent returns the hash from `torrents/add`. 5.2 does, as `added_torrent_ids`; 5.0 does not.

### When nothing was added, only our category counts as ours
**Chose:** `torrents/add` adds nothing when it answers `Fails.`, 409, or JSON that counts nothing added or pending. Bowerbird then looks the hash up:

| Where it is | What happens |
|---|---|
| In Bowerbird's category | Bowerbird claims it. |
| In another category | `conflict`: the release is refused. |
| Not there | `unavailable`, marked `error`: the release waits and is not refused. |

**Over:** claiming any torrent with that hash; refusing the release whenever nothing was added.
**Because:** a later remove with files would delete data that a person or another tool owns. A file qBittorrent cannot read gets a 415, which refuses the release. Any other failed add is qBittorrent's own trouble, such as still starting, and refusing then would use up every release.
**Revisit if:** qBittorrent answers a duplicate differently from a refusal.

### An added torrent is listed a moment later
**Chose:** an add returns without looking for the torrent. A download never seen listed is gone only after 60 seconds, [as in every client](downloads.md#one-request-per-round-for-every-running-download).
**Over:** a wait inside the add.
**Because:** qBittorrent answers before libtorrent has the torrent. The engine has to wait out a longer gap either way, so one wait is enough.

## Reading answers

### qBittorrent 5.0 to 5.3 are supported, told apart by the answer
**Chose:** each answer is read by its own shape. No `app/version` call comes first.

| Call | 5.0 and 5.1 | 5.2 and later | Bowerbird |
|---|---|---|---|
| `auth/login`, right | 200 `Ok.`, `SID` cookie | 204, `SID` cookie | signed in |
| `auth/login`, wrong | 200 `Fails.`, no cookie | 401 | refused, not tried again for 15 min |
| `auth/login`, banned | 403 | 403 | refused, with qBittorrent's text in the message |
| any call, with a right API key | 403, the key is not read | 200, no cookie | signed in |
| any call, with a wrong API key | 403 | 403, or 401 from Web API 2.17 | refused, tried again at the next call |
| `/`, with an API key | 200, the Web UI's page | 404, or 401 from Web API 2.17 | asked only after a refused key: 200 is a version too old for one |
| `torrents/add` | 200 `Ok.` or `Fails.` | 200 or 202, JSON with counts; 409 when nothing was added | added if anything was added or pending, else the lookup above |
| `torrents/add`, unreadable file | 415 | 415 | Release refused |
| `torrents/info`, `eta` | 8640000, or negative past a ratio limit | same | no estimate |
| `torrents/info`, `ratio` | -1 at or above 9999 | same | 9999 |

**Over:** branching on `app/version`.
**Because:** it is one call fewer, and a patched build answers in one of the two shapes whatever it calls itself. qBittorrent bans an address for an hour after five wrong passwords, so a refused password is remembered, by a client test too, as a hash. A new password is tried at once, also while the session the old one opened still answers.
**Revisit if:** a qBittorrent release changes the shape of an answer again.

### Many downloads are read in one `torrents/info`
**Chose:** `DownloadClient::downloads` asks `torrents/info?hashes=a|b|c`, 100 hashes a request. With no hashes it sends no request, since qBittorrent reads an empty `hashes` as every torrent. Only `files` reads `torrents/files`, with one `torrents/info` for where the files are.
**Over:** `filter=downloading`; every hash in one request; reading the files with every status.
**Because:** these were seen on qBittorrent 5.3.1:

- `filter=downloading` holds `downloading`, `stalledDL` and `stoppedDL` but not `error`, so a failed download would read as gone.
- qBittorrent read 2,001 hashes (82 KB of URL) in one request. But a reverse proxy in front of it may refuse a request line past 8 KB, nginx's default.
- It updates these figures about every 1.5 s, so a read is never older than that.

**Revisit if:** a proxy refuses 4 KB of URL.

## Download states

### A state Bowerbird does not know is `queued`, with a message
**Chose:** an unknown qBittorrent state maps to `queued`, with the raw state in the message.
**Over:** refusing the release.
**Because:** a new state in a newer qBittorrent should make the engine wait, not give up on a download that works.
**Revisit if:** the engine starts to time out downloads that stay in `queued`.

### `error` and `missingFiles` are the client's fault
**Because:** these are libtorrent's file errors: a full disk, a save path it cannot write, files deleted under it. qBittorrent does not resume such a torrent, so a person fixes the cause and starts it there.
**Revisit if:** qBittorrent reports `error` for a fault of the torrent itself.

### A stuck reason comes from `torrents/trackers`
**Chose:** the first failing tracker's message, or "no seeders" when every tracker that answers reports none. A failed ask keeps the last answer. A message that quotes a URL is replaced by its status.
**Because:** no other call holds a tracker's error.

## Signing in

### An API key goes with every call and makes no session
**Chose:** with `qbittorrent.api_key` set, every request carries `Authorization: Bearer <key>`, and Bowerbird never calls `auth/login`. A user name or password beside the key is not used. A refused key is not remembered.
**Over:** the `X-API-Key` header; the password once the key is refused; refusing a save that has both.
**Because:** 5.2.0, the first version with API keys, reads only `Bearer`, and every later one does too. The key works for every endpoint but `auth/*`. Seen on 5.3.1: seven wrong keys in a row ban nobody, so a key corrected in qBittorrent works at the next call.
**Revisit if:** qBittorrent counts wrong keys toward its ban.

## Seeding files already there

### Added stopped with no download path, then checked
**Chose:** `torrents/add` with `stopped`, `paused` and `useDownloadPath=false`, then `torrents/recheck`; `torrents/start` once it says all is there, or `torrents/resume` on a 404. Web API 2.8.4 (4.4) is required.
**Over:** `skip_checking`.
**Because:** `skip_checking` trusts the files. With a download path on, qBittorrent moves files it finds incomplete there. Each version leaves out the parameter it does not know, so both words for stopped go. A recheck of a torrent not listed yet does nothing. The torrent then stays stopped at 0%, and the engine asks for the check again after a minute.
**Revisit if:** the oldest version in use is past 5.0.
