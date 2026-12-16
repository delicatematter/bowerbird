# qBittorrent

## Direction: a built-in client
Not built. Today the person running Bowerbird brings their own torrent client, qBittorrent. Later Bowerbird will offer a built-in client that runs inside Bowerbird, with no external program. Which client is used will be set per Tracker.

### Bowerbird fetches the torrent file and hashes it
**Chose:** the Indexer fetches the link (indexers.md); for a torrent file this crate computes the id qBittorrent will give it and uploads the file; for a magnet, or a URL that redirected to one, the id comes from `xt` and qBittorrent gets the magnet. The id is the info hash, but for a v2 or hybrid torrent its SHA-256 info hash cut to 20 bytes: qBittorrent lists it by nothing else (#457).
**Over:** passing the URL to qBittorrent and finding the new torrent afterwards by name or time.
**Because:** `torrents/add` answers `Ok.` without the hash, so finding it after is a guess that two similar Releases can break. Fetching it ourselves also means qBittorrent never needs to reach the Tracker or see its API key.
**Revisit if:** the oldest supported qBittorrent's `torrents/add` returns the hash (5.2's `added_torrent_ids` does; 5.0's does not).

### An unknown state is `queued`, with a message
**Chose:** a qBittorrent state this crate does not know maps to `queued`, with the raw state in the message.
**Over:** refusing the Release.
**Because:** a new state in a newer qBittorrent should make the engine wait, not give up on a working Download.
**Revisit if:** the engine starts timing out Downloads that sit in `queued`.

### Settings section until Config holds Download clients
**Chose:** one qBittorrent from the `qbittorrent` settings section.
**Over:** a Config kind for Download clients now.
**Because:** the engine needs one client to run the film flow, and a Config kind needs the engine to pick among several.
**Revisit if:** a second Download client, or a second qBittorrent, is wanted.

### Nothing added is a duplicate only inside our category
**Chose:** when `torrents/add` adds nothing (`Fails.`, 409, or JSON counting nothing added or pending), look the hash up: claim it if it sits in Bowerbird's category, `conflict` if it sits elsewhere, and if it is not there at all, `unavailable` marked `error`: the Release waits and is not refused (#1115).
**Over:** claiming any torrent with that hash; refusing the Release when nothing was added.
**Because:** a later remove with files would delete data the user or another tool owns. A file qBittorrent cannot read is a 415, which refuses the Release; past that, its add fails for itself, as while it is still starting, and refusing would burn through every Release.
**Revisit if:** qBittorrent answers a duplicate differently from a refusal.

### Supported: qBittorrent 5.0 to 5.3, told apart by the answer
**Chose:** each answer is read by its own shape, with no `app/version` call first:

| Call | 5.0 and 5.1 | 5.2 and later | Bowerbird |
|---|---|---|---|
| `auth/login` right | 200 `Ok.`, `SID` cookie | 204, `SID` cookie | signed in |
| `auth/login` wrong | 200 `Fails.`, no cookie | 401 | refused, not retried for 15 min |
| `auth/login` banned | 403 | 403 | refused, qBittorrent's text in the message |
| `torrents/add` | 200 `Ok.` / `Fails.` | 200 or 202 JSON with counts; 409 when nothing added | added if anything was added or pending, else the lookup above |
| `torrents/add`, unreadable file | 415 | 415 | Release refused |
| `torrents/info` `eta` | 8640000 or negative past a ratio limit | same | no estimate |
| `torrents/info` `ratio` | -1 at or above 9999 | same | 9999 |

The client waits up to 2.5 s for an added torrent to be listed: qBittorrent answers before libtorrent has it, and an early read made the Download look vanished. Past that, the engine counts a Download it has never seen listed as vanished only after a minute (#997); one listed before in the same run is vanished at once.
**Over:** branching on `app/version`.
**Because:** one call fewer, and a 5.1 or a patched build answers in one of the two shapes whatever it calls itself. Remembering a refused password keeps the engine's retries from earning a one-hour ban after five tries.
**Revisit if:** a qBittorrent release changes an answer shape again.

### The Downloads page lists the category in one call, through the engine
**Chose:** `DownloadClient::list` reads the client's category in one `torrents/info` call; the engine's `download_list` joins it to the running and seeding Jobs by Client download id. A failed call is the client's `down` state, not an error.
**Over:** a call per held Download; the page joining the client's list to `job_list`.
**Because:** one call answers whether the client is up even when it holds nothing, and only the engine knows which Job and Title hold a Download and since when it seeds. `ClientDownload` names its fields, so the client's record (tracker URL, paths) never reaches a page.
**Revisit if:** a category holds enough Downloads that one call per page read is slow.

### Many Downloads in one `torrents/info`
**Chose:** `DownloadClient::downloads` asks `torrents/info?hashes=a|b|c`, 100 hashes a request, and maps every entry; no hashes, no request, since qBittorrent reads an empty `hashes` as every torrent. `torrents/files` is read only by `files`, with one `torrents/info` for where the files sit.
**Over:** `filter=downloading`; every hash in one request; reading files with every status.
**Because:** seen against qBittorrent 5.3.1: `filter=downloading` holds `downloading`, `stalledDL` and `stoppedDL` but not `error`, so a failed Download would read as gone. qBittorrent itself read 2,001 hashes (82 KB of URL) in one request, but a reverse proxy in front of it may refuse a request line past 8 KB, nginx's default. It refreshes these figures about every 1.5 s, so a read is never staler than that.
**Revisit if:** a proxy refuses 4 KB of URL.

### `client_unavailable` comes from the worker's own calls
**Chose:** each call the worker makes to the client (add, the tick's `downloads`, `files`, `list`, remove) raises the Warning when it fails as unavailable, rewords it when its Client state or reason changes, and closes it on any answer (one marked `error` only by the round's `list`, below); with none configured it is raised at start (#776). Start never closes it: a restart is no change of state, and closing it would say the client answered before anything was asked. `download_list` reads the client and writes nothing.
**Over:** a poll of the client just for the Warning; raising it from the Downloads page's read.
**Because:** a Warning is raised by the state it describes, never by a read. The round lists the category whether or not anything downloads, so a down client raises it within a poll interval, and a saved `qbittorrent.*` setting wakes the worker to list at once (#2025). At start the first list waits out the Start tries below.
**Revisit if:** people miss a down client in the 75 seconds after a start.

### The worker waits for the client at start
**Chose:** before its first round, the worker lists the client until it answers, with the Start tries between (#1738). It records nothing; the round's own calls decide `client_unavailable`. An answer qBittorrent sent that Bowerbird cannot read is marked `down`, so it does not wait.
**Over:** letting the first round's call raise the Warning; holding the Warning back while rounds run.
**Because:** at a host's start the network, or qBittorrent itself, comes up a moment after Bowerbird. Each such start showed a Warning that the next round closed. Holding back the Warning while rounds run needs a second state for one minute of a start. The cost: the first round's searches, and a person's act, wait through up to 75 seconds of tries.
**Revisit if:** work that needs no client, such as a search, must start the moment Bowerbird does.

### A refused login is `unavailable` marked `refused`
**Chose:** a wrong password, a ban or an unset password Secret stays `ErrorKind::Unavailable`, marked with `OperationError.client_state` (`refused`, `off`); pages read the Client state, never the message (#840).
**Over:** `unauthenticated` or `forbidden` for a refused login.
**Because:** the kind decides what the engine does: `unavailable` keeps a Job waiting for the next tick, any other kind fails its Step. `unauthenticated` would also tell a browser that its own Session ended.
**Revisit if:** a second plugin needs to say more than its kind.

### `error` and `missingFiles` are the client's fault
**Chose:** qBittorrent's `error` and `missingFiles` map to the Download state `error`: the Job waits and refuses nothing. The round's `list` raises `client_unavailable` marked `error` while any Download in the category is in it, and only a `list` with none closes it; other calls that work leave it open (#1115).
**Over:** a `failed` state, which refuses the Release.
**Because:** these are libtorrent's file errors: a full disk, a save path it cannot write, files deleted under it. Another Release meets the same disk. qBittorrent does not resume such a torrent itself, so a person fixes the cause and starts it there.
**Revisit if:** qBittorrent reports `error` for a fault of the torrent itself.

### A Stuck Download's why is asked in the poll, only while it is Stuck
**Chose:** each worker poll asks `torrents/trackers` once for every Download shown Stuck at the last poll that still downloads (`DownloadClient::why_stuck`). The answer is the first failing Tracker's message, or "no seeders" when every answering one reports none; it rides on the Download's `stuck` to every page, and a failed ask keeps the last one (#2025).
**Over:** reading Trackers for every listed torrent, or from `download_list` and the Live read.
**Because:** only `torrents/trackers` holds a Tracker's error, and a healthy Download needs no why. Asking in the poll keeps the count to one call per Stuck Download per poll interval, however many pages are open. The cost: the why shows one poll after the Download reads Stuck. Each Tracker's URL carries the passkey, so only its message leaves the crate, and one quoting a URL is replaced by its status.
**Revisit if:** a peer-side cause, not a Tracker's, is what people need to see.
