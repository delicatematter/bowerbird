# Events

### The bus lives in core
**Chose:** `EventBus` and `LoggedEvent` in `bowerbird-core`; `bowerbird::events` holds the Jellyfin sink and `event_list`.
**Over:** the bus in `bowerbird::events`.
**Because:** publishers (the store's `want_add`, the engine) would depend on `bowerbird::events`, which depends on the store: a cycle. A broadcast channel is small enough for core.

### Sinks read the event log, the bus only wakes them
**Chose:** each Sink keeps a cursor in `sink_cursor` and reads Events from the log in order; the bus and a 10 s poll wake it. Delivery is at least once.
**Over:** sending straight from bus messages.
**Because:** Events written just before a restart still go out, and a restart loses nothing. Costs one cursor write per Event.
**Revisit if:** Event volume makes the per-Event write visible.

### A new Sink starts at the newest Event
**Chose:** a Sink name without a cursor starts after the newest Event.
**Over:** replaying the whole log.
**Because:** adding a Jellyfin server should not announce the whole history. Renaming a Sink therefore skips what the old name had not sent.

### Sinks are Config
**Chose:** Config kind `jellyfin_sink`, owned by `bowerbird::events`, picked up live by `serve`.
**Over:** the `events` settings section.
**Because:** agents add and change them, so they belong in Config and need no restart. A removed Sink's cursor is forgotten, so re-adding the id starts at the newest Event. A Secret resolves as the item loads, so one not set leaves the Sink `ignored` until it is.

### The Live stream reads the log, like a Sink
**Chose:** `GET /api/v1/live` behind sign-in; each stream reads the event log after its cursor (`after` or `Last-Event-ID`), the bus only wakes it. More than 200 behind, or a cursor the log does not hold, gets `reload` and starts at the newest Event. At most 64 streams, 32 queued messages each. Nudges (progress, a Job moving, a Feed read) ride a second, lossy channel on the bus; a stream that may have lost one (a lag, a full queue, a reconnect) sends `reload` instead (#2864).
**Over:** sending bus messages straight to the browser; logging progress as Events.
**Because:** the log has an order and the bus does not quite (publishers race after commit), so resuming from the log misses nothing. Replaying a scan's worth of Events costs the browser more than re-reading its pages. Progress every poll per Download would swamp the log and every Sink; nothing needs it after the fact.
**Revisit if:** something must react to progress after a restart, or Nudges need an order.

### A Live stream re-checks its credential every 10 s
**Chose:** on its 10 s tick, a stream runs its Session or Token through `Auth::verify`, the request path's check, and ends when it fails; the Hub's reconnect then gets 401 and the tab lands on Sign-in (#497).
**Over:** checking before each Event sent; closing a User's streams from sign-out, a new password, `user_remove` and `token_remove`.
**Because:** one store read per stream per tick, never per Event, and one check, so a new way to end a credential cannot miss the stream. Events logged in the up to 10 s after a credential ends still reach the stream.
**Revisit if:** that window matters, e.g. a User removed must stop seeing Events at once.

### Jellyfin hears of folders, batched, and is retried until it hears
**Chose:** a Jellyfin sink has its own runner: it collects the folders of placed and deleted files for 10 s, sends them in one `POST /Library/Media/Updated`, keeps calls 10 s apart, and on failure keeps the batch and the cursor and tries again after 5 s, doubling to 10 min.
**Over:** sending each Event as it comes and skipping it after a few tries.
**Because:** a season pack is one Event per Job but ten files; one call per folder is what Jellyfin rescans anyway. A refresh is safe to repeat and a skipped one leaves Jellyfin stale until something else touches the folder. More than 100 folders at once (after a long outage) is one full refresh instead.
**Revisit if:** a replaced file lands in another folder than the one it replaces: only the new folder is announced.

### Events carry absolute file paths
**Chose:** `release_placed` and `title_removed` list the files, absolute, as the engine resolved them from the Media path.
**Over:** the Sink reading media file rows and the Library's Media paths.
**Because:** Events are snapshots; a Media path moved or a row replaced since would announce the wrong place. A receiver that mounts the Library elsewhere maps the paths (`path_mappings`).

### An Event that does not decode is skipped
**Chose:** `event_log`'s reads skip a row this build cannot decode and log an error each time, so `event_list`, the Live stream and Sinks never see it; `event_list`'s `total` and offsets still count it. `kept_state` fails when `total` exceeds what it read.
**Over:** failing the read; serving the row as an `unreadable` Event every reader must handle.
**Because:** one bad row once failed every `event_list` page and stalled every Sink at that row for ever (#711). Every Event logged must still decode (an Event embeds whole served structs, so a required field added to `Title`, `Want`, `Part` or `Warning` breaks every older Event): skipping limits the damage of a slip, it does not permit one.

### A Sink's failure is one Event per reason
**Chose:** `sink_failing` is logged when a Sink starts failing or its reason changes; `sink_list` shows the reason until a send works, which only nudges.
**Over:** an Event per failed try, or log lines alone.
**Because:** a receiver down for a day must not flood the log and every other Sink, yet the person needs to see it without reading logs.

### An Event's Caller is an id, named when read
**Chose:** `by` stores the Caller's id (a Token's for an agent); `event_list` answers `callers`, each id's current name.
**Over:** storing the name in the Event; keeping a removed User's row, which changes a kept table.
**Because:** a display name changes and a Token is renamed by removing it; the id stays true. A revoked or expired Token keeps its name, marked `removed`, from its `credential` row, which retention keeps as long as it keeps Events ([auth.md](auth.md#one-table-of-credentials)). A removed User's row is gone, so `user_remove` logs `user_removed` with their id and name (storing a name on purpose: no row is left to name them from), and `callers` names them from it, marked `removed`; their Tokens go with them and are named from `token_added`. A User removed before `user_removed` existed shows by id.

### Who an Event names is who asked, not what followed
**Chose:** an Event an operation logs carries its Caller as `by`, including what the answer did on the way (a Warning answered `remove` names the person on its `title_removed` too). What follows on its own names no one: a refresh's rename, a scan's `profile_for_files_found_on_disk`, the worker's matches. `by` is an `Option` only where Bowerbird also acts alone: `want_added`, `want_matched`, `want_changed`, `want_rescoped`, `title_changed`, `schedule_ran`, `import_finished` (Shadow's hourly Import), `release_chosen` (a person's pick), `release_refused` (a person's cancel) and `library_scanned` (a person's scan).
**Over:** naming the Caller only on the first Event of a call, or giving a refresh's rename the name of whoever last ran `title_refresh`.
**Because:** Activity reads one line per Event, and a line the person caused without their name reads as Bowerbird acting alone.

### A save over a built-in item is a change, its delete a reset
**Chose:** `config_applied` logs a first save over a built-in Profile as `update`, and the delete of that item as `reset`; `Config::builtins` names those ids.
**Over:** `create` and `delete`, as the file alone says.
**Because:** the item existed before and exists after, so Activity read "added Profile 1080p" for an edit and "removed" for a Profile still there (#2018).

### The Add dialog's match folds into the add
**Chose:** `want_matched` keeps the Caller of `want_match`, also when the Add dialog calls it right after `want_add`; Activity drops that match only when the Want's next older Event in the list is the same Caller's `want_added`; a later match, as from the Want page, keeps its line.
**Over:** logging that match with no `by`; matching inside `want_add`.
**Because:** the person did ask for both, so the log stays true for agents, and the page reads one line for one click. Matching inside `want_add` would wait on the metadata source in the add.

### release_chosen and release_refused carry who acted
**Chose:** an optional `by` on both.
**Over:** reading the picker from the Job's steps when the page draws the line.
**Because:** a Job's steps are not in the Event, so Activity would need a read per line.

### A Config change names fields, never values
**Chose:** `ConfigChange.changed` lists the dotted fields an update changed (`access.api_key`), worked out at save, as `settings_saved` lists `keys`; a create, delete or reset lists none. It is `None` on a first save over a built-in, whose old content is not at hand.
**Over:** showing old and new values on the line.
**Because:** names fit one line, and the new item is in the Event for whoever needs values. A Secret is stored apart and an item holds only its name, so no field shows a Secret's value.

### Watch data is one whole pass, matched by ids
**Chose:** `watch_sync` (every 6 hours, and at once when `sync_watch_data` turns on) reads every Jellyfin user's played films and episodes: `GET /Users`, then per user `GET /Items?Filters=IsPlayed`, 500 a page, and `GET /Items?Ids=` for the shows those episodes belong to. It replaces the `watched` table whole, and only when every call worked. A Title matches an item by the ids both hold, none differing; an episode by TheTVDB's id when both hold one, else season and number. A pass past 200 pages for one user quits as failed.
**Over:** reading each Title's item on its own; merging a pass into the rows before; keeping rows a failed pass did not reach.
**Because:** one paged read per user is a few calls for any Library. A whole pass is the only way a play taken back in the player goes, and a half-read pass would read as never watched. Names collide; ids do not.
**Revisit if:** a Library's history takes minutes to read.

### Plex counts the token's account, read from each section's items
**Chose:** a Plex server's pass reads `GET /library/sections`, then each film and show section's items (`type=1` or `4`, `includeGuids=1`), 500 a page, keeping those with a `viewCount`, then `GET /library/metadata/<ids>` for the shows of played episodes. Played is what the token's account played.
**Over:** `GET /status/sessions/history/all`, which lists every account's plays but carries no ids, so each entry needs its item read too; asking plex.tv for each account's token.
**Because:** Plex keeps watch state per account, and an item's own `viewCount` and `lastViewedAt` are what Plex's pages show that account. One token read whole is a few calls for any Library.
**Revisit if:** a household's other accounts need their plays counted.
