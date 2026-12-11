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

### Webhooks and webhook sinks are Settings for now
**Chose:** `events.webhook_sinks` and `events.webhooks` in the `events` settings section.
**Over:** declarative Config with plan and apply.
**Because:** Config is not built yet, and both need Secrets, which Settings already resolve.
**Revisit if:** Config lands; webhooks are the kind of thing agents should plan and apply.

### Inbound Webhooks accept a bearer secret or a signature
**Chose:** `Authorization: Bearer <secret>` or `X-Bowerbird-Signature` (HMAC-SHA256 of the body, the same scheme the webhook sink sends), mounted outside the server's auth layer.
**Over:** signature only.
**Because:** qBittorrent's "run on completion" is a `curl` line, where a bearer token is easy and an HMAC is not. Unknown name and wrong secret answer the same 401. Neither carries a timestamp or nonce, so a captured request can be replayed; fine on a home network.
**Revisit if:** Webhooks face the internet.
