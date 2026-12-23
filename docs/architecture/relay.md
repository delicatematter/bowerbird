# Relay

The relay is a cache in front of TMDB and TheTVDB, so an install needs no key of its own. This note holds the decisions behind the project's hosted relay: where it runs, how its keys reach it, how it is built and deployed, and what it counts. Read it before you change `deploy/relay/`, `relay.yml` or a header the edge reads. Mistakes here double the calls to a source, serve a stale answer to every install, or show a key.

What the relay answers, and how to run your own, is in [its README](../../crates/bowerbird-relay/README.md). How Bowerbird asks a relay is in [metadata.md](metadata.md#the-relay-as-a-source).

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../diagrams/relay-dark.svg">
  <img src="../diagrams/relay-light.svg" alt="A request from Bowerbird reaches Workers Cache, which answers a repeat at once. A miss goes to the Worker, then to the one Durable Object, which counts the install, removes its id and forwards to the one relay container. The container answers from its cache or asks TMDB or TheTVDB. A push to main computes the Relay build. A new build is made and published. When /about does not name the build, it is deployed, and the Durable Object replaces the container.">
</picture>

There is one container, because the budgets toward the sources live in its memory. Everything in front of it exists to keep requests away from it: Workers Cache answers repeats, and the Durable Object makes sure every miss reaches the same copy.

## Hosting

### One container, on the Durable Object scheduling policy ([#2531](https://github.com/delicatematter/bowerbird/issues/2531))
**Chose:** the `durable_object` policy. Every miss goes to the Durable Object named `relay`. That object replaces its own container when a deploy brings a new image.
**Over:** the `default` policy with `max_instances = 1` and Cloudflare's rollouts.
**Because:** Cloudflare deprecates `default`, and an application cannot change policy without being replaced. The new policy refuses `max_instances`, so the one name in `deploy/relay/worker/forward.ts` is the only limit. Its test holds it.
**Revisit if:** the Worker ever needs a second name.

### Answers vary on `User-Agent`
**Chose:** `Vary: accept-encoding, user-agent` on every upstream and own-format answer.
**Over:** a version check in the Worker.
**Because:** Workers Cache keys on the path and query. Without this, a copy fetched by a current Bowerbird would reach one below `min_version`, which should get a 426. Bowerbird's `User-Agent` is fixed per version, so the cost is one edge copy per version.
**Revisit if:** Bowerbird's `User-Agent` gains a part that differs per install.

## Keys

### The source keys are Worker secrets
**Chose:** two Worker secrets, passed to the container at start.
**Over:** Secrets Store bindings.
**Because:** a binding puts its store's id in `wrangler.jsonc`, and the repository is public. A Worker secret needs nothing here.
**Revisit if:** another Worker needs the same keys.

### A changed key replaces the container ([#2584](https://github.com/delicatematter/bowerbird/issues/2584))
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

### A Relay build decides what is built and deployed ([#2540](https://github.com/delicatematter/bowerbird/issues/2540))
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

### Active installs are counted per version, with no id stored ([#2567](https://github.com/delicatematter/bowerbird/issues/2567))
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
