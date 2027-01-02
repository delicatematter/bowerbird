# Transmission

This doc records how Bowerbird works with Transmission, and what Transmission really answers. Read it before you change how a torrent is added, polled or removed there. What holds for every client is in [downloads.md](downloads.md#what-every-client-does-alike). The answers behind each statement were recorded from 4.1.5 and 4.0.6 ([how](../../crates/bowerbird-download-clients/tests/fixtures/transmission/README.md)).

## Adding a torrent

### A label marks what is Bowerbird's, and 4.0 is the oldest supported
**Chose:** `torrent-add` carries the label of `transmission.category` and the folder. The first call reads `rpc-version`. Below 17, which is 4.0, nothing else is sent.
**Over:** a label set by a second call after the add.
**Because:** `torrent-add` takes labels since 4.0, so a torrent never exists without its mark. An older version drops the label and says nothing.
**Cost:** Transmission filters by no label. The list asks for the labels of every torrent, then for ours in full.
**Revisit if:** many people need 3.x.

### The id is the one Transmission answers
**Chose:** the `hashString` of `torrent-added` or `torrent-duplicate`.
**Over:** working it out before the add, as for qBittorrent.
**Because:** the answer names it. A hybrid torrent is listed by its v1 hash here and by its v2 hash in qBittorrent. Bowerbird still checks before the add that a file is a torrent and a magnet has a hash, since Transmission reads any other `filename` as a URL or a file of its own.

### Only an unreadable torrent refuses the release
**Chose:** `unrecognized info` and `invalid or corrupt torrent file` refuse the release.
**Because:** Transmission answers 200 with a sentence for every fault. These two are about the torrent, v2-only ones among them.
**Revisit if:** Transmission adds v2-only torrents, or gives its faults codes.

## Reading answers

### The older of its two protocols is spoken
**Chose:** `method` and `arguments`, with the names 4.0 uses.
**Over:** JSON-RPC 2.0, which 4.1 adds.
**Because:** 4.0 and 4.1 both answer it alike.
**Revisit if:** a version drops it.

### A download is finished once Transmission seeds it
**Chose:** `status` 5 or 6, or 0 with its file list there and nothing left, is `completed`. Status 4 with nothing left still reads `downloading`.
**Over:** `leftUntilDone` alone; `percentDone`.
**Because:** Transmission moves files out of its incomplete folder just before it leaves status 4, so they are in place from then on. A magnet without its file list has nothing left either.

### Only a local error is the client's fault
**Chose:** `error` 3 maps to `error`, whatever `status` says. Errors 1 and 2 change no state.
**Because:** 3 is a full disk or missing files, and Transmission then says stopped with nothing left. 1 and 2 are a tracker's words. A stuck reason comes from `trackerStats`.

## Seeding files already there

### Added paused, then verified
**Chose:** `torrent-add` with `paused`, then `torrent-verify`; `torrent-start` once nothing is left.
**Because:** the add looks at the files, but does not check every piece. A start before the check would download into the files.

## Signing in

### A password is sent with every call, and a refused one is remembered
**Chose:** the user name and password go with each call, when either is set. A 409 carries the session id to send the call again with. A 401 is remembered for 15 minutes for that password. A 403 or 421 is not remembered.
**Because:** Transmission can lock an address out after many wrong passwords. 403 and 421 mean that its lists of allowed addresses and hosts leave Bowerbird out, or that it locked the address out. A person fixes that in Transmission, and the next call must see it.

### The address may be the page a person opens
**Chose:** `transmission.url` with or without `/transmission/web/`. Bowerbird calls `rpc` beside `web`.
**Because:** a person copies the address from the browser.
