# Metrics

What Bowerbird's `/metrics` serves, how to scrape it, and alerts to start from. Read it when you set up monitoring, or when you add a metric: the tables here must name exactly the metrics the code sets, and a test fails when they do not.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="diagrams/metrics-dark.svg">
  <img src="diagrams/metrics-light.svg" alt="A scrape without a valid sign-in gets 401, and with server.metrics.enabled off 404. Otherwise the gauges are read from the store when the last read is over ten seconds old, and the answer joins them with the counters kept in memory.">
</picture>

`/metrics` serves Prometheus text while `server.metrics.enabled` is on (the default). Gauges read from the store are at most ten seconds old. No label names a Title, Release or torrent. The `indexer` label holds a Tracker's id. Why it works this way is in [observability.md](architecture/observability.md#metrics).

## Set up a scraper

A scraper signs in with a metrics Token. On Settings > Sign-in and Tokens, press Add metrics Token. The Token only reads `/metrics`, is shown once, and lasts until you revoke it there or until the lifetime you gave it is over. Save it in a file that Prometheus can read:

```yaml
scrape_configs:
  - job_name: bowerbird
    scheme: https
    authorization:
      credentials_file: /etc/prometheus/bowerbird-token
    static_configs:
      - targets: [bowerbird.example.com]
```

A Session or an agent's Token works too, until it ends.

## The metrics

### Wants and the Library

| Metric | Labels | Answers |
|---|---|---|
| `bowerbird_wants` | `state`: `unmatched`, `needs_pick`, `matched` | How much is asked for, not done and not canceled, and how much waits on metadata or a pick? |
| `bowerbird_wants_oldest_age_seconds` | | How long has the oldest open Want waited? |
| `bowerbird_want_placed_seconds` | | Histogram: how long from a Want added to each time it becomes done. Buckets 1h, 6h, 1d, 3d, 7d, 30d, 90d. |
| `bowerbird_adopted_titles` | `state`: `unmatched`, `needs_pick`, `matched` | How far has the worker come filling in metadata for what the Library held (no Want)? `matched` counts every Title in the Library with metadata and no Want. |
| `bowerbird_parts` | `state`: every Part state | How much is missing, not out yet, available? |
| `bowerbird_warnings` | `kind` | How many questions wait for a person? |
| `bowerbird_library_titles` | `kind`: film, show | How big is the Library (Titles Held: a file on disk)? A Want with nothing arrived is not counted. |
| `bowerbird_library_episodes` | | How many episodes are in the Library? |
| `bowerbird_library_bytes` | | How many bytes does the Library hold on disk? |
| `bowerbird_media_path_free_bytes` | `media_path` | How much room is left where each media path is, as an unprivileged writer sees it? A media path that cannot be read, or does not answer in 2 s, has no series. |
| `bowerbird_library_scan_files` | `media_path`, `outcome`: `adopted`, `known`, `unmatched`, `gone` | What did each Media path's last scan find? The four sum to the files seen. |
| `bowerbird_library_scan_age_seconds` | `media_path` | When did each Media path last scan? A scan that changed nothing logs no Event but counts here. |
| `bowerbird_library_scan_duration_seconds` | `media_path` | How long did each Media path's last scan take? |

### Jobs and Downloads

| Metric | Labels | Answers |
|---|---|---|
| `bowerbird_jobs_running` | `stage` | Where is work? |
| `bowerbird_jobs_oldest_age_seconds` | `stage` | How old is the oldest running Job in each Stage? From its first search (a folded Job's, the earliest Job's it folded), not from when it entered the Stage; 0 with none. |
| `bowerbird_jobs_started_total` | | Is work getting started? |
| `bowerbird_jobs_finished_total` | `state`: Job state; `outcome`: a failed Job's outcome (`nothing_found`, `none_fit`, `canceled`, `failed`), else its state | Is work getting done, and how does it end? Only `outcome="failed"` is something breaking. |
| `bowerbird_worker_rounds_total` | | Is the worker still going round (match, search, advance Jobs)? |
| `bowerbird_downloads` | `state`: `queued`, `downloading`, `paused` | What is the download client doing for us? |
| `bowerbird_downloads_remaining_bytes` | | How much is left to download? |
| `bowerbird_download_client_failing` | | Did the download client fail to answer the worker's last round (1), or answer (0)? No series without a client or before the first round. |
| `bowerbird_downloads_speed_bytes` | `direction`: `down`, `up` | How fast do Bowerbird's Downloads (its category in the client, downloading and seeding) move, in bytes a second, as of the worker's last round? |
| `bowerbird_transferred_bytes_total` | `direction`, `indexer` | How many bytes did Bowerbird's Downloads download and upload, by the Tracker of the Release a Job holds them for (`none` when no Job does)? The growth in each Download's all-time totals between rounds; a Download's first sighting only notes them. |
| `bowerbird_downloads_complete` | `indexer` | How many of Bowerbird's Downloads are complete in the client (uploading or stopped there, held by a Job or not), by Tracker as above? |
| `bowerbird_refusals_total` | `cause` | Why are Releases refused? |

### Trackers and metadata

| Metric | Labels | Answers |
|---|---|---|
| `bowerbird_indexer_last_read_age_seconds` | `indexer` | When did each Feed last read? |
| `bowerbird_new_releases_failing` | `indexer` | Is its last Feed poll failing? |
| `bowerbird_indexer_failing` | `indexer` | Is it failing (signed out, turning down links, or its Adapter out of step)? |
| `bowerbird_indexer_gap_open` | `indexer` | May the last good poll of the Feed have missed Releases? |
| `bowerbird_indexer_requests_total` | `indexer`; `purpose`: `search`, `feed`, `sign_in`, `torrent_file`; `outcome`: `ok`, `client_error`, `rate_limited`, `server_error`, `failed` | What is each Tracker called for, and how does it answer the requests that went? One search can take several requests. `failed`: no answer at all. |
| `bowerbird_indexer_quota_remaining` | `indexer` | How many calls are left today, for a Tracker with a Daily quota? |
| `bowerbird_indexer_quota_limit` | `indexer` | How many calls a day does its Daily quota allow? No series without one. |
| `bowerbird_indexer_sign_in_held` | `indexer` | Does a Sign-in hold stop it signing in? |
| `bowerbird_rate_limit_paused` | `service`: a Tracker, a Metadata source, an Import's source, or a relay address | Is the service paused (a 429, a 503 with Retry-After, or any 5xx from a Metadata source or relay)? |
| `bowerbird_rate_limit_resumes_timestamp_seconds` | `service`, as above | When does the pause end, in Unix seconds? No series while the service is not paused. |
| `bowerbird_feed_releases_seen_total` | `indexer` | Is the Feed bringing anything? New Releases each Feed poll read; a Release a search found is not counted. |
| `bowerbird_feed_releases_matched_total` | `indexer` | Is the Feed bringing anything we want? Of the Releases seen, the ones that started a Job. |
| `bowerbird_new_releases_failures_total` | `indexer` | How often does a Feed poll fail? |
| `bowerbird_indexer_searches_total` | `indexer` | How many Job searches did each Tracker answer or fail? A search its limits held back is not counted. |
| `bowerbird_indexer_search_failures_total` | `indexer` | Which Tracker fails its searches? Each Job search that failed; an empty answer is no failure. |
| `bowerbird_indexer_listings_dropped_total` | `indexer`, `reason` | Is an Adapter out of step with its site? Listings the contract check dropped. |
| `bowerbird_indexer_rate_limit_waits_total` | `indexer` | Are we queuing on, paused by, or out of daily quota on a rate limit? |
| `bowerbird_metadata_requests_total` | `source`, `answer`: `network`, `cache`, `refused` | How often does each Metadata source get asked, how often does the File cache answer instead, and how often does its Rate limit refuse without asking? |
| `bowerbird_metadata_rate_limit_waits_total` | `source`: `tmdb`, `tvdb`, `relay` | Are we queuing on, or paused by, a Metadata source? |

### Bowerbird itself

| Metric | Labels | Answers |
|---|---|---|
| `bowerbird_build_info` | `version` | Which build is running? Always 1. |
| `process_start_time_seconds` | | When did Bowerbird start, in Unix seconds? |
| `bowerbird_events_total` | `event` | What is happening (grabs, placements, Warnings)? |
| `bowerbird_schedule_last_success_age_seconds` | `schedule` | How long since each Schedule last ran without failing? None while none of its last 10 runs succeeded. |
| `bowerbird_schedule_failing` | `schedule` | Did its last finished run fail? |
| `bowerbird_store_bytes` | | How big is the store? |
| `bowerbird_store_free_bytes` | | How much of the store is free pages a vacuum would give back? |
| `bowerbird_event_log_events` | | How many Events does the event log hold? |
| `bowerbird_event_log_oldest_age_seconds` | | How old is its oldest Event? |
| `bowerbird_sink_behind_seconds` | `sink` | How old is the oldest Event a Sink has not sent? |
| `bowerbird_live_streams` | | How many Live streams (open pages) are connected? |
| `bowerbird_operation_calls_total` | `operation`, `outcome` | Which operations are called, and how do they fail? |
| `bowerbird_operation_duration_seconds` | | Histogram of every operation's duration. |
| `bowerbird_http_requests_total` | `method`, `status` | Is the server answering? |
| `bowerbird_http_request_duration_seconds` | `method` | Histogram of how long the server takes to answer. |

The buckets for operation and HTTP durations: 5 ms, 10 ms, 25 ms, 50 ms, 100 ms, 250 ms, 500 ms, 1 s, 2.5 s, 10 s, 60 s, 300 s.

## Example alerts

```yaml
- alert: WorkerStopped
  expr: rate(bowerbird_worker_rounds_total[15m]) == 0
  for: 15m
- alert: JobOld
  expr: max(bowerbird_jobs_oldest_age_seconds{stage!="search"}) > 7 * 86400
  for: 30m
- alert: IndexerHeldOrNearDailyLimit
  expr: bowerbird_indexer_sign_in_held == 1 or bowerbird_indexer_quota_remaining < 10
  for: 5m
- alert: MediaPathFilling
  expr: bowerbird_media_path_free_bytes < 50e9
    or predict_linear(bowerbird_media_path_free_bytes[6h], 3 * 86400) < 0
  for: 30m
- alert: SinkBehind
  expr: bowerbird_sink_behind_seconds > 1800
  for: 10m
- alert: DownloadClientDown
  expr: bowerbird_download_client_failing == 1
  for: 10m
```

## Example queries

Uploaded against downloaded, per Tracker, over a week:

```promql
sum by (indexer) (increase(bowerbird_transferred_bytes_total{direction="up"}[7d]))
  / sum by (indexer) (increase(bowerbird_transferred_bytes_total{direction="down"}[7d]))
```

How much of each Tracker's daily quota is used, in percent:

```promql
100 * (1 - bowerbird_indexer_quota_remaining / bowerbird_indexer_quota_limit)
```
