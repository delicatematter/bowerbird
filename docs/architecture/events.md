# Events

Everything that happens in Bowerbird is one event in one log, and Activity, other programs and agents all read that log. Read this before you add an event kind, a sink, a nudge, or anything that reads a media server. Without it, it is easy to send from memory and lose what a restart interrupts, or to log an event no later build can read.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../diagrams/events-dark.svg">
  <img src="../diagrams/events-light.svg" alt="A change writes an event to the log and wakes the bus. Three readers then read the log in order, each from its own cursor: a sink tells Jellyfin or Plex and moves its cursor only once that server took it, the live stream sends events to the browser, and an agent pages through event_list. Progress goes past the log as a nudge, to the browser only. A nudge that is lost makes the browser reload its pages.">
</picture>

The log is the source; the bus only says "look again". Every reader keeps its own place in the log (a cursor), so a restart or a slow receiver loses nothing.

## Reading the log

### The store tells its listeners what it committed
**Chose:** `event_log::append`, in the transaction of the change, is all that logging an event takes. The store owns the `EventBus`. After each call it sends the events that call committed, in log order, and an event rolled back is never sent. Whoever acts on events calls `store.bus().listen`, names the events it acts on, and waits for `Listener::heard`: the sinks, the live stream, the worker that searches, and the checks that follow a save.
**Over:** each caller sending what it logged, after its commit; a reader looking at the log again on a clock.
**Because:** about 75 places each had to remember it. A caller that hung up between the commit and the sending left an event nobody heard of, so the sinks and the live stream also read the log every 10 s. The store's task outlives the caller. The cost: each store call that logged events reads them back once.

An automation is no listener. It runs inside the transaction that logs its trigger, so what it does is committed with the change or not at all.

### Sinks read the event log, the bus only wakes them
**Chose:** each sink keeps a cursor in `sink_cursor` and reads events from the log in order. The bus wakes it. Each event is delivered at least once.
**Over:** sending straight from bus messages.
**Because:** events written just before a restart still go out. The cost: one cursor write per batch read.

### The live stream reads the log, like a sink
**Chose:** `GET /api/v1/live`, behind sign-in, reads the log after its cursor (`after` or `Last-Event-ID`).

- Every stream starts with a `reload`, which tells the browser to read its pages again.
- A cursor more than 200 events behind, or one the log does not hold, starts at the newest event.
- Nudges (progress, a job moving, a feed read) use a second channel on the bus that may drop some. A stream that may have lost one, by a lag or a full queue, sends `reload`.
- At most 64 streams, with 32 messages queued each.

**Over:** sending bus messages straight to the browser; logging progress as events.
**Because:** the log still holds what was sent while the browser was away or slow. Replaying a scan's worth of events costs the browser more than reading its pages again. Progress from every poll of every download would flood the log and every sink, and nothing needs it later.
**Revisit if:** something must react to progress after a restart, or nudges need an order.

### A live stream re-checks its credential every 10 s
**Chose:** every 10 s a stream runs its session or token through `Auth::verify`, the check every request passes, and ends when it fails. The browser's reconnect then gets 401 and the tab goes to Sign-in.
**Over:** a check before each event; closing a user's streams from sign-out, a new password, `user_remove` and `token_remove`.
**Because:** it is one store read per stream every 10 s. With one check for everything, a new way to end a credential cannot miss the stream. The cost: events from the last 10 s or less still reach it.

### An event that does not decode is skipped
**Chose:** a row this build cannot decode is skipped, with an error in the program's log each time. `event_list`, the live stream and sinks never see it. `event_list`'s `total` and offsets still count it.
**Over:** failing the read; serving the row as an `unreadable` event every reader must handle.
**Because:** one bad row once failed every `event_list` page and stopped every sink at that row for good. Skipping limits the damage of a mistake; it does not allow one. An event embeds whole served structs, so a required field added to `Title`, `Want`, `Part` or `Warning` breaks every older event ([rust.md](../conventions/rust.md#stored-records)).

## Sinks

### Sinks are config
**Chose:** a sink is a config item of kind `jellyfin_sink` or `plex_server`, picked up while `serve` runs. A removed sink's cursor is forgotten. A secret that is not set leaves the sink `ignored` until it is.
**Over:** the `events` settings section.
**Because:** agents add and change sinks, and that needs no restart.

### A new sink starts at the newest event
**Chose:** a sink id without a cursor starts after the newest event.
**Over:** replaying the whole log.
**Because:** adding a server should not announce the whole history. The cost: a renamed sink skips what the old id had not sent.

### A media server hears of folders, batched, and is retried until it hears
**Chose:** the Jellyfin and Plex sinks share one runner (`media_server.rs`).

- It collects the folders of placed, moved and deleted files for 10 s, then tells the server. It tells it at most every 10 s.
- Jellyfin gets one `POST /Library/Media/Updated` with every folder. More than 100 folders at once, as after a long outage, is one full refresh.
- Plex has no such call. The sink reads `GET /library/sections` and asks for `/library/sections/<key>/refresh?path=<folder>` once per folder, in each section with a `Location` above it. For more than 100 folders it leaves out `path`, once per section that has one of them.
- On a failure it keeps the batch and the cursor. It tries again after 5 s, then doubles the wait up to 10 minutes.

**Over:** sending each event as it comes, and skipping it after a few tries.
**Because:** a season pack is one event but many files, and both servers rescan by folder. A rescan is safe to repeat. A skipped one leaves the server out of date until something else touches the folder.
**Revisit if:** a replaced file lands in another folder than the one it replaces: only the new folder is announced.

### A Plex section that never held a file is scanned whole
**Chose:** a section whose `contentChangedAt` is -1 gets a refresh without `path`.
**Over:** the folder alone, as everywhere else.
**Because:** Plex 1.43 answers 200 to a folder rescan of such a section and scans nothing, so the first film of a new library never showed. The section holds nothing, so a whole scan reads only what is new.
**Revisit if:** Plex scans the folder there too.

### Events carry absolute file paths
**Chose:** `title.placed`, `title.removed`, `season.deleted`, `title.cleaned_up`, `season.cleaned_up` and `title.deduplicated` list their files by absolute path, as the engine worked them out from the media path.
**Over:** a sink that reads media file rows and the library's media paths.
**Because:** an event is a snapshot. If the media path moved or the row was replaced since, the sink would announce the wrong place. A receiver that sees the library at another path maps it (`path_mappings`).

### A sink's failure is one event per reason
**Chose:** `sink.failed` is logged when a sink starts to fail or its reason changes. `sink_list` shows the reason until a send works. The recovery is only a nudge.
**Over:** an event per failed try; log lines alone.
**Because:** a receiver that is down for a day must not flood the log and every other sink, but a person must be able to see it without reading log files.

## Who did it

### An event's caller is an id, named when read
**Chose:** `by` stores the caller's id, a token's for an agent. `event_list` answers `callers`, each id's current name.
**Over:** storing the name in the event; keeping a removed user's row, which changes a kept table.
**Because:** a display name changes, and the id stays true. Someone who is gone is still named, marked `removed`:

- A revoked or expired token: from its `credential` row, kept as long as events are ([auth.md](auth.md#one-table-of-credentials)).
- A removed user: from the `user.removed` event, the one event that stores a name on purpose, because no row is left.
- That user's tokens, removed with them: from `token.added`.

### Who an event names is who asked, not what followed
**Chose:** an event an operation logs carries its caller as `by`, for everything the call itself did. A warning answered `remove` names the person on its `title.removed` too. What Bowerbird does later on its own names no one: a refresh's rename, a scan adding files, the worker's matches. So `by` is an `Option` only on the kinds Bowerbird also logs when it acts alone.
**Over:** the caller only on a call's first event; giving a refresh's rename the name of whoever last ran `title_refresh`.
**Because:** Activity shows one line per event. A line a person caused, without their name, reads as if Bowerbird acted alone.

### `title.matched` and `title.refused` carry who acted
**Chose:** an optional `by` on both: a person's pick, and a person's cancel.
**Over:** reading the picker from the job's steps when the page draws the line.
**Because:** a job's steps are not in the event, so Activity would need one more read per line.

### The Add dialog's match folds into the add
**Chose:** `title.identified` keeps the caller of the `title_update` that matched it. The worker's match logs it too, for the caller who added the want by its ids, as it can come before that `title_update`; any other match of the worker logs nothing and sends a nudge. Activity hides that line only when the title's next older event in the list is the same caller's `title.requested`. A later match, as from the title's page, keeps its line.
**Over:** logging that match with no `by`; matching inside `title_create`.
**Because:** the person asked for both, so the log stays true for agents, and the page shows one line for one click. Matching inside `title_create` would make the add wait for the metadata source.

### A config change names its fields, with each value before and after
**Chose:** each `ConfigChange` lists the dotted fields an update changed (`changed`) and each one's value before and after (`values`), worked out at the save. `config.updated` does the same with `keys` and `values`. A create or delete lists none. A delete keeps the item's `name`, since nothing else has it afterwards. A secret field has null for both values.
**Over:** the new item alone, for a reader to compare with the one before.
**Because:** a line in Activity can say what changed without a second read. A secret is stored apart and an item holds only its name, so no event can show its value.

## What was watched

### Watch data is one whole pass, matched by ids
**Chose:** each `watch_sync` run reads everything and replaces the `watched` table, by the rules in BEHAVIORS.md 8.44.

- For Jellyfin it calls `GET /Users`, then per user `GET /Items` for films and episodes, played or not, 500 a page, then `GET /Items?Ids=` for the shows those episodes belong to.
- An episode matches by TheTVDB's id when both hold one, else by season and number.

**Over:** reading each title's item on its own; merging a pass into the rows before; keeping the rows a failed pass did not reach.
**Because:** one paged read per user is a few calls for any library. Only a whole pass removes a play someone took back in the player, and a half-read pass would read as never watched. Names collide; ids do not.
**Revisit if:** a library's history takes minutes to read.

### Plex counts every account, from its history and each section's items
**Chose:** a Plex pass reads `GET /status/sessions/history/all`, 500 a page, then `GET /library/sections` and each film and show section's items (`type=1` or `4`, `includeGuids=1`). Then `GET /library/metadata/<ids>` reads the shows of the episodes. An item is played when its own `viewCount` says so or the history has a play of its `ratingKey` by an account other than the owner's, and the latest play wins.
**Over:** the token's account alone, where a film only a family member watches reads as never played; asking plex.tv for each account's token; the owner's plays from the history too, where one taken back stays.
**Because:** an item's `viewCount` and `lastViewedAt` are of the token's account. The history is one more paged read, and its keys are those of the items the pass reads anyway.
**Revisit if:** Plex says what the other accounts took back.
