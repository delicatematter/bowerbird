# Observability

### Measure and log at the Registry
**Chose:** operation counters, durations and failure logs in `Registry::call`; HTTP request counters in one middleware around the whole router.
**Over:** per-surface instrumentation.
**Because:** every surface dispatches through the Registry, so one place covers REST, MCP and the CLI and none can drift. Labels are the registered operation name, the error kind, the HTTP method (unknown methods fold into `other`) and status: all bounded. Never the request path or an unknown operation name, which callers choose.
**Revisit if:** a surface needs a metric the Registry cannot see.

### Only our faults become error reports
**Chose:** `internal` and `unavailable` failures log at error, which Sentry turns into an error report; every other kind logs at warn and rides along as a breadcrumb.
**Over:** reporting every failed operation.
**Because:** an invalid input or a missing row is the caller's mistake; reporting it would bury real faults.
**Revisit if:** a kind like `conflict` starts hiding our own bugs.

### Sentry transport on a plain reqwest client
**Chose:** `sentry` without default features, its reqwest transport with `rustls`, on a client from `bowerbird_http::client_builder` for the compiled-in roots ([build.md](build.md#tls-roots-compiled-in)).
**Over:** sentry's default transport, and the shared `HttpClient`.
**Because:** the default links native-tls (hard rule 1, banned in `deny.toml`). The transport wants a bare `reqwest::Client`, and error reports should not wait behind the per-host interval.
**Revisit if:** error reports need the HTTP client's timeouts or settings.

### Probes are routes, not operations
**Chose:** `/livez` and `/health` as plain routes outside auth, beside `/metrics`. `/health` answers a bare 503 when the store does not; `/livez` fails once the store is poisoned, since only a restart clears that.
**Over:** a `health` operation.
**Because:** a probe needs a status code and no credentials; an operation answers through the error envelope, needs a Caller, and would add a CLI and MCP tool that `system_info` already covers.
**Revisit if:** an agent needs health detail beyond the status code.

### State as gauges read on scrape, happenings as counters at publish
**Chose:** how many Wants, Parts, Jobs, Downloads and Warnings there are is read from the store when `/metrics` is scraped, at most every ten seconds, each area setting its own (`gauges::set`). The metrics are listed in [metrics.md](../metrics.md). What happened (Events, Refusals, Jobs ending, Feed reads) is counted where it is committed: Events in `EventBus::publish`, which follows the commit.
**Over:** keeping gauges up to date at every write; counting from the event log on scrape.
**Because:** a gauge kept by writes drifts on every path that forgets it, and restarts at zero; the store is the truth. Counting at publish never runs ahead of the log and costs nothing. The ten seconds bound how often a scrape takes the store's one connection.
**Revisit if:** a scrape's reads show up in store latency, or the CLI's own writes (counted only in its process) matter.

### Scrape gauges go into a fresh recorder each read
**Chose:** each read of the gauges sets them into a new Prometheus recorder (`ScrapeRecorder`) that `/metrics` renders after the global one. Only Indexers, Roots and Sinks in Config get a series, so one removed is gone at the next read.
**Over:** an idle timeout on the global recorder; zeroing the series that were set last time.
**Because:** the `metrics` facade cannot remove a series. An idle timeout races the ten-second throttle and drops gauges set rarely; zeroing keeps a dead Indexer's series forever and needs a label set remembered per area.
**Revisit if:** a gauge must be set outside a read: it then has to live in the global recorder and lingers again.

### Labels are fixed sets or Config names
**Chose:** labels from a fixed set of words (states, kinds, `RefusalCause`, Event names) or a Config item's name (`indexer`, `root`, `sink`). No test holds it; a Local run checks `/metrics` (#456).
**Over:** a Title, a path, or a Refusal's reason as a label.
**Because:** each label value is a series kept forever; free text grows without bound.
**Revisit if:** someone needs per-Title numbers: those belong in an operation, not a metric.
