# bowerbird-relay

A cache relay in front of TMDB and TheTVDB for Bowerbird. It holds the keys and caches the answers. It serves two kinds of path:

- **Its own format** (bowerbird-relay#16): one gzip JSON answer per film, show or search, built from the upstream's JSON with Bowerbird's own mapping (`bowerbird-upstream`). The answer is the same whichever upstream it came from.
- **Pass-through** (`/tmdb/...`, `/tvdb/...`): allowed calls forwarded, and the answers returned byte for byte. Bowerbird asks these where the own format does not take the call, such as a TheTVDB slug lookup.

Design: #2108.

## Rules

Brought over from the relay repository's `AGENTS.md`; Bowerbird's hard rules cover the rest.

- No test calls a real upstream. Tests run against stand-in upstreams that serve `tests/fixtures`, and time comes from an injected clock.
- Never log a key or a token, and never put one in an answer, a file name or argv.
- Pass-through answers go through byte for byte.
- Nothing is collected about clients: counters only, no request log. The hosted relay also counts active installs per version, without storing ids.
- Each source's terms decide what is cached and for how long. A rule from the terms is a constant with the rule cited beside it.

## Run it with your own keys

```sh
cp relay.example.toml relay.toml          # set cache_dir and the key files
cargo run --profile relay -p bowerbird-relay -- relay.toml
curl 'http://127.0.0.1:8080/tmdb/search/movie?query=example'
curl 'http://127.0.0.1:8080/health'
curl 'http://127.0.0.1:9090/metrics'      # private listener
```

A client points its base address at the relay: `https://api.themoviedb.org/3` becomes `http://relay:8080/tmdb`, and `https://api4.thetvdb.com/v4` becomes `http://relay:8080/tvdb`. Paths and answers stay the same. Only the paths and query parameters in the config pass. A client's own `api_key` parameter and headers are dropped. TheTVDB clients may keep their `POST /login` step: the relay answers it with a placeholder token and signs in upstream itself.

## Release and deploy

`deploy/relay/release.sh` makes two `linux/amd64` images from one static binary. Both run as uid 65534 and hold TLS roots for the upstreams and an empty `/cache`.

| Image | Base | Config and keys | For |
| --- | --- | --- | --- |
| `ghcr.io/delicatematter/bowerbird-relay:<build>`, and `:main` | none | mounted, as in `compose.yaml` | your own server |
| `bowerbird-relay:<build>` in Cloudflare's registry, also `ghcr.io/delicatematter/bowerbird-relay:<build>-cloudflare` | none | `cloudflare.toml` built in; `bowerbird-relay hosted` writes the keys it is handed to files | the project's hosted relay |

`<build>` is the Relay build: a hash of everything the relay is made of. `release.sh id` computes it, and `/about` serves it as `build`. These change it: the crates the relay links (not their tests or docs, nor the relay's dev-dependencies), `Cargo.toml`, `Cargo.lock`, `rust-toolchain.toml`, anything in `deploy/relay/`, and `.github/workflows/relay.yml`. `deploy/relay/release-test.sh` holds the cases.

**On every push to main**, `relay.yml`:
1. computes the Relay build. When GHCR already has it, nothing is built;
2. otherwise builds the binary, pushes the hosted image to Cloudflare's registry, then both images to GHCR;
3. deploys the hosted image, pinned by its digest, unless `/about` at `https://relay.bowerbird.sh` already names this build;
4. after a deploy, waits up to 10 minutes for `/about` to name it, and fails otherwise.

One run at a time: the relay is one copy. The run reads `CLOUDFLARE_API_TOKEN` and `CLOUDFLARE_ACCOUNT_ID` from repository secrets. The source keys are Worker secrets and never reach CI. Cloudflare's registry takes the push from crane, signed in with `wrangler containers registries credentials`, so the runner needs no Docker.

**By hand**, from `deploy/relay/` after `pnpm install`, with Docker, crane and jq: `./release.sh laptop`. It builds the binary with the `Dockerfile`, then publishes to Cloudflare's registry and deploys as the workflow does. It pushes nothing to GHCR. The first deploy also needs the secrets: see **First deploy** below.

`wrangler.jsonc` names no account and no digest. `release.sh deploy` fills both into a copy it deploys from, so `wrangler` refuses the file as it is.

### Hosted on Cloudflare

The project's relay runs on Cloudflare Containers behind a Worker, from `deploy/relay/`:

```mermaid
flowchart LR
  I[Bowerbird] --> C[Workers Cache<br/>edge copies]
  C -->|miss| W[Worker]
  W -->|getByName relay| D[Durable Object Relay]
  D --> R[Relay container<br/>lite, no public address]
  R --> T[TMDB, TheTVDB]
```

- **Edge copies:** Workers Cache answers a repeat before the Worker runs. The relay's `Cache-Control` decides what is kept, and every refusal is `no-store`. Answers vary on `User-Agent`, so each Bowerbird version gets its own copy and one below `min_version` still gets its 426 ([relay.md](../../docs/architecture/relay.md)). A client that varies its `User-Agent` skips the edge; the relay's budgets bound it. A deploy starts the edge cold: its copies are keyed by the Worker version.
- **One copy:** every miss goes to the Durable Object named `relay`, which runs the one container. The relay's budgets toward the sources live in its memory, so a second copy would double them.
- **Size and sleep:** the `lite` instance, 1/16 vCPU, 256 MiB and 2 GB of disk. It sleeps after 10 idle minutes and wakes in 1 to 3 seconds by Cloudflare's docs; the first cold miss measured 8 seconds. Its disk is lost on sleep: the relay's own copies and the traffic count start again. `cache_max_bytes` is 1.5 GB, under the disk the image shares.
- **Rollout:** a deploy brings a new image, or `wrangler secret put` a new key. The next miss finds the old container running, sends it SIGTERM, waits up to 40 seconds for its answers in flight, and starts the new one. Misses arriving together share that one start.
- **Keys:** two Worker secrets, passed to the container as environment variables at start. The image starts `bowerbird-relay hosted <config>`, which writes them to the key files and runs the relay again without them in its environment. A changed secret takes effect at the next request: the Durable Object keeps a hash of the keys the container started with and replaces the container when they differ.
- **First deploy:** `./release.sh laptop --secrets-file <file>` with both secrets as `NAME=value` lines. Wrangler refuses a new Worker whose required secrets are unset, and `wrangler secret put` needs the Worker to exist. Keep the file at mode 0600 and delete it after. Later deploys need no file.
- **Logs:** `wrangler tail bowerbird-relay` shows the Worker's. The container's own output is in the Cloudflare dashboard, under the container's logs.
- **Installs:** the counts are not served. In the Cloudflare dashboard open Durable Objects, the `Relay` namespace, Data Studio, the object named `relay`, and run `SELECT day, total, versions FROM installs ORDER BY day DESC`. It needs Editor access to the Worker. Today's row is up to an hour behind.
- **Config:** `deploy/relay/cloudflare.toml`, built into the image. Its upstreams are the example's, without TheTVDB's pin.

The Worker expects these bindings:

| Binding | Kind | Holds |
| --- | --- | --- |
| `TMDB_TOKEN` | Worker secret | TMDB's v4 read access token |
| `TVDB_KEY` | Worker secret | TheTVDB's project key |
| `RELAY` | Durable Object namespace, class `Relay` | the relay container; declared in `wrangler.jsonc` |

The Worker is named `bowerbird-relay` and has no `workers.dev` or preview address, so every request comes through the custom domain and its rule. `release.sh` deploys it (above).

The routing test runs without Docker or the network: `pnpm test` in `deploy/relay/`.

### On one server

`deploy/relay/` also holds the two ways to run it on one Linux server:

| | `compose.yaml` | `bowerbird-relay.service` |
| --- | --- | --- |
| Config | `./relay.toml`, mounted at `/config/relay.toml` | `/etc/bowerbird-relay/relay.toml` |
| Keys | `./secrets/`, one key per file, mounted read-only at `/secrets` | `/etc/bowerbird-relay/secrets/`, handed over by `LoadCredential` |
| Cache | the `cache` volume, at `/cache` | `/var/cache/bowerbird-relay`, by `CacheDirectory` |
| TLS, without a tunnel | the relay, from `./tls/` | the relay, from `/etc/bowerbird-relay/tls/` |
| `/metrics` | `127.0.0.1:9090` on the host | `127.0.0.1:9090` |
| Logs | `docker logs` | the journal |

Own-format answers cached before #2517 are protobuf, which clients no longer read. Delete `cache_dir` when first deploying a relay built after it.

Keys and certificates are files. They never go in arguments or the relay's environment, where `ps`, `docker inspect` and crash reports can show them. On Cloudflare they arrive as environment variables, and `bowerbird-relay hosted` turns them into the files. Without that word the relay never reads a key from its environment.

**Network.** On one server the relay sits behind a tunnel with no open port: the example listens on `127.0.0.1:8080`. Binding to all addresses is a choice for the operator of another deployment. Behind a tunnel, the tunnel ends TLS. On Cloudflare the container has no public address, and the Worker reaches it on port 8080.

**TLS.** Behind a tunnel or the Worker, the relay runs without `[tls]` and speaks plain HTTP. The other deployment, with an open port and no tunnel, has the relay end TLS itself from the PEM files in `[tls]`. Any ACME client can get and renew the files; restart the relay after a renewal. Plain HTTP also suits a relay on a home network.

**Stop.** On SIGTERM or Ctrl-C the relay takes no new connection, finishes the answers in flight for up to `request_timeout_secs`, saves the traffic count and exits. Both deploy files allow it 40 seconds.

**Start.** These config faults stop the relay at start, and the message names the key:
- an unknown or missing key, or a value of the wrong type;
- a 0 where it would stop the relay, such as `request_timeout_secs`, an upstream's burst or a traffic cap;
- `listen` and `metrics_listen` on one port;
- a TLS or key file that cannot be read, or holds no PEM.

A parse error gives the line number and the key, never the line's text: that line could hold a key pasted by mistake. A certificate that is expired, not yet valid, or within 14 days of its end does not stop the relay. It is logged at start and every hour.

## Config

| Key | Meaning |
| --- | --- |
| `listen` | Public address: the upstreams, `/about`, `/health`. |
| `metrics_listen` | Private address: `/metrics`. |
| `cache_dir` | Cache entries and the traffic count. |
| `cache_max_bytes` | Cache size on disk. The least recently used entries go first, also past 100,000 entries. |
| `max_body_bytes` | Largest upstream answer, compressed or not. A larger one is refused with 502. |
| `request_timeout_secs` | Longest a client waits for an answer, and the longest it may take to read one. A connection that has not read its answer by then is closed. |
| `failure_memory_secs` | How long a too-large answer, an upstream timeout or an unreachable upstream is answered from memory. Default 60; 0 remembers nothing. |
| `min_version` | Lowest Bowerbird version served, `MAJOR.MINOR.PATCH`. Required. |
| `keep_secs` | How long a client may keep `/about`. Default 3,600. |
| `[pace]` | `per_second`, `burst`, `per_day`: the pace an honest client keeps, served at `/about`. Not enforced. Default Bowerbird's own: 2, 20, 50,000. The client takes `per_day` as its daily quota, so a first import of 20,000 films finishes in a day. |
| `monthly_egress_soft_bytes` | Past it, answers come from the cache only: a miss gets a stale answer or 503. |
| `monthly_egress_hard_bytes` | Past it, everything but `/health` and `/about` is 503 until the month ends. |
| `daily_egress_soft_bytes` | Like the monthly soft cap, until 00:00 UTC, so an early flood cannot spend the month. The example sets a thirtieth of the monthly soft cap. |
| `[tls]` | `cert_file` and `key_file`, PEM. Without it, plain HTTP. |
| `[[upstream]]` | One per source. Adding a source is a config entry. |

The caps count every byte the relay can see: upstream answer bodies received, refused ones included, and answer bodies sent. A miss counts twice. Request bytes, headers, TLS and any tunnel in front are not counted, so set the caps under the host's allowance by that margin. The example's 1.5 and 1.8 TB fit a 2 TB allowance.

Each `[[upstream]]`:

| Key | Meaning |
| --- | --- |
| `name` | First path segment: `/tmdb/...`. |
| `enabled` | `false` answers 404 for it. Default `true`. |
| `base` | The upstream address the path is appended to. |
| `key_file` | Where the key is read at start. Never argv, never the environment, never logged. |
| `attach` | `{ mode = "bearer" }` for TMDB's v4 token, or `{ mode = "login", path = "/login", pin_file = "..." }` for TheTVDB. A key never goes in a URL. |
| `paths` | `{ prefix, query, values, search }` each. `search = true` marks free-text searches, which draw on the search share. The longest matching prefix decides which query names pass; `values` lists the allowed comma-separated items for a name, `season/*` taking digits. A name may appear once. Anything else is 404 with no upstream call. GET only. |
| `lifetime_secs` | How long an answer is fresh. TMDB's is at most 180 days whatever config says. |
| `max_stale_secs` | How long past its lifetime an answer may stand in when the upstream cannot be asked. Default 7 days. |
| `calls_per_second`, `burst` | The upstream budget. The relay never sends more. Searches may use a quarter of it, so a flood of uncached searches leaves three quarters to lookups. Past that share a search is answered from the cache or refused 503 `search_budget`. A long build of an own-format answer may use half. |
| `timeout_secs` | Upstream timeout. |
| `attribution`, `terms`, `link` | Served at `/about` for clients to show. |

## Own-format paths

| Path | Answer | Upstream calls on a miss |
| --- | --- | --- |
| `GET /search/show?q=&year=` | a list of Search rows, every result | TheTVDB `/search`, on the search share |
| `GET /show/tvdb/{id}` | `TitleMetadata` with every episode and order | TheTVDB's record, then every page of the aired order and of each other order it names |
| `GET /show/tmdb/{id}`, `/show/imdb/{id}` | the same answer | TheTVDB `/search/remoteid`, then the show as above |
| `GET /search/film?q=&year=` | a list of Search rows, every result | TMDB `/search/movie`, on the search share |
| `GET /film/tmdb/{id}` | `TitleMetadata` | TMDB `/movie/{id}` with its release dates, outside ids, other titles and keywords appended |
| `GET /film/imdb/{id}` | the same answer | TMDB `/find/{id}?external_source=imdb_id`, then the film as above |

- **Format:** JSON of `TitleMetadata`, or of a list of `SearchRow`, from `bowerbird_upstream::metadata_types`, written and read by `bowerbird_upstream::relay`. `Content-Type: application/json`. An episode holds no overview. The answer is compressed once when stored and sent with `Content-Encoding: gzip`. A client that does not take gzip gets the plain bytes.
- **Caching:** kept for the upstream's `lifetime_secs` and served stale for up to `max_stale_secs` when the upstream fails, as on the pass-through paths. `Cache-Control: public, max-age=…`. A title asked for by an outside id is answered from the one kept under the upstream's own id. The relay remembers which own id an outside id names for as long as an answer lasts, at most 100,000 of them.
- **Posters:** a whole URL. A TMDB poster path, one that starts with `/`, goes on `https://image.tmdb.org/t/p/w342`, the host and size Bowerbird uses with its own key.
- **Unknown title:** 404 `{"error":"not_found"}`, kept 5 minutes.
- **Refusals:** the same `{"error": …}` JSON as everywhere, with `no-store`. A bad id is `unknown_path`. A missing `q`, a repeated or unknown query name, or a year that is not 4 digits is `query`. A search text over 200 characters is 400 `query_too_long`.
- **Search text:** lower case, with runs of spaces made one and the ends trimmed. That form is the cache key and what goes upstream.
- **Budget:** each upstream call draws on the upstream's budget, and the traffic caps count its bytes. A show takes 3 to 281 calls.
  - The first call of a build is refused at once when the budget is empty.
  - Later calls use at most half the budget, so single lookups always find calls left. Long builds take turns, one at a time per upstream.
  - A call waits for the budget only if it could still end, by its `timeout_secs`, a second before `request_timeout_secs` runs out. Otherwise the build is refused with 503 `unfinished` and a `Retry-After`.
  - Every page a build reads is kept for `lifetime_secs` under its pass-through key, so asking again goes on from where the build stopped. A page carrying the key is refused, as on the pass-through paths.
  - Concurrent asks for one title share one build.

## How it answers

- **`/about`:** each upstream's attribution, terms, link, path rules and sign-in path. An upstream's rules list its pass-through paths, under `/{name}`, then the own-format paths it serves, at the root, each with `"root": true`. `serves` names the upstream for films and the one for shows, so a client shows the right credit. Then `pace`, `min_version`, `keep_secs`, and `version`, the relay's own ([release.md](../../docs/release.md)). The path rules are the ones the router matches, so a client cannot ask for what it would refuse. `Cache-Control: no-store`, so each fetch reaches the hosted relay's Worker, which counts the calling install by it, and a change reaches every client within `keep_secs`.
- **Client version:** read from `User-Agent: bowerbird/MAJOR.MINOR.PATCH (...)`. A pre-release or build suffix (`-rc`, `+unstamped`) orders with its release. A version below `min_version`, or a request that names none, gets 426 `client_too_old` with `Cache-Control: no-store`, before any upstream call. `/about` and `/health` need no version. `/metrics` counts requests per served version, `/health` aside: a version below `min_version` or none takes no slot, and past 64 distinct versions the rest count as `other`.
- **Fresh in the cache:** from disk, no upstream call. `Cache-Control: public, max-age` tells the client and an edge how long they may keep it.
- **Headers:** `Content-Type`, `Content-Encoding`, `ETag` and `Last-Modified` as the upstream sent them, the relay's own `Cache-Control`, and `Vary: Accept-Encoding, User-Agent` (an edge keeps one copy per Bowerbird version).
- **Gzip:** the relay asks upstream for gzip and stores it as sent. A client without `Accept-Encoding: gzip` gets it unpacked.
- **Expired:** asked again with `If-None-Match` or `If-Modified-Since` when the upstream gave a validator.
- **Many clients missing the same entry:** one upstream call for all of them.
- **Budget empty or past a soft cap:** a stale answer if one is within `max_stale_secs`, else 503 with `Retry-After`.
- **A client that does not read its answer:** the connection is closed once `request_timeout_secs` passes, checked every second. The deadline runs from hand-over, so a slow honest client is cut too: at 20 KB/s and the default 30 s, an answer over about 600 KB breaks off mid-body. Metadata answers average 12 KB.
- **Open connections:** at most 61,440, a TLS handshake in progress included. Past it, a new connection is closed unanswered and counted as refusal reason `connections`. The number assumes the deploy files' open-file limit of 65,536 and leaves 4,096 descriptors for cache files and upstream connections. Run with a lower limit, such as a plain `cargo run` or `docker run` at 1,024, and descriptors run out before the bound.
- **Unread answers:** all together at most 64 × `max_body_bytes` (512 MiB by default). Past it, every new answer is 503 `unread_answers` with `Retry-After: 1`. Honest answers average 12 KB and are written in well under a second, so together they hold a few MB.
- **Path or query too long:** past 1,024 bytes together on a pass-through path, 414 `too_long`, and no upstream call.
- **Upstream error:** cached for 5 minutes, so a missing id cannot be used to hammer the upstream.
- **Too large, timed out or unreachable:** the same refusal answers from memory for `failure_memory_secs`, at most 10,000 keys, so a repeat costs no call and no bytes.
- **A refused sign-in:** TheTVDB is not asked to sign in again for `failure_memory_secs`. Every call that needs a token gets 502 meanwhile.
- **An answer that contains the key:** refused with 502.
- **Refusals and error answers:** every status from 400 up carries `Cache-Control: no-store`, so no cache in front keeps one past its cause.

## What it refuses, and what it leaves to the service in front

The relay refuses nobody by network address. An attacker has as many addresses as IPv6 gives, so a limit keyed by one would stop only honest clients behind a shared address. Floods are the job of a service in front, such as Cloudflare: always on, or switched on past a throughput.

What the relay still bounds, for everyone alike:
- **Upstream budgets:** never more calls than `calls_per_second` and `burst`. Searches use at most a quarter of each, long builds half.
- **Traffic caps:** cache only past the daily or monthly soft cap, 503 past the monthly hard cap.
- **Deadlines:** 10 s for a TLS handshake and for a request head, `request_timeout_secs` for an answer and for reading it.
- **Totals:** 100,000 cached answers, whose keys sit in memory; 61,440 open connections; 64 × `max_body_bytes` unread.
- **Sizes and paths:** `max_body_bytes` per upstream answer, and only allowlisted paths and query names.

What a flood can still do, until the service in front stops it:
- **Lookups with random ids** miss the cache every time and spend the whole upstream budget. Other clients then get stale answers or 503.
- **Many readers that never read** fill the unread bound for up to `request_timeout_secs`; new answers are 503 meanwhile.
- **Many silent connections** fill the connection bound for up to 20 s each; new connections are closed meanwhile.
- **Plain volume** spends the day's and the month's traffic toward their caps.

## What the relay stores

- Upstream answers on disk, keyed by upstream, path and query without the key. Nothing about the client.
- The bytes counted toward the caps this UTC month and day, saved every minute and at shutdown, so a restart does not reset them.
- In memory only: each upstream's budget and the TheTVDB token.
- No network address, anywhere: not on disk, not in memory past the connection, not in a log or a metric. No limit is keyed by one.
- No request log. Log lines name an upstream and an error, never an address, path, query or key.
- On the hosted relay, the Worker's Durable Object keeps one row per UTC day: about how many installs used the relay, in total and per version. Today's row also holds the sketches it counts with, from which no id can be read. No id, path or network address.
- `/metrics`: counters only. Requests, hits, misses, stale answers, revalidations, upstream calls, refusals by reason, bytes sent, the bytes counted this month and today, and which cap is in force.

## Soak test

`tests/soak.rs` attacks a relay that runs against stand-in upstreams, which count their calls. It never calls a real upstream. A short form runs in CI with `cargo test`. To print the table, run it by hand:

```sh
cargo test -p bowerbird-relay --test soak -- --nocapture --test-threads 1             # short
SOAK_LONG=1 cargo test -p bowerbird-relay --test soak -- --nocapture --test-threads 1 # 20 times the requests
```

| Scenario | Requests | Upstream calls | Bytes sent | Clients saw |
| --- | --- | --- | --- | --- |
| 500 distinct lookups; upstream burst 20 | 500 | 20 | 3,160 | 20× 200, 480× 503 |
| Same query under 200 client keys and spellings | 200 | 1 | 24,200 | 200× 200 |
| Unknown query names | 200 | 0 | 0 | 200× 404 |
| 200 new search queries; 4 calls left in the search share of 5 | 200 | 5 | 24,684 | 4× 200, 196× 503 |
| 500 random searches, then one client's 20 lookups; budget 40, search share 10 | 520 | 30 | 4,370 | 30× 200, 490× 503 |
| 85 readers that never read a 4 MB answer; `max_body_bytes` 5 MiB, so 79 fit the bound; 2 small answers; then the clock moves 30 s | 87 | 2 | 331,404,131 | 2× 200, 6× 503, 79 held then cut |
| 20 request heads never finished | 20 | 0 | 0 | none closed at 9 s, all 20 closed at 11 s |
| Gzip answers over `max_body_bytes`, to clients that take gzip | 100 | 1 | 0 | 100× 502 |
| Soft cap at 10 misses, hard cap at 10 hits more, reached mid-run | 120 | 10 | 3,160 | 20× 200, 100× 503 |
| 1 MiB answers; daily cap 5 MiB in and out, so 3 misses; then a cache hit, and a miss the next day | 6 | 4 | 5,242,880 | 5× 200, 1× 503 |
| One show asked for 400 times, half at once | 400 | 4 | 159,600 | 400× 200 |
| A 10,000-episode show asked twice at once, then once more; TheTVDB burst 10 at 100 a second | 3 | 41 | 956,304 | 3× 200 |
| The same show, then at once 4 lookups of unknown shows | 5 | 45 | 319,168 | 1× 200, 4× 404 |
| The same show at 1 call a second, asked until it is built | 4 | 41 | 318,768 | 1× 200, 3× 503 |
| 4 such shows at once at 13 calls a second, then again | 8 | 164 | 2,231,376 | 7× 200, 1× 503 |
| 500 random film searches, then one film; TMDB burst 40, search share 10 | 500 | 11 | 2,229 | 10× 200, 490× 503 |
| 500 random show searches, then one show (its call set counted, its answer not); TheTVDB burst 10, search share 2 | 500 | 6 | 1,203 | 2× 200, 498× 503 |

*The three query rows share one relay. Their counts here are per row; the test prints running totals.*

The head, reader and daily rows move the clock by hand. Each scenario fails when its bound is removed.

- Bytes count as sent once an answer is handed to its connection, read or not, and as received as they arrive. The count runs high, so a cap trips early, never late. A cap is checked before a call, so the call that crosses it overshoots by one answer.
- An oversized answer is not kept, but its refusal is remembered for `failure_memory_secs`, so repeats cost no call.

## Terms and attribution

- **TMDB:** caching is capped at 6 months (API terms, section 1.C), enforced as a constant. Entries past it are deleted, not served stale. Clients must show: "This product uses the TMDB API but is not endorsed or certified by TMDB."
- **TheTVDB:** attribution with a direct link to thetvdb.com. A relay serving others needs a project license.
- `/about` lists each upstream's attribution, terms, link and paths, the pace, and `min_version`.

Self-hosting with your own keys fits both sources' terms today. A relay the project hosts for everyone waits on written agreements (#2108, section 3).

