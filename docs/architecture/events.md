# Events

Everything that happens in Bowerbird is one Event in one log, and Activity, other programs and agents all read that log. Read this before you add an Event kind, a Sink, a Nudge, or anything that reads a media server. Without it, it is easy to send from memory and lose what a restart interrupts, or to log an Event no later build can read.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../diagrams/events-dark.svg">
  <img src="../diagrams/events-light.svg" alt="A change writes an Event to the log and wakes the bus. Three readers then read the log in order, each from its own cursor: a Sink tells Jellyfin or Plex and moves its cursor only once that server took it, the Live stream sends Events to the browser, and an agent pages through event_list. Progress goes past the log as a Nudge, to the browser only. A Nudge that is lost makes the browser reload its pages.">
</picture>

The log is the source; the bus only says "look again". Every reader keeps its own place in the log (a cursor), so a restart or a slow receiver loses nothing. Progress that nobody needs later is a Nudge: it goes to open pages and is never logged.

## Reading the log

### The bus lives in core
**Chose:** `EventBus` and `LoggedEvent` are in `bowerbird-core`. `bowerbird::events` holds the Sinks, the Live stream and `event_list`.
**Over:** the bus in `bowerbird::events`.
**Because:** the store and the engine publish. They would depend on `bowerbird::events`, which depends on the store: a cycle.

### Sinks read the event log, the bus only wakes them
**Chose:** each Sink keeps a cursor in `sink_cursor` and reads Events from the log in order. The bus and a 10 s poll wake it. Each Event is delivered at least once.
**Over:** sending straight from bus messages.
**Because:** Events written just before a restart still go out. The cost: one cursor write per batch read.
**Revisit if:** there are so many Events that the cursor writes show.

### The Live stream reads the log, like a Sink
**Chose:** `GET /api/v1/live`, behind sign-in, reads the log after its cursor (`after` or `Last-Event-ID`).

- Every stream starts with a `reload`, which tells the browser to read its pages again.
- A cursor more than 200 Events behind, or one the log does not hold, starts at the newest Event.
- Nudges (progress, a Job moving, a Feed read) use a second channel on the bus that may drop some. A stream that may have lost one, by a lag or a full queue, sends `reload`.
- At most 64 streams, with 32 messages queued each.

**Over:** sending bus messages straight to the browser; logging progress as Events.
**Because:** the log has an order and the bus does not quite: publishers race after their commit. Replaying a scan's worth of Events costs the browser more than reading its pages again. Progress from every poll of every Download would flood the log and every Sink, and nothing needs it later.
**Revisit if:** something must react to progress after a restart, or Nudges need an order.

### A Live stream re-checks its credential every 10 s
**Chose:** every 10 s a stream runs its Session or Token through `Auth::verify`, the check every request passes, and ends when it fails. The browser's reconnect then gets 401 and the tab goes to Sign-in.
**Over:** a check before each Event; closing a User's streams from sign-out, a new password, `user_remove` and `token_remove`.
**Because:** it is one store read per stream every 10 s. With one check for everything, a new way to end a credential cannot miss the stream. The cost: Events from the last 10 s or less still reach it.
**Revisit if:** that window matters.

### An Event that does not decode is skipped
**Chose:** a row this build cannot decode is skipped, with an error in the program's log each time. `event_list`, the Live stream and Sinks never see it. `event_list`'s `total` and offsets still count it. An Event kind this build renamed before v1 is neither read nor counted: a name without a dot is an older build's.
**Over:** failing the read; serving the row as an `unreadable` Event every reader must handle.
**Because:** one bad row once failed every `event_list` page and stopped every Sink at that row for good. Skipping limits the damage of a mistake; it does not allow one. An Event embeds whole served structs, so a required field added to `Title`, `Want`, `Part` or `Warning` breaks every older Event ([rust.md](../conventions/rust.md#stored-records)).

## Sinks

### Sinks are Config
**Chose:** a Sink is a Config item of kind `jellyfin_sink` or `plex_server`, picked up while `serve` runs. A removed Sink's cursor is forgotten. A Secret that is not set leaves the Sink `ignored` until it is.
**Over:** the `events` settings section.
**Because:** agents add and change Sinks, and that needs no restart.

### A new Sink starts at the newest Event
**Chose:** a Sink id without a cursor starts after the newest Event.
**Over:** replaying the whole log.
**Because:** adding a server should not announce the whole history. The cost: a renamed Sink skips what the old id had not sent.

### A media server hears of folders, batched, and is retried until it hears
**Chose:** the Jellyfin and Plex Sinks share one runner (`media_server.rs`).

- It collects the folders of placed, moved and deleted files for 10 s, then tells the server. It tells it at most every 10 s.
- Jellyfin gets one `POST /Library/Media/Updated` with every folder. More than 100 folders at once, as after a long outage, is one full refresh.
- Plex has no such call. The Sink reads `GET /library/sections` and asks for `/library/sections/<key>/refresh?path=<folder>` once per folder, in each section with a `Location` above it. For more than 100 folders it leaves out `path`, once per section that has one of them.
- On a failure it keeps the batch and the cursor. It tries again after 5 s, then doubles the wait up to 10 minutes.

**Over:** sending each Event as it comes, and skipping it after a few tries.
**Because:** a season pack is one Event but many files, and both servers rescan by folder. A rescan is safe to repeat. A skipped one leaves the server out of date until something else touches the folder.
**Revisit if:** a replaced file lands in another folder than the one it replaces: only the new folder is announced.

### A Plex section that never held a file is scanned whole
**Chose:** a section whose `contentChangedAt` is -1 gets a refresh without `path`.
**Over:** the folder alone, as everywhere else.
**Because:** Plex 1.43 answers 200 to a folder rescan of such a section and scans nothing, so the first film of a new library never showed. The section holds nothing, so a whole scan reads only what is new.
**Revisit if:** Plex scans the folder there too.

### Events carry absolute file paths
**Chose:** `title.placed`, `title.removed`, `season.deleted` and `title.deduplicated` list their files by absolute path, as the engine worked them out from the Media path.
**Over:** a Sink that reads media file rows and the Library's Media paths.
**Because:** an Event is a snapshot. If the Media path moved or the row was replaced since, the Sink would announce the wrong place. A receiver that sees the Library at another path maps it (`path_mappings`).

### A Sink's failure is one Event per reason
**Chose:** `sink.failed` is logged when a Sink starts to fail or its reason changes. `sink_list` shows the reason until a send works. The recovery is only a Nudge.
**Over:** an Event per failed try; log lines alone.
**Because:** a receiver that is down for a day must not flood the log and every other Sink, but a person must be able to see it without reading log files.

## Who did it

### An Event's Caller is an id, named when read
**Chose:** `by` stores the Caller's id, a Token's for an agent. `event_list` answers `callers`, each id's current name.
**Over:** storing the name in the Event; keeping a removed User's row, which changes a kept table.
**Because:** a display name changes, and the id stays true. Someone who is gone is still named, marked `removed`:

- A revoked or expired Token: from its `credential` row, kept as long as Events are ([auth.md](auth.md#one-table-of-credentials)).
- A removed User: from the `user.removed` Event, the one Event that stores a name on purpose, because no row is left.
- That User's Tokens, removed with them: from `token.added`.
- A User removed before `user.removed` existed shows by id.

### Who an Event names is who asked, not what followed
**Chose:** an Event an operation logs carries its Caller as `by`, for everything the call itself did. A Warning answered `remove` names the person on its `title.removed` too. What Bowerbird does later on its own names no one: a refresh's rename, a scan adding files, the worker's matches. So `by` is an `Option` only on the kinds Bowerbird also logs when it acts alone.
**Over:** the Caller only on a call's first Event; giving a refresh's rename the name of whoever last ran `title_refresh`.
**Because:** Activity shows one line per Event. A line a person caused, without their name, reads as if Bowerbird acted alone.

### `title.matched` and `title.refused` carry who acted
**Chose:** an optional `by` on both: a person's pick, and a person's cancel.
**Over:** reading the picker from the Job's steps when the page draws the line.
**Because:** a Job's steps are not in the Event, so Activity would need one more read per line.

### The Add dialog's match folds into the add
**Chose:** `title.identified` keeps the Caller of the `title_update` that matched it. The worker's match logs it too, for the Caller who added the Want by its ids, as it can come before that `title_update`; any other match of the worker logs nothing and sends a Nudge. Activity hides that line only when the Title's next older Event in the list is the same Caller's `title.requested`. A later match, as from the Title's page, keeps its line.
**Over:** logging that match with no `by`; matching inside `title_create`.
**Because:** the person asked for both, so the log stays true for agents, and the page shows one line for one click. Matching inside `title_create` would make the add wait for the metadata source.

### A Config change names its fields, with each value before and after
**Chose:** each `ConfigChange` lists the dotted fields an update changed (`changed`) and each one's value before and after (`values`), worked out at the save. `config.updated` does the same with `keys` and `values`. A create or delete lists none. A delete keeps the item's `name`, since nothing else has it afterwards. A Secret field has null for both values.
**Over:** the new item alone, for a reader to compare with the one before.
**Because:** a line in Activity can say what changed without a second read. A Secret is stored apart and an item holds only its name, so no Event can show its value.

## What was watched

### Watch data is one whole pass, matched by ids
**Chose:** the `watch_sync` Schedule runs every 6 hours, and at once when a server's `sync_watch_data` turns on. It replaces the `watched` table whole, and only when every call worked.

- For Jellyfin it calls `GET /Users`, then per user `GET /Items` for films and episodes, played or not, 500 a page, then `GET /Items?Ids=` for the shows those episodes belong to.
- A Title matches an item by the ids both hold, none differing.
- An episode matches by TheTVDB's id when both hold one, else by season and number.
- A pass that goes past 1,000 pages for one user stops as failed.
- A Title a player lists and nobody played has a row that says so. Automations read it; pages count it as not watched.
- Plex gives the plays of every account to the token of its owner.

**Over:** reading each Title's item on its own; merging a pass into the rows before; keeping the rows a failed pass did not reach.
**Because:** one paged read per user is a few calls for any Library. Only a whole pass removes a play someone took back in the player, and a half-read pass would read as never watched. Names collide; ids do not.
**Revisit if:** a Library's history takes minutes to read.

### Plex counts every account, from its history and each section's items
**Chose:** a Plex pass reads `GET /status/sessions/history/all`, 500 a page, then `GET /library/sections` and each film and show section's items (`type=1` or `4`, `includeGuids=1`). Then `GET /library/metadata/<ids>` reads the shows of the episodes. An item is played when its own `viewCount` says so or the history has a play of its `ratingKey` by an account other than the owner's, and the latest play wins.
**Over:** the token's account alone, where a film only a family member watches reads as never played; asking plex.tv for each account's token; the owner's plays from the history too, where one taken back stays.
**Because:** an item's `viewCount` and `lastViewedAt` are of the token's account. The history is one more paged read, and its keys are those of the items the pass reads anyway.
**Revisit if:** Plex says what the other accounts took back.
