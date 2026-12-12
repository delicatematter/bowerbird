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
**Chose:** how many Wants, Parts, Jobs, Downloads and Warnings there are is read from the store when `/metrics` is scraped, at most every ten seconds, each area setting its own (`gauges::set`). What happened (Events, Refusals, Jobs ending, Feed reads) is counted where it is committed: Events in `EventBus::publish`, which follows the commit.
**Over:** keeping gauges up to date at every write; counting from the event log on scrape.
**Because:** a gauge kept by writes drifts on every path that forgets it, and restarts at zero; the store is the truth. Counting at publish never runs ahead of the log and costs nothing. The ten seconds bound how often a scrape takes the store's one connection.
**Revisit if:** a scrape's reads show up in store latency, or the CLI's own writes (counted only in its process) matter.

### Labels are fixed sets or Config names
**Chose:** labels from a fixed set of words (states, kinds, `RefusalCause`, Event names) or a Config item's name (`indexer`, `root`, `sink`); `METRIC_LABELS` in `stubs_flow.rs` fails on any other.
**Over:** a Title, a path, or a Refusal's reason as a label.
**Because:** each label value is a series kept forever; free text grows without bound.
**Revisit if:** someone needs per-Title numbers: those belong in an operation, not a metric.

| Metric | Labels | Answers |
|---|---|---|
| `bowerbird_wants` | `state`: `unmatched`, `needs_pick`, `matched` | How much is asked for, and how much waits on metadata or a pick? |
| `bowerbird_wants_oldest_age_seconds` | | How long has the oldest request waited? |
| `bowerbird_parts` | `state`: every Part state | How much is missing, not out yet, needs help, available? |
| `bowerbird_warnings` | `kind` | How many questions wait for a person? |
| `bowerbird_library_titles` | `kind`: film, series, daily_show, anime | How big is the Library (Titles with an available Part)? |
| `bowerbird_library_episodes`, `bowerbird_library_bytes` | | How many episodes, and how many bytes on disk? |
| `bowerbird_jobs_running` | `stage` | Where is work stuck? |
| `bowerbird_jobs_started_total`, `bowerbird_jobs_finished_total` | `state`: Job state, on finished | Is work getting done, and how does it end? |
| `bowerbird_downloads` | `state`: `queued`, `downloading`, `paused` | What is the download client doing for us? |
| `bowerbird_downloads_remaining_bytes` | | How much is left to download? |
| `bowerbird_refusals_total` | `cause` | Why are Releases refused? |
| `bowerbird_events_total` | `event` | What is happening (grabs, placements, Warnings)? |
| `bowerbird_indexer_last_read_age_seconds` | `indexer` | When did each Feed last read? |
| `bowerbird_feed_poll_failing` | `indexer` | Is its last Feed poll failing? |
| `bowerbird_indexer_failing` | `indexer` | Is it turning down Release links (Indexer failing)? |
| `bowerbird_indexer_gap_open` | `indexer` | Is the comb catching up after a missed stretch of Feed? |
| `bowerbird_indexer_releases_seen_total`, `bowerbird_indexer_releases_matched_total` | `indexer` | Is the Feed bringing anything we want? |
| `bowerbird_feed_poll_failures_total` | `indexer` | How often does a Feed poll fail? |
| `bowerbird_indexer_rate_limit_waits_total` | `indexer` | Are we queuing on, or paused by, a rate limit? |
| `bowerbird_tmdb_rate_limit_waits_total` | | Are we queuing on, or paused by, a rate limit? |
| `bowerbird_takeover_rate_limit_waits_total` | `source` | Are we queuing on, or paused by, a rate limit? |
| `bowerbird_library_scan_files` | `root`, `outcome`: `adopted`, `known`, `unmatched`, `gone` | What did each Root's last scan find? The four sum to the files seen. |
| `bowerbird_library_scan_age_seconds`, `bowerbird_library_scan_duration_seconds` | `root` | When did each Root last scan, and how long did it take? |
| `bowerbird_sink_behind_seconds` | `sink` | How old is the oldest Event a Sink has not sent? |
| `bowerbird_operation_calls_total`, `bowerbird_operation_duration_seconds` | `operation`, `outcome` | Which operations are called, and how do they fail? |
| `bowerbird_http_requests_total`, `bowerbird_http_request_duration_seconds` | `method`, `status` | Is the server answering? |

Example alert rules:

```yaml
- alert: IndexerNotRead
  expr: bowerbird_indexer_last_read_age_seconds > 3600 or bowerbird_feed_poll_failing == 1 or bowerbird_indexer_failing == 1
  for: 15m
- alert: PartsNeedHelp
  expr: bowerbird_parts{state="needs_help"} > 0
  for: 1d
- alert: SinkBehind
  expr: bowerbird_sink_behind_seconds > 1800
  for: 10m
```
