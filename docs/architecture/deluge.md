# Deluge

This doc records how Bowerbird works with Deluge, and what Deluge really answers. Read it before you change how a torrent is added, polled or removed there. What holds for every download client, such as when `client_unavailable` is raised, is in [qbittorrent.md](qbittorrent.md). The answers behind each statement were seen on 2.2.0, 2.1.1 and 2.0.5 ([how](../../crates/bowerbird-indexers/tests/fixtures/deluge/README.md)).

## Adding a torrent

### The label of the Label plugin marks what is Bowerbird's
**Chose:** each torrent gets the label of `deluge.category`. The list keeps only torrents with that label, and a remove is refused for one without it. With the plugin off, nothing is added, and the client reads as down with a sentence that says to turn it on.
**Over:** `owner`, which takes only the name of an account Deluge has; the download folder as the mark; turning the plugin on ourselves.
**Because:** Deluge has no other mark a program can put on a torrent. The plugin comes with every Deluge, and is off at first. A folder can hold another program's torrents too. The plugin is the person's to turn on: it changes what they see.
**Cost:** a person turns the plugin on once.
**Revisit if:** Deluge gets labels of its own.

### The name says whose it is until the label does
**Chose:** the add gives the torrent the Release's name with ` [bowerbird]` at its end, the label in the brackets. The label follows in a second call, and a third takes the brackets off. An add that finds the torrent there with that end finishes the job.
**Over:** the add and then the label alone.
**Because:** an add takes no label. After a crash between the two calls the torrent would belong to nobody, and its Release would be refused as another program's. Deluge keeps the name over a restart.
**Revisit if:** an add takes a label.

### 2.0 is the oldest supported
**Chose:** the first call asks `daemon.get_version`. A Deluge that does not know it gets nothing else.
**Because:** 1.3 has neither that call nor the name of an add, and drops the name without a word.
**Revisit if:** many people need 1.3.

### Only an unreadable torrent refuses the Release
**Chose:** an add answered with `decoding filedump failed` or `invalid magnet info` refuses the Release. Any other error makes it wait. The words of an error that quotes a link are never shown.
**Because:** these two are about the torrent, v2-only magnets among them. Deluge quotes the whole magnet in its error, with the passkeys of its Trackers.
**Revisit if:** Deluge gives its faults codes.

### A finished torrent stays in its folder
**Chose:** the add turns `move_completed` off for the torrent.
**Because:** Deluge would move the files out of the Media path's download folder, where a Move or hardlink may not reach.

### An add waits while Deluge has no such folder
**Chose:** when the download folder exists for Bowerbird, Bowerbird asks `core.get_free_space` for it before each add. -1 means that Deluge has no such folder. Only the Titles of that Media path wait, and the client's Warning names the folder.
**Because:** Deluge takes the torrent and stays at `Downloading` 0% with the message `OK`. This is what a missing path mapping looks like. A folder missing on both sides is Deluge's to make.
**Revisit if:** Deluge reports the fault itself.

## Seeding files already there

### Held to one byte a second while it is checked
**Chose:** the add has `add_paused`. Before each `core.force_recheck` the torrent's `max_download_speed` is set to one byte a second. Once all is there, that limit goes and `core.resume_torrent` starts it.
**Over:** `add_paused` alone; every file set to be skipped.
**Because:** Deluge starts a paused torrent for its check and pauses it after. When Deluge restarts in between, the torrent goes on by itself, and with a piece missing it fetched that piece into the files. With the limit it wrote nothing. A skipped file gets a new date once it is wanted again, and a library file can be a hard link to it.
**Revisit if:** Deluge checks a torrent without starting it.

## Reading answers

### Bowerbird speaks to the web page, and connects it to its daemon
**Chose:** JSON calls to `/json` at `deluge.url`, the page a person opens. Bowerbird asks `web.connected` before each call for the daemon. When it is not connected and lists exactly one daemon, Bowerbird connects it. With none or several, the client reads as down.
**Over:** the daemon's own port, which speaks Deluge's binary protocol.
**Because:** after a restart of either, the page stays unconnected until somebody opens it, and a call for the daemon may then never be answered.

### A download is finished once Deluge seeds it
**Chose:** `Seeding` is `completed`. So are `Paused` and `Queued` with `is_finished` and all of `progress`.
**Over:** `is_finished` alone.
**Because:** a paused torrent on a recheck keeps `is_finished`, while its `progress` starts from 0.

### Only the state `Error` is the client's fault
**Chose:** `Error` maps to `error` with Deluge's message. A Tracker's words, from `tracker_status`, change no state and show once a Download is Stuck.
**Because:** `Error` is missing or broken files, and `is_finished` may still say yes. A download may go on from its other peers after a Tracker failed.

## Signing in

### A refused password is asked again
**Chose:** a sign-in for each call until it succeeds, then its cookie until Deluge forgets it.
**Over:** remembering a refused password, as for qBittorrent and Transmission.
**Because:** Deluge locks no address out.
