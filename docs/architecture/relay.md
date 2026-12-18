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

### A shell turns the keys into files on Cloudflare
**Chose:** a `busybox` base for the hosted image, whose `start.sh` writes the keys to the relay's key files and starts it without them in its environment.
**Over:** the relay reading keys from its environment.
**Because:** Cloudflare hands a container only environment variables, and the relay keeps keys out of its environment so `ps` and crash reports cannot show them. The relay's code stays as it is.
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
**Revisit if:** Renovate's weekly lock file refresh redeploys too often; then hash only the lock entries the relay resolves, which needs the registry index.

### crane assembles the images, also from a laptop
**Chose:** `release.sh` builds both images with crane in a registry inside the run, from cargo's binary in CI or the `Dockerfile`'s on a laptop. crane signs in to Cloudflare's registry with `wrangler containers registries credentials`.
**Over:** `wrangler deploy` building from the `Dockerfile`, or `wrangler containers push`.
**Because:** both need a Docker daemon, which the self-hosted runner lacks. One recipe in both places means the first deploy by hand proves the workflow's path. Cloudflare documents only `wrangler containers push`; that pushing with `crane` and `wrangler containers registries credentials` works is proved by the first deploy by hand.
**Revisit if:** Cloudflare's registry refuses crane's push; then this one job runs where Docker is.

### Installs that used the relay are counted in the Durable Object's storage ([#2567](https://github.com/delicatematter/bowerbird/issues/2567))
**Chose:** the Durable Object `Relay` counts distinct `bowerbird-install` ids per UTC day, and per `bowerbird-version`, in its SQLite storage. It serves the counts at `/stats` and strips the id before a request reaches the container. Only the current day's ids are kept; a past day keeps its counts alone. `/about` is `no-store`.
**Over:** the relay container counting into its cache folder; Workers Analytics Engine.
**Because:** the container loses its disk when it sleeps, and the Durable Object's storage survives sleep and deploys. Analytics Engine would keep each id beside its time and needs an API token to read. Workers Cache answers a repeat before the Worker runs, so an edge copy of `/about` would hide an install whose other calls all hit the edge; an install that calls the relay fetches `/about` again once its `keep_secs` (3600 by default) runs out. An install whose sources do not use the relay, or that is idle, calls nothing and is not counted. A relay on one server counts nothing.
**Revisit if:** a relay on one server needs its own counts, or `/about` traffic keeps the container from sleeping.
