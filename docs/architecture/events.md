# Events

### The bus lives in core
**Chose:** `EventBus` and `LoggedEvent` in `bowerbird-core`; `bowerbird-events` holds Sinks and `event_list`.
**Over:** the bus in `bowerbird-events`.
**Because:** publishers (the store's `want_add`, later the engine) would depend on `bowerbird-events`, which depends on the store: a cycle. A broadcast channel is small enough for core.

### Sinks read the event log, the bus only wakes them
**Chose:** each Sink keeps a cursor in `sink_cursor` and sends Events from the log in order; the bus and a 10 s poll wake it. Delivery is at least once; receivers dedupe on the Event `id`.
**Over:** sending straight from bus messages.
**Because:** Events written just before a restart still go out, and a restart loses nothing. Costs one cursor write per Event.
**Revisit if:** Event volume makes the per-Event write visible.

### A failing Event is skipped, not retried forever
**Chose:** up to 6 tries with doubling backoff, at once on a 4xx other than 408/429; then log an error and move on.
**Over:** holding the cursor until the receiver accepts.
**Because:** one bad Event would stall every later one for that Sink. The log keeps it, so `event_list` can still find it.

### A new Sink starts at the newest Event
**Chose:** a Sink name without a cursor starts after the newest Event.
**Over:** replaying the whole log.
**Because:** adding a webhook should not flood it with history. Renaming a Sink therefore skips what the old name had not sent.

### Sinks are Config
**Chose:** Config kinds `webhook_sink` and `jellyfin_sink`, owned by `bowerbird-events`, picked up live by `serve`.
**Over:** the `events` settings section.
**Because:** agents add and change them, so they belong in Config and need no restart. A removed Sink's cursor is forgotten, so re-adding the id starts at the newest Event. A Secret resolves as the item loads, so one not set leaves the Sink `ignored` until it is.

### The Live stream reads the log, like a Sink
**Chose:** `GET /api/v1/live` behind sign-in; each stream reads the event log after its cursor (`after` or `Last-Event-ID`), the bus only wakes it. More than 200 behind, or a cursor the log does not hold, gets `reload` and starts at the newest Event. At most 64 streams, 32 queued messages each. Nudges (progress, a Job moving, a Feed read) ride a second, lossy channel on the bus.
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
**Over:** the webhook runner, which sends each Event and skips it after its tries.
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

### Webhook sink headers are Secrets only
**Chose:** every `headers` value names a Secret, read at each send; an unset Secret fails that send naming the Secret; a value that is not a valid header value fails it naming the header.
**Over:** plain values, with Secrets allowed.
**Because:** headers are where keys go, and a plain `Authorization` value cannot be told from a harmless one, so it would be shown back in plans and lists.

### An Event's Caller is an id, named when read
**Chose:** `by` stores the Caller's id (a Token's for an agent); `event_list` answers `callers`, each id's current name.
**Over:** storing the name in the Event; keeping a removed User's row, which changes a kept table.
**Because:** a display name changes and a Token is renamed by removing it; the id stays true. A revoked or expired Token keeps its name, marked `removed`, from its `credential` row, which retention keeps as long as it keeps Events ([auth.md](auth.md#one-table-of-credentials)). A removed User's row is gone, so `user_remove` logs `user_removed` with their id and name (storing a name on purpose: no row is left to name them from), and `callers` names them from it, marked `removed`; their Tokens go with them and are named from `token_added`. A User removed before `user_removed` existed shows by id.
**Revisit if:** a Sink receiver needs names, which it would have to resolve itself.

### Who an Event names is who asked, not what followed
**Chose:** an Event an operation logs carries its Caller as `by`, including what the answer did on the way (a Warning answered `remove` names the person on its `title_removed` too). What follows on its own names no one: a followed show's new-episode Want, a scan's `adopted_profile`, the worker's matches. `by` is an `Option` only where Bowerbird also acts alone: `want_added`, `want_matched`, `want_changed`, `title_changed` and `schedule_ran`.
**Over:** naming the Caller only on the first Event of a call, or giving a follow Want the name of whoever last ran `title_refresh`.
**Because:** Activity reads one line per Event, and a line the person caused without their name reads as Bowerbird acting alone; a follow is Bowerbird keeping a promise, whoever happened to refresh.
