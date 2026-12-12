# Events

### The bus lives in core
**Chose:** `EventBus` and `LoggedEvent` in `bowerbird-core`; `bowerbird-events` holds Sinks, Webhooks and `event_list`.
**Over:** the bus in `bowerbird-events`.
**Because:** publishers (the store's `want_add`, later the engine) would depend on `bowerbird-events`, which depends on the store: a cycle. A broadcast channel is small enough for core.

### Sinks read the event log, the bus only wakes them
**Chose:** each Sink keeps a cursor in `sink_cursor` and sends Events from the log in order; the bus and a 10 s poll wake it. Delivery is at least once; receivers dedupe on the Event `id`.
**Over:** sending straight from bus messages.
**Because:** Events written by a CLI process, or while `serve` was down, still go out, and a restart loses nothing. Costs one cursor write per Event.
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
**Chose:** Config kinds `webhook` and `webhook_sink`, owned by `bowerbird-events`, picked up live by `serve`.
**Over:** the `events` settings section.
**Because:** agents add and change them, so they belong with plan and apply and need no restart. That holds for applies through `--server`; an in-process `config-apply` updates only its own process, so a running `serve` keeps the old ones until it restarts, as with the Library. A removed Sink's cursor is forgotten, so re-adding the id starts at the newest Event. A Secret resolves as the item loads, so an unset variable is a plan error on `secret`; but a CLI plan resolves in the CLI's environment, not the server's. Validation cannot see the registry, so a Webhook naming an unknown Operation loads and its requests answer `not_found`.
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
