# Metrics

`/metrics` serves Prometheus text, unauthenticated, beside `/livez` and `/health`.

| Metric | Labels | Answers |
|---|---|---|
| `bowerbird_wants` | `state`: `unmatched`, `needs_pick`, `matched` | How much is asked for, and how much waits on metadata or a pick? |
| `bowerbird_wants_oldest_age_seconds` | | How long has the oldest request waited? |
| `bowerbird_adopted_titles` | `state`: `unmatched`, `needs_pick`, `matched` | How far has the worker come filling in metadata for what the Library held (no Want)? `matched` counts every Title in the Library with metadata and no Want, a fulfilled Want's too. |
| `bowerbird_parts` | `state`: every Part state | How much is missing, not out yet, needs help, available? |
| `bowerbird_warnings` | `kind` | How many questions wait for a person? |
| `bowerbird_library_titles` | `kind`: film, show, daily_show, anime | How big is the Library (Titles Held: a file on disk)? A Want with nothing arrived is not counted. |
| `bowerbird_library_episodes`, `bowerbird_library_bytes` | | How many episodes, and how many bytes on disk? |
| `bowerbird_jobs_running` | `stage` | Where is work stuck? |
| `bowerbird_jobs_started_total`, `bowerbird_jobs_finished_total` | `state`: Job state, on finished | Is work getting done, and how does it end? |
| `bowerbird_worker_rounds_total` | | Is the worker still going round (match, search, advance Jobs)? |
| `bowerbird_downloads` | `state`: `queued`, `downloading`, `paused` | What is the download client doing for us? |
| `bowerbird_downloads_remaining_bytes` | | How much is left to download? |
| `bowerbird_refusals_total` | `cause` | Why are Releases refused? |
| `bowerbird_events_total` | `event` | What is happening (grabs, placements, Warnings)? |
| `bowerbird_indexer_last_read_age_seconds` | `indexer` | When did each Feed last read? |
| `bowerbird_feed_poll_failing` | `indexer` | Is its last Feed poll failing? |
| `bowerbird_indexer_failing` | `indexer` | Is it failing (signed out, turning down links, or its script out of step)? |
| `bowerbird_indexer_gap_open` | `indexer` | Is the comb catching up after a missed stretch of Feed? |
| `bowerbird_feed_releases_seen_total`, `bowerbird_feed_releases_matched_total` | `indexer` | Is the Feed bringing anything we want? New Releases each Feed poll read, and of those the ones that started a Job. A Release a search found counts in neither. |
| `bowerbird_feed_poll_failures_total` | `indexer` | How often does a Feed poll fail? |
| `bowerbird_indexer_listings_dropped_total` | `indexer`, `reason` | Is an Indexer script out of step with its site? Listings the contract check dropped. |
| `bowerbird_indexer_rate_limit_waits_total` | `indexer` | Are we queuing on, paused by, or out of daily quota on a rate limit? |
| `bowerbird_import_rate_limit_waits_total` | `source` | Are we queuing on, or paused by, a rate limit? |
| `bowerbird_metadata_requests_total` | `source`, `answer`: `network`, `cache`, `refused` | How often does each Metadata source get asked, how often does the File cache answer instead, and how often does its Rate limit refuse without asking? |
| `bowerbird_metadata_rate_limit_waits_total` | `source`: `tmdb`, `skyhook`, `radarr_metadata` | Are we queuing on, or paused by, a Metadata source? |
| `bowerbird_library_scan_files` | `root`, `outcome`: `adopted`, `known`, `unmatched`, `gone` | What did each Root's last scan find? The four sum to the files seen. |
| `bowerbird_library_scan_age_seconds`, `bowerbird_library_scan_duration_seconds` | `root` | When did each Root last scan, and how long did it take? A scan that changed nothing logs no Event but counts here. |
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
