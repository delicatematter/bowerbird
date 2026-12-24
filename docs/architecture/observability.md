# Observability

What Bowerbird tells about itself while it runs: log lines and `/metrics`. Read it before you add a log line, a level, a metric or a label. Done wrong, a line can leak a Secret, a label can grow without end, and a real fault can drown in noise.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../diagrams/observability-dark.svg">
  <img src="../diagrams/observability-light.svg" alt="Log lines pass a filter: Bowerbird's own by the chosen level, a dependency's from WARN up, a panic always. They go to stderr as text on a terminal, else as JSON. Things that happen are counted as they are committed, and how much there is, is read from the store at a scrape. Both end in /metrics.">
</picture>

Logs answer "what happened, and why". Metrics answer "how much, how often, how old". Operations are measured and logged in one place, the Registry. [metrics.md](../metrics.md) lists every metric and shows how to scrape them.

## Logs

### Only our faults log at error
**Chose:** `internal` and `unavailable` failures log at error. Every other kind logs at warn.
**Over:** every failed operation at error.
**Because:** a bad input or a missing row is the caller's mistake. At error it would hide real faults from whoever reads the log.
**Revisit if:** a kind like `conflict` starts hiding our own bugs.

### Errors are log lines, nothing more
**Chose:** every error and panic after start is one structured line on stderr. Bowerbird sends errors nowhere else.
**Over:** the SDK of an error tracker, like Sentry.
**Because:** forwarding is the deployment's job. A log reader can pick the ERROR lines and send them anywhere.

### A panic is one FATAL line
**Chose:** a panic hook writes the panic as one line at `FATAL`, with a backtrace. The logging library has no FATAL level, so the hook logs at ERROR under its own target, `bowerbird::panic`. The filter always lets that target through, and the JSON line says `FATAL`. After that the panic goes on as usual: it ends its task, or the process when it is on the main thread.
**Over:** the standard library's text on stderr, which a JSON reader cannot parse.
**Because:** FATAL is OpenTelemetry's top severity.
**Given up:** the release binary is stripped, so its backtraces show addresses, not names. On a terminal the text line still says ERROR. A panic while the hook writes ends the process with no line.

### Five log levels, and dependencies held at WARN
**Chose:** `server.log_level` is one word and applies to Bowerbird's own lines. A dependency's line is written only from WARN up, and only when the level allows it.

| `log_level` | Writes |
|---|---|
| `debug` | all of Bowerbird's lines |
| `info` (default) | Bowerbird's lines from INFO up |
| `warn` | WARN and up |
| `error` | ERROR and up |
| `fatal` | panics alone |

`--log-level` wins over `BOWERBIRD_SERVER__LOG_LEVEL`, which wins over the file. A save applies to the next line.
**Over:** the library's own filter syntax, per crate.
**Because:** rmcp logs whole MCP requests below WARN, with the Secrets that `settings_save` carries, and any caller can save the level. One word is also all a person has to learn.
**Revisit if:** a fault can only be found in a dependency's DEBUG lines.

### DEBUG is one line per decision, held by a budget
**Chose:** a DEBUG line where a fault is hard to explain from the store:
- a decision with several inputs
- a pacer or Schedule that decides when
- a place where two things can cross

It is one line per decision, round or call, with counts. It is never one per Release or per idle tick. Two tests hold the number: an idle hour (`debug_budget.rs`) and one Want from ask to placed (`debug_lines.rs`). Ids keep the names that INFO lines use: `want_id`, `job_id`, `title_id`, `indexer_id`.
**Over:** a line per step inside a loop; new field names such as `want` and `job`.
**Because:** the reader is an agent looking for a fault in a long log. A line per Release turns one search into a hundred lines. With the same names, one filter finds a Want's lines at every level.
**Revisit if:** a fault needs one line per item to explain.

### SQL timing is on at every open
**Chose:** each connection registers SQLite's profile callback. The `debug` level writes statements over 10 ms.
**Over:** registering it only when `debug` is on at open.
**Because:** the level changes without a restart. The cost is one callback per statement.

## Metrics

### Measure and log at the Registry
**Chose:** operation counts, durations and failure logs live in `Registry::call`. HTTP requests are counted in one middleware around the whole router.
**Over:** measuring in REST and MCP separately.
**Because:** both call operations through the Registry, so one place covers them and they cannot drift apart.

### Labels are fixed sets or Config names
**Chose:** a label's value comes from a fixed set of words (states, kinds, `RefusalCause`, Event names, Schedule names, outcomes, registered operation names), or is a Config item's name (`indexer`, `media_path`, `sink`, `service`), the build's `version`, or an HTTP status. An unknown HTTP method counts as `other`. The test `every_label_is_a_fixed_word_or_a_config_name` checks a served scrape.
**Over:** a Title, a path, a Refusal's reason, a request's path, or an operation name that is not registered.
**Because:** each value is a series kept for good, and text that callers choose grows without end.
**Revisit if:** someone needs numbers per Title. Those belong in an operation.

### Amounts are read at a scrape, happenings counted as they commit
**Chose:** how many Wants, Parts, Jobs, Downloads and Warnings there are is read from the store when `/metrics` is scraped, at most every ten seconds. Each area sets its own in `gauges::set`. What happened (Events, Refusals, Jobs that end, Feed reads) is counted where it is committed; Events in `EventBus::publish`, which follows the commit.
**Over:** updating gauges at every write; counting from the event log at a scrape.
**Because:** a gauge updated by writes is wrong after any write that forgets it, and starts at zero after a restart. The store is the truth. Counting at publish costs nothing and never runs ahead of the log. The ten seconds limit how often a scrape takes the store's one connection.

### Each read of the gauges uses a new recorder
**Chose:** each read sets the gauges into a new Prometheus recorder (`ScrapeRecorder`), and `/metrics` renders it after the global one. Only Trackers, Media paths and Sinks in Config get a series, so a removed one is gone at the next read. Histograms and counters live only in the global recorder.
**Over:** an idle timeout on the global recorder; setting old series to zero.
**Because:** the `metrics` crate cannot remove a series. A timeout can drop gauges that are set rarely. Zeroing keeps a removed Tracker's series for good.
**Watch for:** a name in both recorders gives two `# TYPE` lines, and a scraper rejects the whole answer.

### Durations are histograms, one for every operation together
**Chose:** `bowerbird_operation_duration_seconds` and the HTTP duration are Prometheus histograms with fixed buckets. The operation one has no `operation` label; the call counter has it.
**Over:** summaries; a histogram per operation.
**Because:** a summary's quantiles cannot be added up or compared across restarts. A histogram per operation is 15 series each (13 buckets, sum and count) for a number nobody alerts on. A slow operation shows in its log lines.

### `/metrics` is rendered by our own recorder
**Chose:** `bowerbird_core::prometheus::PrometheusRecorder` keeps what the `metrics` macros record and writes the text format. The binary and the tests use the same one.
**Over:** `metrics-exporter-prometheus`.
**Because:** we use counters, gauges and fixed buckets, a small amount of code. The crate brought ten more for summaries, idle timeouts and a push gateway.
**Revisit if:** we need native histograms or the protobuf format.

### `/metrics` needs a sign-in
**Chose:** a Session, an agent's Token or a metrics Token, with no setting to open it. A metrics Token only reads `/metrics` and does not end ([auth.md](auth.md#a-metrics-token-only-reads-metrics)).
**Over:** an open route.
**Because:** nobody is anonymous ([invariant 3](../../INVARIANTS.md)), and the numbers name Trackers, Media paths and what is asked for.

### One switch for `/metrics`, applied at the next scrape
**Chose:** `server.metrics.enabled`, on by default. While it is off, `/metrics` answers 404 to a signed-in caller and reads no gauges. A save needs no restart.
**Over:** not mounting the route, which would let the UI's fallback answer it with the app and a 200.
**Because:** a scraper reads a 404 as off.

## Probes

### Probes are routes, not operations
**Chose:** `/livez` and `/health` are plain routes without a sign-in. `/health` answers a plain 503 when the store does not answer. `/livez` fails once the store is poisoned, because only a restart clears that.
**Over:** a `health` operation.
**Because:** a probe needs a status code and has no credentials. An operation needs a Caller and would add an MCP tool that `system_info` already covers.

## The log line

On a terminal, lines are text. Anywhere else each line is one flat JSON object. Field names follow OpenTelemetry's conventions for logs.

| Field | OpenTelemetry | Holds |
|---|---|---|
| `timestamp` | Timestamp | When, in RFC 3339, UTC. |
| `level` | SeverityText | `DEBUG`, `INFO`, `WARN`, `ERROR` or `FATAL`. |
| `message` | Body | What happened, like `title_create failed` or `panicked`. Group errors by it. |
| `exception.type` | same | The error's kind, like `internal`, where it has one. `panic` for a panic. |
| `exception.message` | same | The line's `error` field: the text, with its causes where the error writes them. A panic's message. |
| `exception.stacktrace` | same | A panic's backtrace, as text. |
| `code.file.path`, `code.line.number` | same | Where the line was written. For a panic, where it panicked. |
| `service.name` | same | `bowerbird`. |
| `service.version` | same | The version, as `system_info` reports it. |
| `commit` | | The build's commit. |
| any other | | Bowerbird's own fields, like `want_id`, and those of the operation the line belongs to (`operation`, `caller`). |

No field holds a Secret, or a link with a credential in it. Errors are redacted where they are made, and a panic's message as it is logged.

## Following a fault at `debug`

At `debug`, Bowerbird also writes why it did what it did:
- each Job step, Decide's choice and what ruled out the rest
- the pacers and Schedules that start work
- each call to a Tracker and each poll of the download client
- each placement, and the races it lost and tried again

To follow one Want, find its lines by `want_id`. Read the `job_id` they name, then filter by that `job_id` too.

A line about a Tracker names the call, the status and the time it took, never the request. So no line holds a cookie or a link's query.
