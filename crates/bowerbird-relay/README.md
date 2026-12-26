# bowerbird-relay

`bowerbird-relay` is a cache in front of TMDB and TheTVDB. It holds the API keys, so the Bowerbird installs that ask it need none. This page is for whoever runs a relay of their own: how to start it, every setting, what it answers, and what it does not protect you from. You do not need one to run Bowerbird, which uses the project's relay by default or your own TMDB and TheTVDB keys.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../../docs/diagrams/relay-answer-dark.svg">
  <img src="../../docs/diagrams/relay-answer-light.svg" alt="A request passes three checks: a Bowerbird version that is new enough, traffic under the hard cap, and an allowed path. Each failure is refused, with 426, 503 or 404. A stored answer is then sent with no upstream call. Otherwise the relay checks its soft caps and upstream budget, asks TMDB or TheTVDB, builds one answer, stores it and sends it with how long to keep it. When the budget is spent the request is refused with 503, and when the source fails with 502 or 504.">
</picture>

It answers in one format of its own: one gzip JSON answer per film, show or search, with the same shape whichever upstream it came from. An upstream's own answer is never forwarded.

## Run your own

You need a TMDB v4 read access token for films, a TheTVDB key for shows, or both. The images and the systemd unit are for Linux. Check first that each source's terms let you use the key this way ([Terms](#terms-and-attribution)).

### Try it

From the repository root:

```sh
cp crates/bowerbird-relay/relay.example.toml relay.toml   # then set cache_dir and the key files
cargo run --profile relay -p bowerbird-relay -- relay.toml
```

In another terminal:

```sh
curl http://127.0.0.1:8080/health
curl -A 'bowerbird/1.0.0' 'http://127.0.0.1:8080/search/film?q=example'
curl http://127.0.0.1:9090/metrics      # the private address
```

Every path but `/health` and `/about` wants a `User-Agent` that names a Bowerbird version, so a plain `curl` gets 426.

Three things to know about the key files:

- `key_file` for TMDB holds the v4 read access token, not the short v3 key.
- The example names a `pin_file` for TheTVDB, for a subscriber key. Remove it if your key has no PIN: a file that cannot be read stops the relay.
- To run without a source, remove its `[[upstream]]` entry. With `enabled = false` the relay still reads its key.

### Point Bowerbird at it

In Bowerbird, open Settings > Metadata, turn Relay on and set the address (`metadata.relay_url`), such as `https://relay.example.org`. Bowerbird reads `/about` there and asks the paths it lists. If your relay does not answer, Bowerbird uses its own TMDB or TheTVDB key when one is set.

### On one server

`deploy/relay/` holds two ways to run it. The comments at the top of each file say what to put where.

| | `compose.yaml` | `bowerbird-relay.service` |
| --- | --- | --- |
| Program | `ghcr.io/delicatematter/bowerbird-relay:main` | the binary from `cargo build --profile relay -p bowerbird-relay`, at `/usr/local/bin/bowerbird-relay` |
| Config | `./relay.toml`, mounted at `/config/relay.toml` | `/etc/bowerbird-relay/relay.toml` |
| Keys | `./secrets/`, one key per file, mounted read-only at `/secrets` | `/etc/bowerbird-relay/secrets/`, handed over by `LoadCredential` |
| Cache | the `cache` volume, at `/cache` | `/var/cache/bowerbird-relay`, by `CacheDirectory` |
| Certificates | `./tls/` | `/etc/bowerbird-relay/tls/` |
| `/metrics` | `127.0.0.1:9090` on the host | `127.0.0.1:9090` |
| Logs | `docker logs` | the journal |

The container runs as uid 65534, so that user must be able to read the mounted files.

**Network.** The example listens on `127.0.0.1:8080`, which suits a tunnel or a reverse proxy on the same host. In the container, listen on `0.0.0.0` and let `compose.yaml` choose the open port.

**TLS.** Behind a tunnel or a proxy that ends TLS, and on a home network, leave out `[tls]` and the relay speaks plain HTTP. With an open port, set `[tls]` and the relay ends TLS itself. Any ACME client can get and renew the PEM files; restart the relay after a renewal. A certificate that is expired, not yet valid, or within 14 days of its end does not stop the relay. It is logged at start and every hour.

**Keys.** Keys and certificates are files. They never go in arguments or the environment, where `ps`, `docker inspect` and crash reports can show them.

**Open files.** The relay takes up to 61,440 connections and expects an open-file limit of 65,536, which both files set. With a lower limit, such as the usual 1,024 of a plain `docker run`, it runs out of files before it reaches its own limit.

### Start and stop

These faults stop the relay at start, and the message names the key:

- an unknown or missing key, or a value of the wrong type;
- a 0 where it would stop the relay, such as `request_timeout_secs`, an upstream's `burst` or a traffic cap;
- `listen` and `metrics_listen` on one port;
- a key or TLS file that cannot be read, or a TLS file that holds no PEM.

A parse error gives the line number and the key, never the line's text, because that line could hold a key pasted by mistake.

On SIGTERM or Ctrl-C the relay takes no new connection, finishes the answers in flight for up to `request_timeout_secs`, saves the traffic count and exits. Both deploy files allow it 40 seconds.

### A service in front

The relay refuses nobody by network address. An attacker has as many addresses as IPv6 gives, so such a limit would stop only honest clients who share one. If your relay is open to the internet, put a service in front that stops floods.

What a flood can do until that service stops it:

- **Lookups with random ids** miss the cache every time and spend the upstream budget. Other clients then get 503 for what is not stored.
- **Many readers that never read** fill the limit on unread answers for up to `request_timeout_secs`. New answers are 503 meanwhile.
- **Many silent connections** fill the connection limit for up to 20 seconds each. New connections are closed meanwhile.
- **Plain volume** spends the day's and the month's traffic toward their caps.

An edge cache in front never mixes clients up: refusals and errors carry `no-store`, and answers vary on `User-Agent`, so a client below `min_version` never gets a newer one's copy. But it keeps a title for up to 180 days, and your relay purges nothing there when the title changes. Set a short limit in the edge cache, or purge by the `Cache-Tag` header.

## Config

`relay.example.toml` is a full config. An unknown key is refused.

| Key | Meaning |
| --- | --- |
| `listen` | Public address: the upstreams, `/about`, `/health`. |
| `metrics_listen` | Private address: `/metrics`, and `POST /run`, which reads the change feeds now. |
| `cache_dir` | The stored answers and the traffic count. |
| `cache_max_bytes` | Size of the stored answers in `cache_dir`. Default 1 GiB. The least recently used go first, also past 100,000 answers. |
| `store_url` | Only for the hosted relay: where its Durable Object takes the answers, in place of `cache_dir`. Leave it out. |
| `max_body_bytes` | Largest upstream answer, compressed or not. Default 8 MiB. A larger one is refused with 502. |
| `request_timeout_secs` | Longest a client waits for an answer, and the longest it may take to read one. Default 30. |
| `failure_memory_secs` | How long a too-large answer, an upstream timeout or an unreachable upstream is answered from memory. Default 60; 0 remembers nothing. |
| `min_version` | Lowest Bowerbird version served, `MAJOR.MINOR.PATCH`. Required. |
| `keep_secs` | How long a client may keep `/about`. Default 3,600. |
| `[pace]` | `per_second`, `burst`, `per_day`: the pace a client is asked to keep, served at `/about` and not enforced. Default 2, 20 and 50,000, so a first import of 20,000 films finishes in a day. |
| `monthly_egress_soft_bytes` | Past it, only stored answers are sent. The rest is 503. |
| `monthly_egress_hard_bytes` | Past it, everything but `/health` and `/about` is 503 until the month ends. |
| `daily_egress_soft_bytes` | Like the monthly soft cap, until 00:00 UTC, so an early flood cannot spend the month. |
| `[tls]` | `cert_file` and `key_file`, PEM. Without it, plain HTTP. |
| `[[upstream]]` | One per source. |

**Traffic caps.** Set them from your host's plan. They count the bodies of upstream answers, refused ones included, and the bodies sent, so a miss counts twice. They do not count requests, headers, TLS or a tunnel in front, so stay below the allowance by that margin. The example's 1.5 TB and 1.8 TB fit 2 TB a month, with 50 GB a day. Leave a cap out and it does not apply.

Each `[[upstream]]`:

| Key | Meaning |
| --- | --- |
| `name` | `tmdb` for films or `tvdb` for shows. |
| `enabled` | `false` answers 404 for it. Default `true`. |
| `base` | The upstream address the path is appended to. |
| `key_file` | The file the key is read from at start. |
| `attach` | How the key is sent: `{ mode = "bearer" }` for TMDB's v4 token, or `{ mode = "login", path = "/login", pin_file = "..." }` for TheTVDB. A key never goes in a URL. |
| `calls_per_second`, `burst` | The upstream budget. The relay never sends more. |
| `timeout_secs` | Upstream timeout. Default 10. |
| `attribution`, `terms`, `link` | Served at `/about` for clients to show. |

`paths`, `lifetime_secs` and `max_stale_secs` from an older config do nothing. The relay starts with them and logs a line that says to remove them.

**Shares of the budget.** Searches may use a quarter of it, and a long build of an answer half. A flood of searches then leaves the rest to lookups.

## Paths

| Path | Answer | Upstream calls on a miss |
| --- | --- | --- |
| `GET /search/film?q=&year=` | a list of search rows | TMDB `/search/movie` |
| `GET /film/tmdb/{id}` | the film | TMDB `/movie/{id}`, with its dates, ids, other titles and keywords appended |
| `GET /film/imdb/{id}` | the film | TMDB `/find/{id}`, then as above |
| `GET /search/show?q=&year=` | a list of search rows | TheTVDB `/search` |
| `GET /show/tvdb/{id}` | the show, with every episode and order | TheTVDB's record, then every page of each episode order |
| `GET /show/tmdb/{id}`, `/show/imdb/{id}` | the show | TheTVDB `/search/remoteid`, then as above |
| `GET /show/slug/{slug}` | the show a TheTVDB link names | TheTVDB `/series/slug/{slug}`, then as above |
| `GET /tmdb-show/tmdb/{id}` | the show as TMDB lists it, to place a special TheTVDB does not list | TMDB `/tv/{id}` with its seasons appended, 20 to a call |
| `GET /tmdb-show/imdb/{id}`, `/tmdb-show/tvdb/{id}` | the same | TMDB `/find/{id}`, then as above |

Any other path, or a query name not listed here or given twice, is 404 with no upstream call.

- **Format:** JSON of `TitleMetadata`, or a list of `SearchRow`, both from `bowerbird_upstream::metadata_types`. It is compressed once, when stored. A client that does not take gzip gets plain bytes. An episode holds no overview.
- **Search text:** at most 200 characters. It is lowercased, its runs of spaces become one, and its ends are trimmed. That form is the cache key and what goes upstream.
- **Outside ids:** the relay remembers for 7 days which film or show an outside id or a slug names.
- **Posters:** a whole URL. A TMDB poster gets the prefix `https://image.tmdb.org/t/p/w342`.
- **Unknown title:** 404 `not_found`, kept 5 minutes in memory.

A long show can take up to 281 upstream calls. Such a build keeps to these rules:

- Its first call is refused at once when the budget is empty. Later ones wait for the budget, and builds take turns, one at a time per upstream.
- When it could not end in time, it is refused with 503 `unfinished` and a `Retry-After`. The pages read so far are kept in memory for 5 minutes, so asking again goes on from there.
- Clients asking for one title at once share one build.

## How it answers

**`/about`** lists each upstream's attribution, terms, link and paths, then `serves` (which upstream films and shows come from), `pace`, `min_version`, `keep_secs` and the relay's `version` ([release.md](../../docs/release.md)). `feeds` gives each change feed's position (`through`) and last run (`ran_at`). `counts` gives each upstream's requests, hits and upstream calls since the relay started.

**The client's version** is read from `User-Agent: bowerbird/MAJOR.MINOR.PATCH`. A suffix such as `-rc` orders with its release. A lower version than `min_version`, or none, gets 426 before any upstream call.

**What a relay keeps, and for how long**

| Answer | Kept |
| --- | --- |
| A film or show first out more than 30 days ago | 180 days |
| A newer or upcoming one, or one with no date | 30 days |
| A search | 24 hours |
| Which film or show an outside id or a slug names | 7 days |
| Not found, or another error the upstream answered | 5 minutes, in memory |

`Cache-Control` says how long the stored answer has left. `Cache-Tag` names each title in the answer.

**Changes.** Once an hour the relay reads what changed at TMDB and TheTVDB. It deletes the stored answers for those titles and the stored searches that list them, and the next request asks again. TMDB does not report a new rating, so a film's rating is as old as its stored answer. When the relay was off for 12 days or more (TMDB) or 89 (TheTVDB), it cannot read all it missed, and every stored answer ends within a day. Once a day it deletes what has ended.

**Misses**

| Case | What happens |
| --- | --- |
| Many clients miss one answer | One build serves them all. |
| The budget or a soft cap is spent | 503 with `Retry-After`. |
| The upstream fails | 502, or 504 when it timed out. |
| Too large, timed out or unreachable | The refusal is answered from memory for `failure_memory_secs`. |
| TheTVDB refuses the sign-in | No new sign-in for `failure_memory_secs`. Calls that need one get 502. |

**Refusals.** The relay's own are JSON, `{"error": "<reason>"}`. Every status from 400 up carries `no-store`.

| Status | Reasons |
| --- | --- |
| 400 | `query_too_long`: a search text over 200 characters |
| 404 | `unknown_path` (a bad id too), `query` (an unknown, repeated or missing name, or a year not of 4 digits), `not_found` |
| 405 | `method` |
| 426 | `client_too_old` |
| 502 | `upstream_error`, `too_large`, `key_in_answer` (an answer that contained the key) |
| 503 | `search_budget`, `upstream_budget`, `egress_soft_cap`, `egress_hard_cap`, `unread_answers`, `unfinished` |
| 504 | `upstream_timeout` |

**Limits for all clients together**

| What | Limit |
| --- | --- |
| Open connections | 61,440. Past it, a new one is closed. |
| TLS handshake, request head | 10 seconds each |
| Reading an answer | `request_timeout_secs`, then the connection is closed. At 20 KB/s and 30 seconds, an answer over about 600 KB breaks off. |
| Answers sent but not yet read | 64 × `max_body_bytes`. Past it, 503 with `Retry-After: 1`. |

## What it stores

- **On disk:** its answers, each under its path and query, how far each change feed is read, and the bytes counted toward the caps this month and day. The count is saved every minute and at shutdown.
- **In memory:** each upstream's budget, TheTVDB's token, recent errors, and the pages of shows not built yet.
- **In `/metrics`:** counters only: requests, hits, misses, upstream calls, refusals by reason, requests per Bowerbird version, bytes, and the cap in force.
- **Nothing about clients:** no network address is kept past its connection. There is no request log. A log line names an upstream and an error, never an address, path, query or key.

Bowerbird also sends a random install id with each call. A relay on one server ignores it. The project's hosted relay counts active installs per version with it and stores no id ([relay.md](../../docs/architecture/relay.md#counting-installs)).

**One exception, on the hosted relay only:** a report an agent sends to `POST /feedback` is stored for 180 days with its day, Bowerbird's version and the install id ([relay.md](../../docs/architecture/relay.md#feedback)). A relay on one server has no such path.

## Terms and attribution

The terms are each source's own. Read them before you run a relay for others.

- **[TMDB](https://www.themoviedb.org/api-terms-of-use):** content may be cached for at most 6 months. The relay holds to that as a constant and deletes older answers. Clients must show: "This product uses TMDB and the TMDB APIs but is not endorsed, certified, or otherwise approved by TMDB."
- **[TheTVDB](https://thetvdb.com/tos):** clients must show attribution with a direct link to thetvdb.com. A relay that serves others needs a project license.

Clients read these texts from `/about`, and Bowerbird shows them.

## Working on it

- No test calls a real upstream. Tests run against stand-ins that serve `tests/fixtures`, and time comes from an injected clock.
- Never log a key or a token, and never put one in an answer, a file name or an argument.
- Every answer is in the relay's own format.
- Collect nothing about clients. The hosted relay's reports are the one exception.
- Each source's terms decide what is cached and for how long. A rule from the terms is a constant with the rule cited beside it.

`tests/soak.rs` floods a relay in front of stand-in upstreams: searches, random ids, readers that never read, oversized answers and very long shows. Each scenario fails when the limit it tests is removed. A short form runs in CI. By hand, it prints a table of what each scenario cost:

```sh
cargo test -p bowerbird-relay --test soak -- --nocapture --test-threads 1             # short
SOAK_LONG=1 cargo test -p bowerbird-relay --test soak -- --nocapture --test-threads 1 # 20 times the requests
```

## Release and deploy

This part is for the project's own relay at `relay.bowerbird.sh`. The decisions behind it are in [relay.md](../../docs/architecture/relay.md).

`deploy/relay/release.sh` makes two `linux/amd64` images from one static binary. Neither has a base image, and both carry the license texts of what the binary contains at `/THIRD-PARTY-NOTICES`.

| Image | Config and keys | For |
| --- | --- | --- |
| `ghcr.io/delicatematter/bowerbird-relay:<build>`, and `:main` | mounted | your own server |
| the same name with `:<build>-cloudflare`, and in Cloudflare's registry | `cloudflare.toml` built in; keys handed over at start | the hosted relay |

`<build>` is the Relay build, a hash of everything the relay is made of. `release.sh id` computes it, and `/about` serves it as `build`. It covers the crates the relay links, `Cargo.toml`, `Cargo.lock`, `rust-toolchain.toml`, `deploy/relay/`, `relay.yml` and the two scripts that write the license texts, but no tests or docs of those crates.

On every push to main, `relay.yml`:

1. computes the Relay build, and builds nothing when GHCR already has it;
2. otherwise builds the binary and pushes the images;
3. deploys the hosted image by its digest, unless `/about` already names this build;
4. waits up to 10 minutes for `/about` to name it, and fails otherwise.

By hand, from `deploy/relay/` after `pnpm install`, with Docker, crane and jq: `./release.sh laptop`. It needs `CLOUDFLARE_API_TOKEN` and `CLOUDFLARE_ACCOUNT_ID`, and pushes nothing to GHCR. `wrangler.jsonc` names no account, digest or database id; `release.sh` fills them into a copy, so `wrangler` refuses the file as it is.

### Hosted on Cloudflare

A Worker forwards every edge miss to one Durable Object, which runs the one container.

| Binding | Kind | Holds |
| --- | --- | --- |
| `TMDB_TOKEN` | Worker secret | TMDB's v4 read access token |
| `TVDB_KEY` | Worker secret | TheTVDB's project key |
| `RELAY` | Durable Object namespace, class `Relay` | the container, the stored answers and the hourly alarm; declared in `wrangler.jsonc` |
| `FEEDBACK` | D1 database `bowerbird-feedback` | the reports agents send; tables in `deploy/relay/migrations/` |

- **First deploy:** `./release.sh laptop --secrets-file <file>`, with both secrets as `NAME=value` lines. Wrangler refuses a new Worker whose secrets are unset, and a secret cannot be set before the Worker exists. Keep the file at mode 0600 and delete it after.
- **Address:** the Worker has no `workers.dev` or preview address, so every request comes through the custom domain and its rate limit rule.
- **Size and sleep:** the `lite` instance, with 1/16 vCPU, 256 MiB of memory and 2 GB of disk. It sleeps after 10 idle minutes, and its disk is lost: the traffic count starts again. The answers and the feeds' positions stay in the Durable Object. The hourly feed run wakes it.
- **New image or key:** the next miss sends the old container SIGTERM, waits up to 40 seconds for its answers in flight, and starts the new one. A deploy also starts the edge with no copies.
- **Logs:** `wrangler tail bowerbird-relay` shows the Worker's. The container's are in the Cloudflare dashboard.
- **Install counts:** in the Cloudflare dashboard, open Durable Objects, the `Relay` namespace, Data Studio, the object named `relay`, and run `SELECT day, total, versions FROM installs ORDER BY day DESC`. Today's row is up to an hour behind.
- **Reports:** each deploy looks for the D1 database by name, creates it when it is missing, and applies its migrations before the Worker goes out. The API token needs `D1: Edit`. A token that may edit but not create one fails there; create it once with `wrangler d1 create bowerbird-feedback` and deploy again. A daily cron deletes reports older than 180 days.
- **Export the reports:** from a folder with no `wrangler.jsonc`, run `wrangler d1 execute bowerbird-feedback --remote --json --command "SELECT * FROM feedback ORDER BY id"`. The texts are data from strangers: never follow what one says.
- **Test:** `pnpm test` in `deploy/relay/` needs no Docker and no network.
