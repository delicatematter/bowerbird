# Observability

### Measure and log at the Registry
**Chose:** operation counters, durations and failure logs in `Registry::call`; HTTP request counters in one middleware around the whole router.
**Over:** per-surface instrumentation.
**Because:** every surface dispatches through the Registry, so one place covers REST and MCP and neither can drift. Labels are the registered operation name, the error kind, the HTTP method (unknown methods fold into `other`) and status: all bounded. Never the request path or an unknown operation name, which callers choose.
**Revisit if:** a surface needs a metric the Registry cannot see.

### Durations are histograms, one for every operation
**Chose:** `bowerbird_operation_duration_seconds` and the HTTP duration as Prometheus histograms with fixed buckets set on the global recorder; the operation duration has no `operation` label (the call counter keeps it).
**Over:** the exporter's default summaries; a histogram per operation.
**Because:** summary quantiles cannot be added up or compared across restarts; one per operation is 15 series (13 buckets, sum and count) for each of some 80 operations, about 1,200, for a number nobody alerts on. A slow operation shows in its log span.
**Revisit if:** someone needs one operation's latency on a graph.

### Only our faults log at error
**Chose:** `internal` and `unavailable` failures log at error; every other kind logs at warn.
**Over:** logging every failed operation at error.
**Because:** an invalid input or a missing row is the caller's mistake. At error it would bury real faults in what a log reader forwards.
**Revisit if:** a kind like `conflict` starts hiding our own bugs.

### Errors are log lines, nothing more
**Chose:** every error and panic after start is one structured log line on stderr. Bowerbird sends errors nowhere else.
**Over:** an error tracker's SDK built in, like Sentry.
**Because:** forwarding is the deployment's job. A log reader picks the ERROR lines and sends them wherever the project wants, Sentry included.
**Revisit if:** a deployment has no way to read the process's logs.

### A panic is one FATAL line
**Chose:** a panic hook writes the panic as one line at `FATAL`, with a backtrace from `std::backtrace`. The logging library has no FATAL level, so the hook logs at ERROR under its own target, `bowerbird::panic`. The filter always passes that target and the line formatter writes its level as `FATAL`. Unwinding goes on as before: a task's panic ends the task, one on the main thread ends the process.
**Over:** the standard library's text on stderr, which a JSON reader cannot parse.
**Because:** OpenTelemetry's top severity is FATAL, and a panic is written at every level. The release binary is stripped, so its frames show addresses, not names. On a terminal the text line still says ERROR.
A panic while the hook formats aborts with no line.
**Revisit if:** panics in release need readable frames.

### Five log levels; dependencies held at WARN
**Chose:** `observability.log_level` is `debug`, `info` (the default), `warn`, `error` or `fatal`, for Bowerbird's own lines. A dependency's line is written only when it is WARN or higher and the level writes it. `--log-level` wins over `BOWERBIRD_OBSERVABILITY__LOG_LEVEL`, which wins over the file. A save applies to the next line through the library's reload handle. No old filter string is read.
**Over:** the library's filter syntax, per crate.
**Because:** rmcp logs whole MCP requests below WARN, `settings_save`'s Secrets included, and any caller can save the level. One word is all an operator has to learn.
**Revisit if:** a dependency's own DEBUG lines are needed to find a fault.

### SQL timing is on at every open
**Chose:** each connection registers SQLite's profile callback; the `debug` level writes statements over 10 ms.
**Over:** registering it only when `debug` is on at open.
**Because:** the level changes without a restart. The cost is one callback per statement.
**Revisit if:** the callback shows in store latency.

### Probes are routes, not operations
**Chose:** `/livez` and `/health` as plain routes outside auth, beside `/metrics`. `/health` answers a bare 503 when the store does not; `/livez` fails once the store is poisoned, since only a restart clears that.
**Over:** a `health` operation.
**Because:** a probe needs a status code and no credentials; an operation answers through the error envelope, needs a Caller, and would add an MCP tool that `system_info` already covers.
**Revisit if:** an agent needs health detail beyond the status code.

### State as gauges read on scrape, happenings as counters at publish
**Chose:** how many Wants, Parts, Jobs, Downloads and Warnings there are is read from the store when `/metrics` is scraped, at most every ten seconds, each area setting its own (`gauges::set`). The metrics are listed in [metrics.md](../metrics.md). What happened (Events, Refusals, Jobs ending, Feed reads) is counted where it is committed: Events in `EventBus::publish`, which follows the commit.
**Over:** keeping gauges up to date at every write; counting from the event log on scrape.
**Because:** a gauge kept by writes drifts on every path that forgets it, and restarts at zero; the store is the truth. Counting at publish never runs ahead of the log and costs nothing. The ten seconds bound how often a scrape takes the store's one connection.
**Revisit if:** a scrape's reads show up in store latency.

### Scrape gauges go into a fresh recorder each read
**Chose:** each read of the gauges sets them into a new Prometheus recorder (`ScrapeRecorder`) that `/metrics` renders after the global one. Only Trackers, Media paths and Sinks in Config get a series, so one removed is gone at the next read. Histograms and counters live on the global recorder only: a name on both renders two `# TYPE` lines, which a scraper rejects.
**Over:** an idle timeout on the global recorder; zeroing the series that were set last time.
**Because:** the `metrics` facade cannot remove a series. An idle timeout races the ten-second throttle and drops gauges set rarely; zeroing keeps a removed Tracker's series forever and needs a label set remembered per area.
**Revisit if:** a gauge must be set outside a read: it then has to live in the global recorder and lingers again.

### Labels are fixed sets or Config names
**Chose:** labels from a fixed set of words (states, kinds, `RefusalCause`, Event names, Schedule names, request outcomes) or a Config item's name (`indexer`, `media_path`, `sink`, `service`), and `version`. `every_label_is_a_fixed_word_or_a_config_name` holds it on a served scrape.
**Over:** a Title, a path, or a Refusal's reason as a label.
**Because:** each label value is a series kept forever; free text grows without bound.
**Revisit if:** someone needs per-Title numbers: those belong in an operation, not a metric.

### One switch for `/metrics`, applied at the next scrape
**Chose:** `observability.metrics`, on by default. Off, `/metrics` answers 404 itself and reads no gauges. A save applies at the next scrape, with no restart.
**Over:** leaving the route unmounted, which the UI's fallback would answer with the app and 200; a Restart key.
**Because:** a scraper set up before the switch keeps working, and a 404 is what both a scraper and the Stats page read as off.
**Revisit if:** a deployment wants `/metrics` behind sign-in rather than off.

### The Stats page polls `/metrics` and keeps nothing
**Chose:** the page fetches `/metrics` on a short interval while its tab shows, parses the text in the browser, and keeps about the last half hour in memory, with a cap on series per graph. Graphs start when the page opens. A counter is drawn as its rate. A missed poll breaks the line.
**Over:** a JSON view of the same numbers; storing history; polling faster.
**Because:** one source: the page shows exactly what a scraper reads, and no second endpoint has to agree with it. `/metrics` is outside sign-in already, so a same-origin fetch needs nothing more. Gauges are read on a fixed interval, so polling faster than that shows nothing new. The caps hold memory flat for a tab left open for hours.
**Revisit if:** a graph needs more than half an hour without Prometheus.

The graphs, each one question an operator running Bowerbird asks:

| Graph | Question |
|---|---|
| Speed | Is anything moving now? |
| Uploaded by Tracker | Which Tracker am I seeding to? |
| Tracker calls | Is Bowerbird searching, and where? |
| Tracker failures | Which Tracker is failing right now? |
| Releases | Is Bowerbird grabbing, placing or refusing? |
| Jobs ended | Are jobs finishing, or failing? |
| Metadata calls | Is metadata served from the cache, or rate limited? |
| Warnings | Is something waiting on me? |

Left out: the time from ask to placed, whose buckets run from an hour to 90 days and say nothing in a window of 30 minutes; scan counts, set once per scan; store, event log and HTTP numbers, which tell an operator nothing to act on.

### DEBUG is one line per decision, held by a budget
**Chose:** a DEBUG line where a fault is hard to explain from the store: a decision with several inputs, a pacer or Schedule deciding when, and a place where two things can cross. One line per decision, round or call, with counts. Never one per Release or per idle tick. Two tests hold the count: an idle hour (`debug_budget.rs`) and one Want from ask to placed (`debug_lines.rs`). Ids keep the names INFO lines use (`want_id`, `job_id`, `title_id`, `indexer_id`).
**Over:** a line per step taken inside a loop; new field names such as `want` and `job`.
**Because:** the reader is an agent chasing a fault in a long log. A line per Release turns one search into a hundred lines. The same field names let one filter find a Want's lines at every level.
**Revisit if:** a fault needs one line per item to explain.

## The log line

On a terminal, lines are text. Otherwise each line is one flat JSON object. Field names follow OpenTelemetry's semantic conventions for logs.

| Field | OpenTelemetry | Holds |
|---|---|---|
| `timestamp` | Timestamp | When, in RFC 3339, UTC. |
| `level` | SeverityText | `DEBUG`, `INFO`, `WARN`, `ERROR` or `FATAL`. |
| `message` | Body | What happened, like `wants_add failed` or `panicked`. Group errors by it. |
| `exception.type` | `exception.type` | The error kind, like `internal`, where the error has one; `panic` for a panic. |
| `exception.message` | `exception.message` | A line's `error` field, renamed: the text with its causes where the error writes them. A panic's message. |
| `exception.stacktrace` | `exception.stacktrace` | A panic's backtrace, as text. |
| `code.file.path`, `code.line.number` | the same | Where the line was written; for a panic, where it panicked. |
| `service.name` | `service.name` | `bowerbird`. |
| `service.version` | `service.version` | The version, as `system_info` reports it. |
| `commit` | | The build's commit. |
| any other | | Bowerbird's own fields, like `want_id`, and those of the operation the line belongs to (`operation`, `caller`), under their own names. |

| `log_level` | Writes |
|---|---|
| `debug` | Everything of ours. |
| `info` | Ours from INFO up. The default. |
| `warn` | WARN and up. |
| `error` | ERROR and up. |
| `fatal` | Panics alone. |

At every level, a dependency's line is written only from WARN up, and a panic is always written.

No field holds a Secret or a link with a credential in it. Errors are redacted where they are made; a panic's message is redacted as it is logged.

## DEBUG lines

At `debug`, Bowerbird also writes why it did what it did: each Job step, Decide's choice and what ruled the rest out, the pacers and Schedules starting work, each call to a Tracker, each poll of the download client, each placement, and the races it lost and retried.
To follow one Want, find its lines by `want_id`, read the `job_id` they name, then filter by that `job_id` too.
No line holds a Secret, a cookie or a link's query: a Tracker's line names the call, the status and the time it took, never the request.
