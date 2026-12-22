# Relay

### One relay container on the Durable Object scheduling policy ([#2531](https://github.com/delicatematter/bowerbird/issues/2531))
**Chose:** the `durable_object` policy. Every miss goes to the Durable Object named `relay`, and that object replaces its own container when a deploy brings a new image.
**Over:** the `default` policy with `max_instances = 1` and Cloudflare's rollouts.
**Because:** Cloudflare deprecates `default`, and an application cannot change policy without being replaced. The `durable_object` policy refuses `max_instances`, so the one name in `deploy/relay/worker/forward.ts` is the only bound; its test holds it.
**Revisit if:** the Worker ever needs a second name in that namespace.

### The source keys are Worker secrets
**Chose:** two Worker secrets, passed to the container at start.
**Over:** Secrets Store bindings.
**Because:** a Secrets Store binding names its store's id in `wrangler.jsonc`, and the repository is public. A Worker secret needs nothing here.
**Revisit if:** another Worker needs the same keys.

### A changed key replaces the container ([#2584](https://github.com/delicatematter/bowerbird/issues/2584))
**Chose:** the Durable Object stores a SHA-256 of the keys at each start and replaces a running container whose hash differs, by the same drain as a new image.
**Over:** a label on the container.
**Because:** a secret put changes the Worker but not the running container, and under steady traffic it never sleeps. A label goes to Cloudflare's container service with the container; the Durable Object's storage stays with the Worker.
**Revisit if:** Cloudflare restarts a container when its Worker's secrets change.

### The relay turns its keys into files on Cloudflare
**Chose:** `bowerbird-relay hosted <config>`, only in the hosted image: it writes the keys from its environment to the key files and runs itself again without them. The image is from scratch.
**Over:** a `busybox` base with a script doing the same; the relay reading keys from its environment.
**Because:** Cloudflare hands a container only environment variables, and the serving relay keeps keys out of its own so `ps` and crash reports cannot show them. A second run, since a variable removed from a running process stays in `/proc`. No base image means nothing to pin or patch. A product decision.
**Revisit if:** Cloudflare can mount files into a container.

### Answers vary on `User-Agent`
**Chose:** `Vary: accept-encoding, user-agent` on every upstream and own-format answer.
**Over:** a version check in the Worker.
**Because:** Workers Cache keys on the path and query only, so a copy a current Bowerbird fetched would reach one below `min_version` and skip its 426. Bowerbird's `User-Agent` is fixed per version, so this costs one edge copy per version, and the check stays in the relay alone.
**Revisit if:** Bowerbird's `User-Agent` gains a part that differs per install.

### A Relay build decides what is built and deployed ([#2540](https://github.com/delicatematter/bowerbird/issues/2540))
**Chose:** one hash, `deploy/relay/release.sh id`, compiled into the binary and served at `/about`. GHCR holding `<build>-cloudflare` means built; `/about` naming the build means deployed.
**Over:** `on.push.paths` in `relay.yml`; the commit as the build; asking Cloudflare's API for the deployed digest.
**Because:** a path list is a second copy of the rule, and it misses a crate the relay comes to link; the hash follows `cargo metadata`. A commit would rebuild on every merge. `/about` is what clients reach, so it proves the deploy end to end and is checked offline.
**Revisit if:** Renovate's monthly lock file refresh redeploys too often; then hash only the lock entries the relay resolves, which needs the registry index.

### crane assembles the images, also from a laptop
**Chose:** `release.sh` builds both images with crane in a registry inside the run, from cargo's binary in CI or the `Dockerfile`'s on a laptop. crane signs in to Cloudflare's registry with `wrangler containers registries credentials`.
**Over:** `wrangler deploy` building from the `Dockerfile`, or `wrangler containers push`.
**Because:** both need a Docker daemon, which the CI jobs lack. One recipe in both places means the first deploy by hand proves the workflow's path. Cloudflare documents only `wrangler containers push`; that pushing with `crane` and `wrangler containers registries credentials` works is proved by the first deploy by hand.
**Revisit if:** Cloudflare's registry refuses crane's push; then this one job runs where Docker is.

### The relay counts active installs per version without storing ids ([#2567](https://github.com/delicatematter/bowerbird/issues/2567))
**Chose:** the Durable Object `Relay` folds the `bowerbird-install` id of each answered request (status under 400) into a HyperLogLog sketch for its `bowerbird-version`, and strips the id before the request reaches the container. SQLite holds one row per UTC day: the total, the count per version, and today's sketches, so a restart goes on counting. A changed row is written hourly, after 30 quiet seconds, and at the day's end. Past 64 versions a day the rest count as `other`. `/about` is `no-store`.
**Over:** a table of the day's ids; a limit per network address; serving the counts; the relay container counting into its cache folder; Workers Analytics Engine.
**Because:** a product decision. A sketch is 4,096 bytes whatever it counts, is within about 2%, and holds no id. The day's total is the union of its sketches, so an install updated that day counts once. Cloudflare drops an idle Durable Object from memory after 70 to 140 seconds with no notice, so an hourly write alone would lose a quiet relay's counts. The container loses its disk when it sleeps. Analytics Engine would keep each id beside its time. Workers Cache answers a repeat before the Worker runs, so an edge copy of `/about` would hide an install whose other calls all hit the edge; an install that calls the relay fetches `/about` again once its `keep_secs` (3600 by default) runs out. A relay on one server counts nothing.
**Revisit if:** a relay on one server needs its own counts, or `/about` traffic keeps the container from sleeping.
