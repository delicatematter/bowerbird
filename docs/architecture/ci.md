# CI

### Every job runs on catflap-linux, on either architecture
**Chose:** `runs-on: catflap-linux`, a self-hosted label that arm64 and x86_64 runners both take. Every job works on both, so it runs in the CI image, which has both architectures, uses no Docker, and puts `runner.arch` in its cache keys. `.github/check-runs-on.sh`, ci.yml's first step, is line-based and fails closed: it accepts only `catflap-linux` and `catflap`.
**Over:** GitHub-hosted runners, whose minutes and rate limits every agent would share; a label per architecture, which leaves runners idle while the others queue.
**Because:** GitHub then balances the jobs by itself.
**On `catflap`, arm64 only:** ci-image.yml, which needs Docker, and image.yml's arm64 build. With no such runner, nothing publishes.
**Given up:** clippy and the tests cover whichever architecture the job landed on; both ship. A job handed to a runner that is offline waits up to 5 minutes for another.
**Watch for:**
- A runner may mount its own CA bundle over `/etc/ssl/certs`. Nothing from there may go into an image; relay.yml takes the public roots from the CI image.
- In a Kubernetes pod a step ends only once its output closes, so a background process left running hangs the job.

### x86_64 binaries are cross-built on arm64
**Chose:** in the arm64 CI image, zig compiles the C deps and clang with lld links them against Rust's own musl, so the binaries stay static-pie. The image sets cargo's variables for it, so a workflow only names the target. Each job checks its binary's architecture and that it is static before it pushes.
**Over:** a build under emulation; publishing only from x86_64 runners.
**Because:** either architecture can then build it.

### CI builds everything for musl
**Chose:** `CARGO_BUILD_TARGET` is the machine's own musl target for clippy and the tests, set by the CI image, and x86_64's for what ships.
**Over:** host-target clippy and tests plus a separate musl build.
**Because:** the C code (SQLite, crypto) compiles once. The target is set only in CI so `cargo` on a Mac stays native.
**Revisit if:** CI time is dominated by something a split job would parallelise.

### The toolchain is baked into the CI image
**Chose:** `ghcr.io/delicatematter/bowerbird-ci`, the actions runner image plus the C toolchain, Node, pnpm, the pinned Rust toolchain, cargo-deny, crane, uidmap with file capabilities, moby's seccomp profile and, on arm64, the cross tools and QEMU. `ci-image.yml` builds it for amd64 and arm64 from `.github/ci-image/`. The other workflows pin it by tag and digest; ci.yml fails if they differ.
**Over:** installing each tool in every run (~30 s, from nodejs.org, the npm registry, apt mirrors, rustup and GitHub releases).
**Because:** a run should not depend on five hosts being up and not rate limiting us. The base stays the runner image so ARC's kubernetes-mode hooks can drive it. The amd64 half is built under QEMU: no label asks for x86_64 with Docker.
**Still from the network:** the image itself (an ephemeral VM pulls it for every job), crates from crates.io, npm packages, the advisory database cargo-deny fetches.
**Revisit if:** the self-hosted runner gets a registry mirror or a crate cache; then point the job at it.

### Rebuilding the image is part of the PR that changes it
**Chose:** the PR that changes the image's inputs builds it and pins the new `tag@digest` by hand; a stale pin fails CI.
**Over:** the workflow committing the new digest itself (every change is a PR), or a floating tag (runs would not be reproducible).
**Because:** a pinned digest makes a run repeatable, and the check makes a stale pin loud instead of silently re-downloading the toolchain.
**Revisit if:** bumps get frequent enough that a bot opening the pin PR pays.

### A published tag is not rebuilt
**Chose:** ci-image.yml asks ghcr.io whether the tag exists and, if so, prints its digest and stops. `workflow_dispatch` always rebuilds.
**Over:** rebuilding on every push to a PR that touches the inputs.
**Because:** a rebuild holds a runner for minutes and moves the tag off the digest the PR already pinned. The runner has no crane, so the check is curl against the registry's token endpoint.
**Revisit if:** the build becomes reproducible, so a rebuild yields the same digest.

### GitHub's cache for Rust dependencies, one per runner architecture
**Chose:** Swatinem/rust-cache. `rust-cache.yml` builds the dependencies of ci.yml's clippy, tests and static link and saves them on main, when they change; ci.yml only reads. No label asks for x86_64, so that job starts eight copies; those on arm64 end at once, and the hourly run tries again if none landed. image.yml saves its own release caches on main. A branch reads main's caches and saves none. ci.yml's `prune` job deletes every cache but main's newest of each kind. `profile-hash.sh` puts the build profiles in each key: rust-cache leaves them out, so a changed profile would restore a stale exact hit and never save. The whole root `Cargo.toml` changes 22 times a week, its profiles 3.
**Over:** saving from ci.yml's own run on main, which left whichever architecture it did not land on cold; one cache per job, more to fill for the same dependencies; caching our own crates, which most changes rebuild anyway.
**Because:** cold on arm64, 22 Dec, clippy took 32 s, the static link 115 s and the tests' build 463 s of a 17-minute run; on x86_64 clippy took 148 s and the tests' build 867 s. Warm on arm64, clippy and the static link compile no dependency; the static link takes 60 s. One entry is 0.56 GB of GitHub's 10 GB.
**Revisit if:** the self-hosted runner gets a persistent target dir or sccache; then drop GitHub's cache.

### A branch's run checks what its change can break
**Chose:** `.github/scope.sh` compares a dispatched branch with main. A change to only `ui/`, `docs/`, `site/` or a root page skips clippy and runs the tests of the two crates that read those files. The static link runs only when dependencies, a build script or CI changed. Main and Renovate's branches run everything.
**Over:** an input the caller sets, which can be wrong; a job of its own that decides, which adds a minute to every run.
**Because:** every agent's pull request waits for this run. A product decision.
**Revisit if:** a skipped check fails on main.

### A token only where it is used
**Chose:** no job that compiles or runs dependencies' code gets a token that can delete caches, and in image.yml only the job that pushes can write packages. `prune` is its own job for that reason. Every checkout sets `persist-credentials: false`; `check-runs-on.sh` fails one that does not.
**Over:** one set of permissions per workflow, with the token left in `.git/config` for every later step.
**Because:** a hijacked crate's build script runs in those jobs, and could otherwise push an image. relay.yml still builds and deploys in one job.
**Revisit if:** relay.yml is split into a build and a deploy.

### One image tag for amd64 and arm64
**Chose:** image.yml builds a binary per architecture in its own job, and a third job joins them under one OCI index with crane. Every tag, and the digest its `Image:` line prints, is the index's.
**Over:** a tag per architecture, which each user would have to choose; both builds in one job, twice as long.
**Because:** Docker and Kubernetes pick the architecture from the index, so a deploy that pins the digest needs no change.
**Revisit if:** a third architecture ships.

### Images are assembled in a registry inside the job
**Chose:** `crane registry serve` inside the job; images are built there and only copied to ghcr.io, never read back.
**Over:** pushing intermediate images to ghcr.io and mutating or tagging them there, or retrying reads.
**Because:** ghcr.io is eventually consistent: image.yml at b498d69 got `MANIFEST_UNKNOWN` fetching a manifest by the digest `crane mutate` had pushed 0.5 s earlier. A local registry answers its own writes, and the copy to ghcr.io only writes.
**Revisit if:** crane gains offline mutate of a tarball.

### Renovate updates dependencies and merges them on green
**Chose:** `renovate.json`, run once a day by a Renovate bot: one PR each for cargo and pnpm minor and patch updates, one for everything that changes the CI image tag (actions, the toolchain, the image's base, install.sh's tools, pnpm itself), majors alone, the lock files refreshed on the first of each month, no hourly PR cap, no schedule beyond the bot's own run. A crate or npm update waits until its release is 7 days old, as a hijacked release is usually found within days; until then the Dependency Dashboard lists it as pending. A fix for a known vulnerability does not wait. Renovate cannot hold back what a lock file refresh brings in, so that PR is never automerged: an agent reads the diff, looks up versions younger than 7 days and merges it. Renovate squash-merges each PR itself on a later run once its checks are green and nobody else has pushed to it; a product decision. ([AGENTS.md](../../AGENTS.md) rule 5). A red PR gets the `rebase` label from ci.yml's `retry` job, so Renovate's next run rebuilds it on current main and the run after that merges it if it is green. A PR with no checks yet, or one still running, waits; a commit by anyone but the bot stops its automerge, and an agent merges it. The CI image PR is never automerged: an agent finishes and merges it.
**Over:** Dependabot, which cannot group the CI image's inputs or read install.sh; GitHub's auto-merge, which with no required checks merges before CI finishes; an agent merging every PR, which left updates unmerged for days; a Monday-only window, which with one run a day left a PR opened on Monday waiting a week for its next update; re-running a failed run, which tests the old merge commit, without main's fixes.
**Because:** grouping keeps the queue to a few PRs on a small runner pool, and ci.yml's tests catch an update that breaks the build: a red PR stays open, and costs one CI run a day until main or the update fixes it. Renovate counts every check run on a commit, so only a new commit clears a failure. A rebase discards other people's commits, so `retry` labels only a branch whose head commit is Renovate's, and never the CI image PR. A CI image PR has to be finished by hand anyway: sha256s in install.sh, then the repin above. Renovate cannot compute either. Its default cap of two PRs an hour held the rest of a Monday's PRs for a week.
**Revisit if:** an update that passed CI breaks the running product.

### :main moves to any newer build on main
**Chose:** image.yml moves `:main` only forward along main (`.github/main-tag.sh`), comparing against the commit in `:main`'s revision label.
**Over:** moving `:main` only when the build's commit is still main's tip when it pushes; and copying on every push run, keeping the tip check for dispatch only, because re-running an old push run would then move `:main` backwards.
**Because:** a build takes long enough that main has nearly always moved on, so on a busy day `:main` stayed on an old build.
**Revisit if:** main's image runs stop being serialized by their concurrency group; the read-compare-copy then races.

### No workflow runs on a pull request
**Chose:** no workflow has a `pull_request` trigger, and the repository's Actions policy (Settings > Actions > Policies, "Only push, schedule and dispatch start a workflow") refuses every other event. Renovate's branches and the CI image build run on `push`, which needs write access. `.github/check-runs-on.sh` fails a workflow that names `pull_request`.
**Over:** `if:` conditions on the PR's author. GitHub reads a PR's workflows from the PR itself, so a fork can delete a condition, or add a workflow with its own trigger. The policy is not in the repository's files, so a PR cannot change it.
**Because:** the runners are our own machines. A fork can push only to itself, and its runs do not get our runners.
**Watch for:**
- A run waiting for approval is one a stranger's PR added. Nobody approves it, agents included.
- A new event needs the policy changed first, or its runs fail with "Event ... is not allowed".

### Main's newest push waits
**Chose:** main's image runs keep GitHub's default (`cancel-in-progress: false`): one run in progress, one pending, and a newer push replaces only the pending one.
**Over:** `queue: max` on main, which runs every push in turn and never catches up.
**Because:** once a main run leaves pending, nothing cancels it, so a new main run starts as each one ends; a run waiting for a runner already counts as in progress. One pending run is GitHub's default ([concurrency docs](https://docs.github.com/en/actions/how-tos/write-workflows/choose-when-workflows-run/control-workflow-concurrency)). Main cannot go ahead of branch runs: GitHub has no priority between runs on one runner set.
**Given up:** closing a PR no longer cancels its branch's run.
**Revisit if:** the runner budget grows; then a runner set for main alone gives it priority.

### ci.yml runs on Renovate's pushes, hourly on main, and when an agent dispatches it
**Chose:** a push to `renovate/**`, `schedule` on main (minute 17) and `workflow_dispatch`. An agent dispatches it on its branch and merges once it is green.
**Over:** a run on every push to every branch, which also tests work nobody means to merge yet.
**Because:** a product decision.
**Revisit if:** the repository is public: branch protection can then require the `checks` and `test` jobs.

| Case | ci.yml | ci-image.yml |
|---|---|---|
| Push to a `renovate/**` branch | checks, test; retry if one failed | job runs if the inputs changed |
| Push to another branch | — | job runs if the inputs changed |
| A PR opened, pushed or closed, a fork's too | — | — |
| Push to main | — (hourly: checks, test) | — |
| `gh workflow run ci.yml --ref <branch>` | checks, test, cut to what the branch changed | `gh workflow run ci-image.yml --ref <branch>` rebuilds |

ci-image.yml runs on branches because the PR that changes the image's inputs needs the build to pin its digest. tag.sh hashes ci-image.yml, so editing it also forces a repin.

### The published image restarts in place under rootless runc, hardened
**Chose:** image.yml's `hardened-restart` job, once the image is pushed, starts this machine's architecture of it by digest under the CI image's runc, rootless. The trial's settings hold: user 65534, a read-only root mount, an empty capability set, no new privileges, and Docker's default seccomp profile. The check reads them back from the running process, saves `server.mode` and checks it restarted in place. A second start hides `/proc`; there a save exits non-zero and names `/proc/self/exe`.
**Over:** a Docker daemon or a privileged pod, which widen the runner for one check; and `setpriv` on the unpacked image.
**Because:** runc is in the runner image already. What it took:
- runc wants the container's root mapped to the caller. The image's 65534 maps to the job user's first subordinate id, through `newuidmap`.
- A setuid `newuidmap` fails in a container without `CAP_SYS_ADMIN`. A file capability keeps the caller's uid, which owns the new namespace. install.sh sets it; ci-image.yml's `tar --xattrs` keeps it.
- The pod's `/proc` has masked entries, so the kernel refuses a new procfs. The container binds the pod's.
- No network namespace: it serves on the pod's loopback.
- On a VM the job container is privileged: Docker's own profile refuses user namespaces.
- The profile is moby's `seccomp/default.json`, pinned in install.sh and resolved as dockerd does for the machine with no capabilities.
**Revisit if:** job pods set `allowPrivilegeEscalation: false`, which strips the file capability.
