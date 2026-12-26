# Relay

The relay is a cache in front of TMDB and TheTVDB, so an install needs no key of its own. This note holds the decisions behind the project's hosted relay: where it runs, what it keeps and for how long, how its keys reach it, how it is built and deployed, and what it counts. Read it before you change `deploy/relay/`, `relay.yml`, the relay's store or a header the edge reads. Mistakes here double the calls to a source, serve a stale answer to every install, or show a key.

What the relay answers, and how to run your own, is in [its README](../../crates/bowerbird-relay/README.md). How Bowerbird asks a relay is in [metadata.md](metadata.md#the-relay-as-a-source).

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../diagrams/relay-dark.svg">
  <img src="../diagrams/relay-light.svg" alt="A request from Bowerbird reaches Workers Cache, which answers a repeat at once. A miss goes to the Worker, then to the one Durable Object, which counts the install, removes its id and forwards to the one relay container. The container asks the Durable Object's SQLite for a stored answer, and TMDB or TheTVDB when there is none. Every hour an alarm wakes the container, which reads what changed at both sources. A title that is not in SQLite costs nothing. For one that is, its row and the searches that list it are deleted, and their edge copies are purged. Only then does the feed's position move on, and the next run reads from there. A push to main computes the Relay build. A new build is made and published. When /about does not name the build, it is deployed, and the Durable Object replaces the container.">
</picture>

There is one container, because the budgets toward the sources live in its memory. Workers Cache answers repeats before they reach it. The Durable Object makes sure every miss reaches the same container, and keeps its answers while it sleeps.

## Hosting

### One container, on the Durable Object scheduling policy
**Chose:** the `durable_object` policy. Every miss goes to the Durable Object named `relay`. That object replaces its own container when a deploy brings a new image.
**Over:** the `default` policy with `max_instances = 1` and Cloudflare's rollouts.
**Because:** Cloudflare deprecates `default`, and an application cannot change policy without being replaced. The new policy refuses `max_instances`, so the one name in `deploy/relay/worker/forward.ts` is the only limit. Its test holds it.
**Revisit if:** the Worker ever needs a second name.

### Answers vary on `User-Agent`
**Chose:** `Vary: accept-encoding, user-agent` on every answer.
**Over:** a version check in the Worker.
**Because:** Workers Cache keys on the path and query. Without this, a copy fetched by a current Bowerbird would reach one below `min_version`, which should get a 426. Bowerbird's `User-Agent` is fixed per version, so the cost is one edge copy per version.
**Revisit if:** Bowerbird's `User-Agent` gains a part that differs per install.

## What it keeps

### Answers live in the Durable Object's SQLite
**Chose:** the container reads and writes its answers through its Durable Object, which keeps them in its SQLite. The container keeps the source keys and the budgets, and makes every call to a source.
- The container calls `http://store.relay`. The Worker catches that address on its way out, and nothing else reaches it.
- The relay has one `Store` interface. `ObjectStore` speaks to the Durable Object, `FileStore` to a folder. `store-calls.json` holds one example of each call, and the tests of both sides read it.
- A row is found by its key. No list of rows is loaded.
- A read writes nothing.

**Over:** the container's disk; R2; a list of all rows in the container's memory; a "last asked for" time on each row.
**Because:** the container loses its disk when it sleeps, at a deploy and at a new key. SQLite outlives all three. Cloudflare counts rows written, so a write per read would spend that allowance on traffic.
**Revisit if:** the rows near the 10 GB a Durable Object may hold.

### Every answer is in the relay's own format
**Chose:** one gzipped row per film, show, search, outside id or slug. A source's own pages are never sent or stored. The pages of a show too long for one request wait in memory for 5 minutes.
**Over:** the source's pages, mapped again at each read; forwarding a source's calls as they are.
**Because:** a show is many pages at its source and one small row here. One format means one thing to read, store and purge.
**Revisit if:** the format gains a field that stored rows must have before they end.

### Each kind of answer has one lifetime, set when it is written
**Chose:**

| Answer | Kept |
| --- | --- |
| A film or show first out more than 30 days ago | 180 days |
| A newer or upcoming one, or one with no date | 30 days |
| A search | 24 hours |
| Which film or show an outside id or a slug names | 7 days |
| Not found, or an error the source answered | 5 minutes, in the container's memory |

`Cache-Control` gives the time the row has left, so an edge copy ends with its row. There is no old answer to fall back on: when a source fails and no row is left, the request is refused.
**Over:** a lifetime per source in the config; asking a source whether its answer changed; an old copy sent when the source fails.
**Because:** TMDB's terms allow six months. The change feeds end a row sooner when its title changes. A new title gets its dates, ids and names in its first weeks, so it is asked for again sooner.
**Revisit if:** a source without a change feed is added.

### Change feeds end a stored answer early
**Chose:** once an hour the relay reads what changed: TMDB's `/movie/changes` and `/tv/changes`, and TheTVDB's `/updates`. A changed title with a row loses it, and so does each stored search that lists the title. The next request asks the source. A changed title that is in no row costs nothing.
- The searches are found by reading the titles of every search row. There is no table from title to search, because a search lasts a day and a table would write a row for each result.
- The store knows each show's TheTVDB season and episode ids. A change to one of them ends the show's row.
- TheTVDB gives each change a time, and a row asked for more than 5 minutes after it stays. TMDB gives only a day, so a row for a film on that day's list goes at each run.
- An alarm of the Durable Object starts the run, and wakes the container for it. The next alarm is set before the run, which may take 12 minutes. Cloudflare ends an alarm after 15.
- The run draws on the budget share of long builds, so lookups keep theirs.

**Over:** asking for each changed title at once; a shorter lifetime without feeds.
**Because:** the feeds name thousands of titles that no one asked this relay for.
**Revisit if:** a feed goes away, or names less than what an answer holds.

TMDB's feed does not report a new rating or vote count. A film's rating is as old as its row.

### The feed's position moves on only after the purge
**Chose:** SQLite holds how far each feed is read. That moves on only when every edge copy is purged. A run that fails is read again from the same place.
- Each run reads from 10 minutes before the last one began. TMDB's open day is read again each hour, until noon UTC of the next day, because TMDB does not say in which time zone its days are.
- After a gap longer than a feed reaches back, every row ends within a day and the whole edge is purged. The limits are 12 days for TMDB, which keeps 14, and 89 for TheTVDB, which keeps 90. A first run does the same.
- `/about` serves each feed's position and last run.

**Over:** moving on when the feed is read; a full reload after a gap.
**Because:** a change lost once would stay wrong for up to 180 days. Reading a change twice costs one lookup in SQLite.
**Revisit if:** a source changes how far back its feed goes.

### Edge copies are purged by title
**Chose:** each answer carries a `Cache-Tag` for each title it holds, a search one per result. When a row goes, its tag waits in SQLite until `ctx.cache.purge` reports success. Each minute allows 5 calls of 100 tags. The purge runs in the Worker's default entrypoint.
**Over:** `cache.delete()`; a cap of an hour on edge copies.
**Because:** `cache.delete()` clears one data center. A purge by tag clears all of them. It clears the searches that list the title too. Cloudflare purges only the copies of the entrypoint that calls it.
**Revisit if:** changes wait longer than an hour for their purge.

### Ended rows are deleted once a day
**Chose:** the first run of each UTC day deletes the rows past their end and purges the tags of the titles. An ended search has no copy left to purge.
**Over:** a delete at each read; an alarm per row.
**Because:** a read already skips an ended row, so the delete only frees space.
**Revisit if:** a day of ended searches takes too much space.

### The relay's clock and Bowerbird's are separate
**Chose:** an answer does not say when the relay asked for it. Bowerbird counts a Title's age from its own fetch, however old the relay's row is ([metadata.md](metadata.md#a-relayed-answer-starts-bowerbirds-own-clock)).
**Over:** sending the row's age, and counting from it.
**Because:** they are two caches, and each keeps to its own limit. A Title counted from the row's age would come due early and get the same row again.
**Revisit if:** a source's terms count both together.

### A relay on one server keeps files
**Chose:** without `store_url`, `FileStore` keeps the same rows in `cache_dir`, and the relay's own hourly timer runs the same feeds and daily delete. It has no edge, so nothing is purged and the position moves on at once.
**Over:** SQLite in the relay; feeds for the hosted relay alone.
**Because:** a server's disk lasts, so files are enough. The lifetimes are only safe with the feeds.
**Revisit if:** someone runs one behind an edge cache that honors `Cache-Control`. Its copies would outlive a change.

## Keys

### The source keys are Worker secrets
**Chose:** two Worker secrets, passed to the container at start.
**Over:** Secrets Store bindings.
**Because:** a binding puts its store's id in `wrangler.jsonc`, and the repository is public. A Worker secret needs nothing here.
**Revisit if:** another Worker needs the same keys.

### A changed key replaces the container
**Chose:** the Durable Object stores a SHA-256 of the keys at each start. When the hash differs, it replaces the running container, the same way as for a new image.
**Over:** a label on the container.
**Because:** a new secret changes the Worker and not the running container, which never sleeps under steady traffic. A label would send the hash to Cloudflare's container service; the object's storage stays with the Worker.
**Revisit if:** Cloudflare restarts a container when its Worker's secrets change.

### The hosted relay turns its keys into files
**Chose:** `bowerbird-relay hosted <config>`, used only in the hosted image, writes the keys from its environment to the key files and runs itself again without them. The image has no base.
**Over:** a `busybox` base with a script; a relay that reads keys from its environment.
**Because:** Cloudflare gives a container only environment variables. The serving relay keeps keys out of its own environment, so `ps` and crash reports cannot show them. It must be a second run, because a variable removed from a running process stays readable in `/proc`. No base image means nothing to pin or patch.
**Revisit if:** Cloudflare can mount files into a container.

## Build and deploy

### A Relay build decides what is built and deployed
**Chose:** one hash, from `deploy/relay/release.sh id`, is compiled into the binary and served at `/about`. GHCR holding `<build>-cloudflare` means it is built. `/about` naming it means it is deployed.
**Over:** a list of paths in `relay.yml`; the commit as the build; asking Cloudflare's API what is deployed.
**Because:** a path list is a second copy of the rule and misses a crate the relay comes to link; the hash follows `cargo metadata`. A commit would rebuild on every merge. `/about` is what clients reach, so it proves the deploy end to end.
**Revisit if:** monthly lock file updates deploy too often. Then hash only the lock entries the relay uses, which needs the registry index.

### crane assembles the images, also from a laptop
**Chose:** `release.sh` builds both images with crane, in a registry that lives only for the run. The binary comes from cargo in CI and from the `Dockerfile` on a laptop. crane signs in to Cloudflare's registry with `wrangler containers registries credentials`.
**Over:** `wrangler deploy` building from the `Dockerfile`; `wrangler containers push`.
**Because:** both need a Docker daemon, which the CI jobs lack. One recipe in both places means a deploy by hand tests the workflow's path. Cloudflare documents only `wrangler containers push`, so its registry taking crane's push is not promised.
**Revisit if:** Cloudflare's registry refuses crane. Then the deploy job runs where Docker is.

## Counting installs

### Active installs are counted per version, with no id stored
**Chose:** the Durable Object adds the `bowerbird-install` id of each answered request (status under 400) to a HyperLogLog sketch for its `bowerbird-version`. It removes the id before the request reaches the container.
- SQLite holds one row per UTC day: the total, the count per version, and today's sketches, so a restart goes on counting.
- A changed row is written hourly, after 30 quiet seconds, and at the day's end.
- Past 64 versions a day, the rest count as `other`.
- `/about` is `no-store`.

**Over:** a table of the day's ids; serving the counts; counting in the container; Workers Analytics Engine, which keeps each id beside its time.
**Because:** the project needs only how many installs are active, by version.
- A sketch is 4,096 bytes whatever it counts, is within about 2%, and holds no id. The day's total joins its sketches, so an install updated that day counts once.
- Cloudflare drops an idle Durable Object from memory after 70 to 140 seconds with no notice, so an hourly write alone would lose a quiet relay's counts. The container loses its disk when it sleeps.
- An edge copy of `/about` would hide an install whose other calls all hit the edge. An install in use fetches `/about` again once its `keep_secs` runs out.

A relay on one server counts nothing.
**Revisit if:** a relay on one server needs counts, or `/about` traffic keeps the container from sleeping.

## Feedback

### Agents' reports are stored in D1, with the install id
**Chose:** the Worker answers `POST /feedback` itself and writes one row to the D1 database `bowerbird-feedback`: the UTC day, `bowerbird-install`, `bowerbird-version`, the report's own id and its six fields. This is the one place an install id is stored.
- A field that is unknown or of the wrong type refuses the report, and so do texts over 1,000 characters together. A body over 8 KB is not read. Nothing is cut to fit.
- Bowerbird makes the report's id and keeps the report before it sends it. A report whose answer was lost goes again under its id, which the table holds once.
- 20 reports a day per install and 2,000 in all, checked in the statement that inserts, so two at once cannot pass a limit together.
- A daily cron deletes rows older than 180 days.
- A log line names a database error, never a report's text.
- `release.sh` finds the database by name, creates it when missing and fills its id into the copy it deploys.

**Over:** the Durable Object's SQLite; one GitHub issue per report; a signed id.
**Because:** a report must not wake the container or share the answers' store, and `wrangler d1 execute` exports a D1 table by hand. The id tells one install's many reports from many installs'. An id is free to make, so the limit for all is what holds against a flood.
**Revisit if:** strangers fill the day's limit.
