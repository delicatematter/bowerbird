# Events

### The bus lives in core
**Chose:** `EventBus` and `LoggedEvent` in `bowerbird-core`; `bowerbird-events` holds Sinks, Webhooks and `event_list`.
**Over:** the bus in `bowerbird-events`.
**Because:** publishers (the store's `want_add`, later the engine) would depend on `bowerbird-events`, which depends on the store: a cycle. A broadcast channel is small enough for core.

### Sinks read the event log, the bus only wakes them
**Chose:** each Sink keeps a cursor in `sink_cursor` and sends Events from the log in order; the bus and a 10 s poll wake it. Delivery is at least once; receivers dedupe on the Event `id`.
**Over:** sending straight from bus messages.
**Because:** Events written just before a restart still go out, and a restart loses nothing. Costs one cursor write per Event.
**Revisit if:** Event volume makes the per-Event write visible.

### A failing Event is skipped, not retried forever
**Chose:** up to `attempts` tries with doubling backoff, at once on a 4xx other than 408/429; then log an error and move on.
**Over:** holding the cursor until the receiver accepts.
**Because:** one bad Event would stall every later one for that Sink. The log keeps it, so `event_list` can still find it.

### A new Sink starts at the newest Event
**Chose:** a Sink name without a cursor starts after the newest Event.
**Over:** replaying the whole log.
**Because:** adding a webhook should not flood it with history. Renaming a Sink therefore skips what the old name had not sent.

### Webhooks and webhook sinks are Config
**Chose:** Config kinds `webhook`, `webhook_sink` and `jellyfin_sink`, owned by `bowerbird-events`, picked up live by `serve`.
**Over:** the `events` settings section.
**Because:** agents add and change them, so they belong with plan and apply and need no restart. A removed Sink's cursor is forgotten, so re-adding the id starts at the newest Event. A Secret resolves as the item loads, so an unset variable is a plan error on `secret`. Validation cannot see the registry, so a Webhook naming an unknown Operation loads and its requests answer `not_found`.
**Revisit if:** agents keep applying Webhooks with a mistyped `operation`.

### Inbound Webhooks accept a bearer secret or a signature
**Chose:** `Authorization: Bearer <secret>` or `X-Bowerbird-Signature` (HMAC-SHA256 of the body, the same scheme the webhook sink sends), mounted outside the server's auth layer.
**Over:** signature only.
**Because:** qBittorrent's "run on completion" is a `curl` line, where a bearer token is easy and an HMAC is not. Unknown name and wrong secret answer the same 401. Neither carries a timestamp or nonce, so a captured request can be replayed; fine on a home network.
**Revisit if:** Webhooks face the internet.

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
**Chose:** a Jellyfin sink has its own runner: it collects the folders of placed and deleted files for `batch_seconds`, sends them in one `POST /Library/Media/Updated`, keeps calls `batch_seconds` apart, and on failure keeps the batch and the cursor and tries again after 5 s, doubling to 10 min.
**Over:** the webhook runner, which sends each Event and skips it after its tries.
**Because:** a season pack is one Event per Job but ten files; one call per folder is what Jellyfin rescans anyway. A refresh is safe to repeat and a skipped one leaves Jellyfin stale until something else touches the folder. More than 100 folders at once (after a long outage) is one full refresh instead.
**Revisit if:** a replaced file lands in another folder than the one it replaces: only the new folder is announced.

### A full refresh past 100 folders or when the folder call is refused
**Chose:** a 4xx on `/Library/Media/Updated` that is not about the key or load falls back to `POST /Library/Refresh`, and `sink_list` shows the refused status as `fallback` (`too_many_folders` past 100).
**Over:** always a full refresh, or failing.
**Because:** a full refresh rescans every library, slow on a large one, so it is the last resort; but Jellyfin answering at all means it can still be told. A wrong key would be refused by both, so it is a failure.

### Events carry absolute file paths
**Chose:** `release_placed` and `title_removed` list the files, absolute, as the engine resolved them from the Root.
**Over:** the Sink reading media file rows and the Library's Roots.
**Because:** Events are snapshots; a Root moved or a row replaced since would announce the wrong place. A receiver that mounts the Library elsewhere maps the paths (`path_mappings`).

### An Event that does not decode reads as `unreadable`
**Chose:** a logged row this build cannot decode reads as `Event::Unreadable` (its id, time, stored `name` and the decode error), logged as an error once per row per process; `event_list`, the Live stream and Sinks carry it like any other. `kept_state` fails on one.
**Over:** failing the read, as before #711; skipping the row; a tolerant decoder per variant.
**Because:** one `title_changed` stored before #668 failed every `event_list` page and emptied Activity, and stalled every Sink at that row for ever. A skipped row would leave `total` counting it and a Sink silently passing it. Every Event ever logged must still decode (an Event embeds whole served structs, so a required field added to `Title`, `Want`, `Part` or `Warning` breaks every older Event): this rule limits the damage of a slip, it does not permit one.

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
**Over:** storing the name in the Event.
**Because:** a display name changes and a Token is renamed by removing it; the id stays true. A Token whose record is gone keeps the name its newest `token_added` or `token_revoked` Event gave it, marked `removed`. That is one read per distinct Token on the page, through the partial index `event_token_id`: under a millisecond, where a scan of the whole log takes 60 ms at 200,000 Events. A removed User (#725), a Token revoked before #714 logged those Events, and one whose Events retention pruned have no name, so the id shows.
**Revisit if:** a Sink receiver needs names, which it would have to resolve itself.

### Who an Event names is who asked, not what followed
**Chose:** an Event an operation logs carries its Caller as `by`, including what the answer did on the way (a Warning answered `remove` names the person on its `title_removed` too). What follows on its own names no one: a followed show's new-episode Want, a scan's `adopted_profile`, the worker's matches. `by` on the Want, Title and Warning-answer Events is an `Option`, so those logged before it read as Bowerbird's.
**Over:** naming the Caller only on the first Event of a call, or giving a follow Want the name of whoever last ran `title_refresh`.
**Because:** Activity reads one line per Event, and a line the person caused without their name reads as Bowerbird acting alone; a follow is Bowerbird keeping a promise, whoever happened to refresh.
