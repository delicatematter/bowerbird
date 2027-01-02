# rTorrent

This doc records how Bowerbird works with rTorrent, and what rTorrent really answers. Read it before you change how a torrent is added, polled or removed there. What holds for every client is in [downloads.md](downloads.md#what-every-client-does-alike). The answers behind each statement were seen on 0.16.29 and 0.9.8 ([how](../../crates/bowerbird-download-clients/tests/fixtures/rtorrent/README.md)).

## Adding a torrent

### `d.custom1` marks what is Bowerbird's
**Chose:** each torrent gets `rtorrent.category` in `d.custom1`, set by the add call itself.
**Over:** a field of our own through `d.custom.set`.
**Because:** rTorrent has no categories. `d.custom1` is kept over a restart, and its web pages show it as the label. The add takes commands to run on the new torrent, so no torrent is ever there without its mark.

### The add says nothing of a file rTorrent cannot read
**Chose:** Bowerbird works out the info hash from the link, asks for its `d.custom1` first, and adds. A torrent that rTorrent does not list within 60 seconds refuses the release, [as in every client](downloads.md#one-request-per-round-for-every-running-download).
**Over:** the add's own answer; looking for the torrent right after the add.
**Because:** rTorrent answers 0 for every add: for a torrent it has, which stays as it is, and for a file it cannot read. The reason then reads that the download is gone, not that the file is unreadable.

### A torrent file larger than rTorrent takes refuses the release
**Chose:** only that release is refused, whether rTorrent says so or the web server does with a 413. The error names the setting to raise.
**Because:** no later try can pass, and an add that rTorrent fails would hold back every other. rTorrent's own limit is `network.xmlrpc.size_limit`, 512 KB by default on 0.9.8, and nginx's is 1 MB by default. The file travels as base64, a third larger.

### A torrent with only a v2 hash is never sent
**Chose:** such a link refuses the release. A hybrid goes by its v1 hash.
**Because:** rTorrent has no v2. A magnet with only a v2 hash makes 0.9.8 crash.

### The download folder must be there
**Chose:** with no folder there, only the titles of that media path wait, and the client's warning names the folder. Bowerbird makes the download's own folder in it right before the add, with the mode of the download folder, since rTorrent can run as another user.
**Over:** `execute` with `mkdir`, which rTorrent refuses on some connections.
**Because:** rTorrent makes the folder a torrent names and none above it. 0.9.8 then stops the torrent and gives no reason, so it reads as paused.

## Seeding files already there

### Loaded stopped, then checked
**Chose:** `load.raw`, then `d.check_hash`; `d.start` once `d.complete` is 1.
**Because:** a stopped torrent stays stopped through its check, and also when rTorrent restarts in it. rTorrent then counts only what it had checked, and the second check finds the rest.

## Removing a torrent

### Bowerbird deletes the files itself
**Chose:** a removal with files closes the torrent, deletes each file rTorrent names, then the folders that leaves empty, and erases the torrent last. Everything goes through the path mappings and `confined`. A file that cannot be deleted keeps the torrent, and the removal is tried again.
**Over:** `execute` with `rm -rf` on the torrent's folder, which rTorrent then runs.
**Because:** rTorrent's `d.erase` leaves every file. `execute` deletes a whole folder with whatever a person put there, needs an `rm` beside rTorrent, which small images lack, and is refused on a connection marked untrusted. Bowerbird already reads those files under the same paths, and the engine has just checked that none is in the library and that no other torrent uses one ([file-safety.md](file-safety.md)). A file placed by hard link stays: only the name in the download folder goes.
**Cost:** Bowerbird needs write access to the download folder.
**Revisit if:** rTorrent deletes files by itself.

## Reading answers

### XML-RPC, through a web server
**Chose:** calls to `rtorrent.url`, at `/RPC2` when it has no path, with the web server's user name and password. A call is sent as `text/xml` with each value's type named.
**Over:** its SCGI socket; JSON-RPC.
**Because:** rTorrent has no password of its own, so a web server stands before it. 0.9.8 knows no JSON-RPC. 0.16 answers nothing for another content type, and refuses a value with no type.
**Cost:** a torrent whose file names are not UTF-8 is not placed, and its removal leaves the files on disk.

### Details are asked for 100 torrents at a time
**Chose:** one call names at most 100 torrents.
**Over:** one call for all of them.
**Because:** a call asks for each figure of each torrent by itself, 4 KB a torrent. 260 of them pass nginx's default limit, and 140 rTorrent's own.

### Only a missing info hash reads as gone
**Chose:** in an answer for many torrents, a fault that names the info hash leaves that torrent out. Any other fault fails the whole call.
**Because:** a torrent read as gone is given up on. A command a newer rTorrent drops would do that to every download at once.

### A torrent that stopped by itself is an error
**Chose:** started, not active, not complete and with a message is `error`, with rTorrent's words. A tracker's words are in the same field as `Tracker: […]` and change no state.
**Because:** rTorrent has no state for it. A paused torrent looks the same, but for the message.

### What a tracker said comes from `t.error_message`
**Chose:** a stuck download shows the words of a tracker that failed, from that, and before 0.16 from `d.message`. The search without a tracker (DHT, type 3) counts for nothing.
**Because:** its failure stands last in `d.message` and hides the tracker's. With no DHT it fails for every torrent.

## Signing in

### A refused password is asked again
**Chose:** the user name and password go with every call.
**Over:** remembering a refused password, as for qBittorrent and Transmission.
**Because:** a plain web server locks no address out.
