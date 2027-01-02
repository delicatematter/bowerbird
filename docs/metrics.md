# Metrics

What Bowerbird's `/metrics` serves, how to scrape it, and alerts to start from. Read it when you set up monitoring, or when you add a metric: the tables here must name exactly the metrics the code sets, and a test fails when they do not.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="diagrams/metrics-dark.svg">
  <img src="diagrams/metrics-light.svg" alt="A scrape without a valid sign-in gets 401, one whose token lacks the scope metrics 403, and with server.metrics.enabled off 404. Otherwise the gauges are read from the store when the last read is over ten seconds old, and the answer joins them with the counters kept in memory.">
</picture>

`/metrics` serves Prometheus text while `server.metrics.enabled` is on (the default). Gauges read from the store are at most ten seconds old. No label names a title, release or torrent. The `tracker` label holds a tracker's id. Why it works this way is in [observability.md](architecture/observability.md#metrics).

## Set up a scraper

A scraper signs in with a token that has the scope `metrics`. On Settings > Sign-in and tokens, press Add token and tick `metrics` alone. The token then only reads `/metrics`. It is shown once, and lasts until you revoke it there or until the lifetime you gave it is over. Save it in a file that Prometheus can read:

```yaml
scrape_configs:
  - job_name: bowerbird
    scheme: https
    authorization:
      credentials_file: /etc/prometheus/bowerbird-token
    static_configs:
      - targets: [bowerbird.example.com]
```

A session works too, and so does any other token with `metrics`, until it ends. A token without `metrics` gets 403.

## The metrics

### Wants and the library

| Metric | Labels | Answers |
|---|---|---|
| `bowerbird_wants` | `state`: `unmatched`, `needs_pick`, `matched` | How much is asked for, not done and not canceled, and how much waits on metadata or a pick? |
| `bowerbird_wants_oldest_age_seconds` | | How long has the oldest open want waited? |
| `bowerbird_want_placed_seconds` | | Histogram: how long from a want added to each time it becomes done. Buckets 1h, 6h, 1d, 3d, 7d, 30d, 90d. |
| `bowerbird_adopted_titles` | `state`: `unmatched`, `needs_pick`, `matched` | How far has the worker come filling in metadata for what the library held (no want)? `matched` counts every title in the library with metadata and no want. |
| `bowerbird_parts` | `state`: every part state | How much is missing, not out yet, available? |
| `bowerbird_warnings` | `kind` | How many questions wait for a person? |
| `bowerbird_library_titles` | `kind`: film, show | How big is the library (titles held: a file on disk)? A want with nothing arrived is not counted. |
| `bowerbird_library_episodes` | | How many episodes are in the library? |
| `bowerbird_library_bytes` | | How many bytes does the library hold on disk? |
| `bowerbird_media_path_free_bytes` | `media_path` | How much room is left where each media path is, as an unprivileged writer sees it? A media path that cannot be read, or does not answer in 2 s, has no series. |
| `bowerbird_library_scan_files` | `media_path`, `outcome`: `adopted`, `known`, `unmatched`, `gone` | What did each media path's last scan find? The four sum to the files seen. |
| `bowerbird_library_scan_age_seconds` | `media_path` | When did each media path last scan? A scan that changed nothing logs no event but counts here. |
| `bowerbird_library_scan_duration_seconds` | `media_path` | How long did each media path's last scan take? |

### Jobs and downloads

| Metric | Labels | Answers |
|---|---|---|
| `bowerbird_jobs_running` | `stage` | Where is work? |
| `bowerbird_jobs_oldest_age_seconds` | `stage` | How old is the oldest running job in each stage? From its first search (a folded job's, the earliest job's it folded), not from when it entered the stage; 0 with none. |
| `bowerbird_jobs_started_total` | | Is work getting started? |
| `bowerbird_jobs_finished_total` | `state`: job state; `outcome`: a failed job's outcome (`nothing_found`, `none_fit`, `canceled`, `failed`), else its state | Is work getting done, and how does it end? Only `outcome="failed"` is something breaking. |
| `bowerbird_worker_rounds_total` | | Is the worker still going round (match, search, advance jobs)? |
| `bowerbird_downloads` | `state`: `queued`, `downloading`, `paused` | What is the download client doing for us? |
| `bowerbird_downloads_remaining_bytes` | | How much is left to download? |
| `bowerbird_download_client_failing` | | Did the download client fail to answer the worker's last round (1), or answer (0)? No series without a client or before the first round. |
| `bowerbird_downloads_speed_bytes` | `direction`: `down`, `up` | How fast do Bowerbird's downloads (its category in the client, downloading and seeding) move, in bytes a second, as of the worker's last round? |
| `bowerbird_transferred_bytes_total` | `direction`, `tracker` | How many bytes did Bowerbird's downloads download and upload, by the tracker of the release a job holds them for (`none` when no job does)? The growth in each download's all-time totals between rounds; a download's first sighting only notes them. |
| `bowerbird_downloads_complete` | `tracker` | How many of Bowerbird's downloads are complete in the client (uploading or stopped there, held by a job or not), by tracker as above? |
| `bowerbird_refusals_total` | `cause` | Why are releases refused? |

### Trackers and metadata

| Metric | Labels | Answers |
|---|---|---|
| `bowerbird_tracker_last_read_age_seconds` | `tracker` | When did each feed last read? |
| `bowerbird_new_releases_failing` | `tracker` | Is its last feed poll failing? |
| `bowerbird_tracker_failing` | `tracker` | Is it failing (signed out, turning down links, or its adapter out of step)? |
| `bowerbird_tracker_gap_open` | `tracker` | May the last good poll of the feed have missed releases? |
| `bowerbird_tracker_requests_total` | `tracker`; `purpose`: `search`, `feed`, `sign_in`, `torrent_file`; `outcome`: `ok`, `client_error`, `rate_limited`, `server_error`, `failed` | What is each tracker called for, and how does it answer the requests that went? One search can take several requests. `failed`: no answer at all. |
| `bowerbird_tracker_quota_remaining` | `tracker` | How many calls are left today, for a tracker with a daily quota? |
| `bowerbird_tracker_quota_limit` | `tracker` | How many calls a day does its daily quota allow? No series without one. |
| `bowerbird_tracker_sign_in_held` | `tracker` | Does a sign-in hold stop it signing in? |
| `bowerbird_rate_limit_paused` | `service`: a tracker, a metadata source, an import's source, or a relay address | Is the service paused (a 429, a 503 with Retry-After, or any 5xx from a metadata source or relay)? |
| `bowerbird_rate_limit_resumes_timestamp_seconds` | `service`, as above | When does the pause end, in Unix seconds? No series while the service is not paused. |
| `bowerbird_feed_releases_seen_total` | `tracker` | Is the feed bringing anything? New releases each feed poll read; a release a search found is not counted. |
| `bowerbird_feed_releases_matched_total` | `tracker` | Is the feed bringing anything we want? Of the releases seen, the ones that started a job. |
| `bowerbird_new_releases_failures_total` | `tracker` | How often does a feed poll fail? |
| `bowerbird_tracker_searches_total` | `tracker` | How many job searches did each tracker answer or fail? A search its limits held back is not counted. |
| `bowerbird_tracker_search_failures_total` | `tracker` | Which tracker fails its searches? Each job search that failed; an empty answer is no failure. |
| `bowerbird_tracker_listings_dropped_total` | `tracker`, `reason` | Is an adapter out of step with its site? Listings the contract check dropped. |
| `bowerbird_tracker_rate_limit_waits_total` | `tracker` | Are we queuing on, paused by, or out of daily quota on a rate limit? |
| `bowerbird_metadata_requests_total` | `source`, `answer`: `network`, `cache`, `refused` | How often does each metadata source get asked, how often does the file cache answer instead, and how often does its rate limit refuse without asking? |
| `bowerbird_metadata_rate_limit_waits_total` | `source`: `tmdb`, `tvdb`, `relay` | Are we queuing on, or paused by, a metadata source? |

### Bowerbird itself

| Metric | Labels | Answers |
|---|---|---|
| `bowerbird_build_info` | `version` | Which build is running? Always 1. |
| `process_start_time_seconds` | | When did Bowerbird start, in Unix seconds? |
| `bowerbird_events_total` | `event` | What is happening (grabs, placements, warnings)? |
| `bowerbird_schedule_last_success_age_seconds` | `schedule` | How long since each schedule last ran without failing? None while none of its last 10 runs succeeded. |
| `bowerbird_schedule_failing` | `schedule` | Did its last finished run fail? |
| `bowerbird_store_bytes` | | How big is the store? |
| `bowerbird_store_free_bytes` | | How much of the store is free pages a vacuum would give back? |
| `bowerbird_event_log_events` | | How many events does the event log hold? |
| `bowerbird_event_log_oldest_age_seconds` | | How old is its oldest event? |
| `bowerbird_sink_behind_seconds` | `sink` | How old is the oldest event a sink has not sent? |
| `bowerbird_live_streams` | | How many live streams (open pages) are connected? |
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
- alert: TrackerHeldOrNearDailyLimit
  expr: bowerbird_tracker_sign_in_held == 1 or bowerbird_tracker_quota_remaining < 10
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

Uploaded against downloaded, per tracker, over a week:

```promql
sum by (tracker) (increase(bowerbird_transferred_bytes_total{direction="up"}[7d]))
  / sum by (tracker) (increase(bowerbird_transferred_bytes_total{direction="down"}[7d]))
```

How much of each tracker's daily quota is used, in percent:

```promql
100 * (1 - bowerbird_tracker_quota_remaining / bowerbird_tracker_quota_limit)
```
