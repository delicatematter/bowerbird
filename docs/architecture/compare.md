# Compare

Shadow's comparison with the Sonarr and Radarr it runs beside ([#1234](https://github.com/delicatematter/bowerbird/issues/1234)). Crate `bowerbird-compare`. The engine never calls it.

### The poller is the crate's own loop, not a Schedule
**Chose:** `Poller` runs only in Shadow, started from `main.rs`. It reads history every 15 minutes and runs the Import every hour.
**Over:** a sixth Schedule.
**Because:** Schedules are a fixed list shown in both modes. One that only Shadow runs would need a mode check in Schedules (invariant 7). The cost: no "run now".
**Revisit if:** people want to read their history on demand.

### History is read by time, not by page
**Chose:** each poll asks `/api/v3/history/since` from a minute before the newest record kept (the first time, from when reading began). Each record is kept once by source and id, and `compare_read` moves in the same transaction.
**Over:** the paged `/api/v3/history`, resumed by page number.
**Because:** a restart or a new build must neither read a record twice nor skip one. Pages are offsets: deleting a series deletes its history and shifts every later page. A time is a key, and the minute's overlap covers a record written late in the same second. A quarter hour of history is a small answer.
**Revisit if:** a poller is down long enough that one answer gets large (it is read whole, up to 256 MiB).

### What is kept of a history record
**Chose:** `grabbed`, `downloadFolderImported` (`imported`), `downloadFailed` (`failed`) and a file deleted for `Upgrade` (`deleted`). Each keeps the ids that join it, the release name, Quality, indexer name, `guid`, `downloadUrl`, info URL and download id. Links are kept with their secret parameters redacted. Renames, ignored downloads, folder imports and other deletes are left out.
**Because:** Missed must say whether Bowerbird saw their Release (#1234). That match uses the site's own id where they give one, else the name. A Prowlarr or tracker link carries a key or passkey, which the store must not hold.

### A row is joined by ids both sides hold
**Chose:** a film joins by TMDB id; an episode by its show's TVDB id with season and episode number. Consecutive episodes whose two sides name the same Releases fold into one row.
**Over:** joining by name; one row per episode.
**Because:** names differ between their metadata and ours, and these ids are in both stores. Folding makes a season pack one row instead of ten.
**Revisit if:** a show Bowerbird follows by another id than TVDB.

### Why a grab was missed, from what Bowerbird stores
**Chose:** `compare_list` looks up their grabbed Release by name, case aside, in the Part's Refusals and in its Jobs' `rule chain` steps. A match reads Refused, Ruled out or Choosing. No match reads Not seen.
**Over:** also looking it up in `release_seen`; asking `release_explain` now, as #1234 first had it.
**Because:** `release_explain` judges with today's Rules, and the stored step says why it lost when it was judged. The `release_seen` ids hash our Tracker id and the site's torrent id, and their history gives neither. A Feed's rejected Releases are kept since #1297, and [#1383](https://github.com/delicatematter/bowerbird/issues/1383) reads them; until it lands, such a Release reads Not seen.
**Revisit if:** #1383 lands.

### A pick just before the window still counts
**Chose:** `compare_list` reads both sides from a day before `since`. A row needs a pick inside the window.
**Over:** reading only the window.
**Because:** a Bowerbird pick at 23:50 and a grab at 00:10 would read Missed in a window that starts at midnight.
**Revisit if:** the two sides often pick more than a day apart.
