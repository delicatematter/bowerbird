# qBittorrent

This doc records how Bowerbird works with qBittorrent, one of its four download clients, and what qBittorrent really answers. Read it before you change how a torrent is added, polled or removed, or when a client problem becomes a Warning. qBittorrent's answers differ by version and often say less than they seem to. A wrong guess here loses a Download, refuses good Releases, or deletes files another program owns.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../diagrams/qbittorrent-add-dark.svg">
  <img src="../diagrams/qbittorrent-add-light.svg" alt="Bowerbird fetches the link, works out the torrent's id itself, and adds it to qBittorrent. An added torrent is followed by that id. When nothing was added, Bowerbird looks the id up: a torrent in its own category is claimed, one elsewhere refuses the Release, and one that is not there makes the Job wait. An unreadable file refuses the Release. Each poll then reads the state: downloading or done moves on, a state Bowerbird does not know waits, and a file error waits for a person.">
</picture>

Bowerbird knows a torrent's id before it adds it, so it never has to search for what it added. The rule for every failure is who can fix it. When the fault is the Release's, the Release is refused and the next one is tried. When the fault is the client's, the Job waits and a person sees one Warning, `client_unavailable`.

## Adding a torrent

### Bowerbird fetches the torrent file and works out its id
**Chose:** the Indexer fetches the link ([trackers.md](trackers.md#the-indexer-fetches-its-own-link)). For a torrent file, Bowerbird works out the id qBittorrent will give it and uploads the file. For a magnet, or a URL that redirected to one, the id comes from `xt` and qBittorrent gets the magnet. The id is the info hash. For a v2 or hybrid torrent it is the SHA-256 info hash cut to 20 bytes, because qBittorrent lists it by nothing else.
**Over:** handing qBittorrent the URL and then finding the new torrent by name or time.
**Because:** `torrents/add` answers `Ok.` without the hash. Finding the torrent after that is a guess, which two similar Releases can break. This way qBittorrent also never needs to reach the Tracker or see its key.
**Revisit if:** the oldest supported qBittorrent returns the hash from `torrents/add`. 5.2 does, as `added_torrent_ids`; 5.0 does not.

### When nothing was added, only our category counts as ours
**Chose:** `torrents/add` adds nothing when it answers `Fails.`, 409, or JSON that counts nothing added or pending. Bowerbird then looks the hash up:

| Where it is | What happens |
|---|---|
| In Bowerbird's category | Bowerbird claims it. |
| In another category | `conflict`: the Release is refused. |
| Not there | `unavailable`, marked `error`: the Release waits and is not refused. |

**Over:** claiming any torrent with that hash; refusing the Release whenever nothing was added.
**Because:** a later remove with files would delete data that a person or another tool owns. A file qBittorrent cannot read gets a 415, which refuses the Release. Any other failed add is qBittorrent's own trouble, such as still starting, and refusing then would use up every Release.
**Revisit if:** qBittorrent answers a duplicate differently from a refusal.

### Bowerbird waits for an added torrent to be listed
**Chose:** after an add, the client waits up to 2.5 s for the torrent to be listed. Past that, a Download never seen listed counts as vanished only after a minute. One listed before in the same run is vanished at once.
**Over:** trusting the first read after an add.
**Because:** qBittorrent answers before libtorrent has the torrent, so an early read made a good Download look vanished.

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
**Because:** it is one call fewer, and a patched build answers in one of the two shapes whatever it calls itself. qBittorrent bans an address for an hour after five wrong passwords, so a refused password is remembered, by a Client test too, as a hash. A new password is tried at once, also while the session the old one opened still answers.
**Revisit if:** a qBittorrent release changes the shape of an answer again.

### Many Downloads are read in one `torrents/info`
**Chose:** `DownloadClient::downloads` asks `torrents/info?hashes=a|b|c`, 100 hashes a request. With no hashes it sends no request, since qBittorrent reads an empty `hashes` as every torrent. Only `files` reads `torrents/files`, with one `torrents/info` for where the files are.
**Over:** `filter=downloading`; every hash in one request; reading the files with every status.
**Because:** these were seen on qBittorrent 5.3.1:

- `filter=downloading` holds `downloading`, `stalledDL` and `stoppedDL` but not `error`, so a failed Download would read as gone.
- qBittorrent read 2,001 hashes (82 KB of URL) in one request. But a reverse proxy in front of it may refuse a request line past 8 KB, nginx's default.
- It updates these figures about every 1.5 s, so a read is never older than that.

**Revisit if:** a proxy refuses 4 KB of URL.

### The Downloads page reads the category in one call, through the engine
**Chose:** `DownloadClient::list` reads the client's category in one `torrents/info` call. The engine's `download_list` joins it to the running and seeding Jobs by Client download id. A failed call shows as the client's `down` state, not as an error.
**Over:** a call per held Download; the page joining the client's list to `job_list`.
**Because:** one call says if the client is up, even when it holds nothing. Only the engine knows which Job and Title hold a Download, and since when it seeds. `ClientDownload` names its fields, so the client's own record, with its tracker URL and paths, never reaches a page.
**Revisit if:** a category holds so many Downloads that one call per page read is slow.

## Download states

### A state Bowerbird does not know is `queued`, with a message
**Chose:** an unknown qBittorrent state maps to `queued`, with the raw state in the message.
**Over:** refusing the Release.
**Because:** a new state in a newer qBittorrent should make the engine wait, not give up on a Download that works.
**Revisit if:** the engine starts to time out Downloads that stay in `queued`.

### `error` and `missingFiles` are the client's fault
**Chose:** both map to the Download state `error`. The Job waits and refuses nothing. The round's `list` raises `client_unavailable`, marked `error`, while any Download in the category is in that state. Only a `list` with none closes it; other calls that work leave it open.
**Over:** a `failed` state, which refuses the Release.
**Because:** these are libtorrent's file errors: a full disk, a save path it cannot write, files deleted under it. Another Release would meet the same disk. qBittorrent does not resume such a torrent, so a person fixes the cause and starts it there.
**Revisit if:** qBittorrent reports `error` for a fault of the torrent itself.

### Why a Download is Stuck is asked in the poll
**Chose:** each worker poll asks `torrents/trackers` once for every Download that the last poll showed Stuck and that still downloads (`DownloadClient::why_stuck`). The answer is the first failing Tracker's message, or "no seeders" when every Tracker that answers reports none. Every page reads it from the Download's `stuck`. A failed ask keeps the last answer.
**Over:** reading the trackers of every listed torrent; asking from `download_list` or the Live read.
**Because:** only `torrents/trackers` holds a Tracker's error, and a healthy Download needs no reason. Asking in the poll keeps it to one call per Stuck Download per poll, however many pages are open. The cost: the reason shows one poll late. A Tracker's URL carries the passkey, so only its message is passed on. A message that quotes a URL is replaced by its status.
**Revisit if:** people need to see a cause on the peers' side, not a Tracker's.

## When the client is down

### `client_unavailable` comes from the worker's own calls
**Chose:** the worker's calls to the client (add, `downloads`, `files`, `list`, remove) decide this Warning:

- A call that fails as unavailable raises it. A new Client state or reason rewords it.
- Any answer closes it. One marked `error` is closed only by the round's `list`, as above.
- With no client configured, it is raised at start.
- A start never closes it. A restart changes nothing, and closing it would say the client answered before anything was asked.
- `download_list` reads the client and writes nothing.

**Over:** a poll only for the Warning; raising it when the Downloads page reads.
**Because:** a Warning is raised by the state it describes, never by a read. The round lists the category even when nothing downloads, so a client that is down raises it within one poll. A saved `qbittorrent.*` setting makes the worker list at once.
**Revisit if:** people miss a client that is down in the 75 seconds after a start.

### The worker waits for the client at start
**Chose:** before its first round, the worker lists the client until it answers, with the Start tries between: 5, 10, 20 and 40 seconds. It records nothing; the round's own calls decide the Warning. An answer that Bowerbird cannot read is marked `down`, so it does not wait.
**Over:** letting the first round raise the Warning; holding the Warning back while rounds run.
**Because:** when a host starts, the network or qBittorrent comes up a moment after Bowerbird. Each such start showed a Warning that the next round closed. Holding it back during rounds would need a second state, for one minute of a start. The cost: the first round's searches, and anything a person asks for, may wait up to 75 seconds.
**Revisit if:** work that needs no client, such as a search, must start the moment Bowerbird does.

### An API key goes with every call and makes no session
**Chose:** with `qbittorrent.api_key` set, every request carries `Authorization: Bearer <key>`, and Bowerbird never calls `auth/login`. A user name or password beside the key is not used. A refused key is not remembered.
**Over:** the `X-API-Key` header; the password once the key is refused; refusing a save that has both.
**Because:** 5.2.0, the first version with API keys, reads only `Bearer`, and every later one does too. The key works for every endpoint but `auth/*`. Seen on 5.3.1: seven wrong keys in a row ban nobody, so a key corrected in qBittorrent works at the next call.
**Revisit if:** qBittorrent counts wrong keys toward its ban.

### A refused login is `unavailable`, marked `refused`
**Chose:** a wrong password or API key, or a ban, is `ErrorKind::Unavailable` with `OperationError.client_state` set to `refused`. A password or key Secret that is not set is the same, marked `off`. Pages read the Client state, never the message.
**Over:** `unauthenticated` or `forbidden`.
**Because:** the kind decides what the engine does. `unavailable` keeps a Job waiting; other kinds fail its Step. `unauthenticated` would also tell a browser that its own Session ended.
**Revisit if:** a second plugin needs to say more than its kind.

## Seeding files already there

### Added stopped with no download path, then checked
**Chose:** `torrents/add` with `stopped`, `paused` and `useDownloadPath=false`, then `torrents/recheck`; `torrents/start` once it says all is there, or `torrents/resume` on a 404. Web API 2.8.4 (4.4) is required.
**Over:** `skip_checking`.
**Because:** `skip_checking` trusts the files. With a download path on, qBittorrent moves files it finds incomplete there. Each version leaves out the parameter it does not know, so both words for stopped go.
**Revisit if:** the oldest version in use is past 5.0.

## Settings

### One client at a time, each program in a settings section
**Chose:** `downloads.client` names the program. `qbittorrent`, [`transmission`](transmission.md), [`deluge`](deluge.md) and [`rtorrent`](rtorrent.md) are a settings section each, and only the chosen one's is used. Every other part of Bowerbird sees a `DownloadClient` and never asks which.
**Over:** a Config kind for Download clients.
**Because:** the engine needs only one client. A Config kind would need the engine to pick among several. A section each keeps every saved key as it was, and the other client's address and Secret are still there when a person goes back.
**Revisit if:** two clients at once are wanted.

### A Media path names its own download folder
**Chose:** a `download_folder` on the Media path, as Bowerbird sees it. The path mappings turn it into the torrent's save path when it is added. A folder none gives qBittorrent holds the Download back, and refuses no Release. The Media path is chosen before the add as it is at placement, by [`media_path_choice::choose`](../../crates/bowerbird-library/src/media_path_choice.rs). It is required: qBittorrent's own default folder can change or lie inside the Library without a save here. Without one, as an older build may have saved it, a Download waits as it does for a folder with no mapping. Setup fills it in from the folder of Radarr's or Sonarr's category, read once over the connection.
**Over:** a category or a save path per Kind.
**Because:** files share space only within one filesystem, and each Media path can be on its own. Two Media paths for films can be on two disks. One category stays the one mark of what is Bowerbird's.
**Revisit if:** Titles often change Media path between the add and the placement: the file is then a full copy again.
