# CI

### Every job runs on the self-hosted runner
**Chose:** `runs-on: ${{ vars.CI_RUNNER }}` for every job, its label kept in a repository variable, enforced by `.github/check-runs-on.sh` as ci.yml's first step. It is line-based and fails closed: anything but exactly that expression fails, including literal labels, lists, matrices, other expressions and reusable-workflow jobs. It also accepts the literal `catflap` (next section).
**Over:** GitHub-hosted runners for anything; the label written in each workflow.
**Because:** every agent shares one GitHub account; hosted minutes and rate limits would block CI. The self-hosted runner runs four jobs at a time, so a new job costs everyone queue time.
**Revisit if:** a job needs something the self-hosted runner cannot give (another OS or arch); widen the Adapter on purpose.

### Jobs run on Catflap, arm64, cold
**Chose:** every job but two runs on `catflap`: one fresh arm64 Linux VM per job, nothing kept on the runner, destroyed at 30 minutes, at most four at once. `.github/catflap-setup.sh` installs the CI image's tools on each VM. Clippy and the tests run natively for `aarch64-unknown-linux-musl`. The shipped x86_64 binaries are cross-built: zig compiles the C deps and clang with lld links them against Rust's own musl, so they stay static-pie; and the job checks they are x86-64 and static, and that the image is `linux/amd64`, before it pushes. ci.yml is split into jobs that each fit 30 minutes cold; a Renovate PR runs all three, and no check is required.
**Still on `CI_RUNNER`:** ci-image.yml, which builds the x86_64 CI image by running its installs, and image.yml's hardened-restart check, which runs the x86_64 image under rootless runc with the amd64 seccomp profile. On arm64 both would need full emulation.
**Given up:** the tested binary is arm64 and the shipped one x86_64.
**Fallback:** point a job back at `${{ vars.CI_RUNNER }}` with its CI-image container.

### CI builds everything for musl
**Chose:** one CI job with `CARGO_BUILD_TARGET=x86_64-unknown-linux-musl` for clippy, tests and the static-link check.
**Over:** host-target clippy and tests plus a separate musl build.
**Because:** the C code (SQLite, crypto) compiles once, and the static check inspects the debug binary the tests already built. The target is set only in CI so `cargo` on a Mac stays native.
**Revisit if:** CI time is dominated by something a split job would parallelise.

### The toolchain is baked into the CI image
**Chose:** `ghcr.io/delicatematter/bowerbird-ci`, the actions runner image plus the C toolchain, Node, pnpm, the pinned Rust toolchain, cargo-deny, cargo-machete, crane, uidmap with file capabilities and moby's seccomp profile, built by `ci-image.yml` from `.github/ci-image/install.sh`. ci.yml, image.yml and advisories.yml pin it by tag and digest; ci.yml fails if they differ.
**Over:** installing each tool in every run (~30 s, from nodejs.org, the npm registry, apt mirrors, rustup and GitHub releases).
**Because:** a run should not depend on five hosts being up and not rate limiting us. The base stays the runner image so ARC's kubernetes-mode hooks can drive it. The image is built without Docker: `install.sh` runs in the base image and every file it adds becomes one layer.
**Still from the network:** the image itself (cached on the self-hosted runner after the first pull), crates from crates.io, npm packages, the advisory database cargo-deny fetches.
**Revisit if:** the self-hosted runner gets a registry mirror or a crate cache; then point the job at it.

### Rebuilding the image is part of the PR that changes it
**Chose:** the PR that changes the image's inputs builds it and pins the new `tag@digest` by hand; a stale pin fails CI.
**Over:** the workflow committing the new digest itself (every change is a PR), or a floating tag (runs would not be reproducible).
**Because:** a pinned digest makes a run repeatable, and the check makes a stale pin loud instead of silently re-downloading the toolchain.
**Revisit if:** bumps get frequent enough that a bot opening the pin PR pays.

### A published tag is not rebuilt
**Chose:** ci-image.yml asks ghcr.io whether the tag exists and, if so, prints its digest and stops. `workflow_dispatch` always rebuilds.
**Over:** rebuilding on every push to a PR that touches the inputs.
**Because:** a rebuild holds one of the self-hosted runner's slots for ~4 minutes and moves the tag off the digest the PR already pinned. The base image has no crane, so the check is curl against the registry's token endpoint.
**Revisit if:** the build becomes reproducible, so a rebuild yields the same digest.

### GitHub's cache for Rust builds, one entry per job
**Chose:** Swatinem/rust-cache, saved only on main, and `prune-caches.sh` deleting all but the newest entry per job before each main run. image.yml adds the root `Cargo.toml`'s hash to its key's prefix: rust-cache's own key leaves it out, so a `[profile.release]` change would restore a stale exact hit and never save.
**Over:** no cache, or rust-cache's default of a new entry per Cargo.lock that GitHub keeps until the 10 GiB limit evicts it (we sat at 9 GiB).
**Because:** measured on the self-hosted runner: restoring takes ~40 s and saves ~125 s of compiling (clippy, test and the debug build: 100 s warm, 227 s cold). Entries are ~1 GiB (ci) and ~0.6 GiB (image), so pruning holds usage under 4 GiB.
**Revisit if:** the self-hosted runner gets a persistent target dir or sccache; then drop GitHub's cache.

### Images are assembled in a registry inside the job
**Chose:** `crane registry serve` inside the job; images are built there and only copied to ghcr.io, never read back.
**Over:** pushing intermediate images to ghcr.io and mutating or tagging them there, or retrying reads.
**Because:** ghcr.io is eventually consistent: image.yml at b498d69 got `MANIFEST_UNKNOWN` fetching a manifest by the digest `crane mutate` had pushed 0.5 s earlier. A local registry answers its own writes, and the copy to ghcr.io only writes.
**Revisit if:** crane gains offline mutate of a tarball.

### Renovate updates dependencies and merges them on green
**Chose:** `renovate.json`, run once a day by a Renovate bot: one PR each for cargo and pnpm minor and patch updates, one for everything that changes the CI image tag (actions, the toolchain, the image's base, install.sh's tools, pnpm itself), majors alone, the lock files refreshed weekly, no hourly PR cap, no schedule beyond the bot's own run. An npm update waits until the release is a day old, because pnpm 12's default refuses younger ones; until then the Dependency Dashboard lists it as pending. Renovate squash-merges each PR itself on a later run once its checks are green and nobody else has pushed to it; a product decision. ([AGENTS.md](../../AGENTS.md) rule 5). A red PR gets the `rebase` label from ci.yml's `retry` job, so Renovate's next run rebuilds it on current main and the run after that merges it if it is green. A PR with no checks yet, or one still running, waits; a commit by anyone but the bot stops its automerge, and an agent merges it. The CI image PR is never automerged: an agent finishes and merges it.
**Over:** Dependabot, which cannot group the CI image's inputs or read install.sh; GitHub's auto-merge, which with no required checks merges before CI finishes; an agent merging every PR, which left updates unmerged for days; a Monday-only window, which with one run a day left a PR opened on Monday waiting a week for its next update; re-running a failed run, which tests the old merge commit, without main's fixes.
**Because:** grouping keeps the queue to a few PRs on a small runner pool, and ci.yml's tests catch an update that breaks the build: a red PR stays open, and costs one CI run a day until main or the update fixes it. Renovate counts every check run on a commit, so only a new commit clears a failure. A rebase discards other people's commits, so `retry` labels only a branch whose head commit is Renovate's, and never the CI image PR. A CI image PR has to be finished by hand anyway: sha256s in install.sh, then the repin above. Renovate cannot compute either. Its default cap of two PRs an hour held the rest of a Monday's PRs for a week.
**Revisit if:** an update that passed CI breaks the running product.

### :main moves to any newer build on main
**Chose:** image.yml moves `:main` only forward along main (`.github/main-tag.sh`), comparing against the commit in `:main`'s revision label.
**Over:** moving `:main` only when the build's commit is still main's tip when it pushes; and copying on every push run, keeping the tip check for dispatch only, because re-running an old push run would then move `:main` backwards.
**Because:** a build takes long enough that main has nearly always moved on, so on a busy day `:main` stayed on an old build.
**Revisit if:** main's image runs stop being serialized by their concurrency group; the read-compare-copy then races.

### A closed PR's runs are canceled; main's newest push waits
**Chose:** ci.yml and ci-image.yml also run on `pull_request: closed`. That run joins the PR's concurrency group, which cancels the PR's queued or running run, and its job skips. Main's image runs keep GitHub's default (`cancel-in-progress: false`): one run in progress, one pending, and a newer push replaces only the pending one.
**Over:** a workflow calling `gh run cancel` with an `actions: write` token; `queue: max` on main, which runs every push in turn and never catches up.
**Because:** merged PRs' runs held runner slots while live runs waited. Once a main run leaves pending, nothing cancels it, so a new main run starts as each one ends; a run waiting for a runner already counts as in progress. One pending run is GitHub's default ([concurrency docs](https://docs.github.com/en/actions/how-tos/write-workflows/choose-when-workflows-run/control-workflow-concurrency)). PR groups are keyed on the PR number, because a merged PR's closed run has `github.ref` = `refs/heads/main` and would otherwise join main's group. Main cannot go ahead of PR runs: GitHub has no priority between runs on one runner set.
**Revisit if:** the runner budget grows; then a runner set for main alone gives it priority.

### Only Renovate's PRs run ci.yml; ours merge on the local gate
**Chose:** ci.yml's jobs run on Renovate's PRs (`renovate`), on main once an hour (`schedule`, minute 17) and on `workflow_dispatch`. A PR by anyone else gets no job. No check is required: the local gate is the gate for dev work, and landers merge on it.
**Over:** a run for every PR, as before 20 Dec.
**Because:** the machine that builds also hosts the Catflap VMs, so every PR was tested twice on it and overloaded it. A product decision.
**Revisit if:** a break reaches main that the local gate missed.

| Case | ci.yml | ci-image.yml |
|---|---|---|
| Renovate PR opened or pushed | checks, test, static link; retry if one failed | job runs if the inputs changed |
| Other PR from this repository opened or pushed | no job | job runs if the inputs changed |
| A fork's PR opened or pushed | no job | no job |
| A PR closes | jobs skip, cancels the PR's run | job skips, cancels the PR's run |
| Push to main | checks, test; one in progress, newest pending | — |
| `gh workflow run ci.yml --ref <branch>` | all three jobs | `gh workflow run ci-image.yml --ref <branch>` rebuilds |

A fork's PR can edit these conditions, so they save runs and are no protection. The repository setting that makes outside contributors' runs wait for approval is (#1746).

ci-image.yml keeps its PR runs: the PR that changes the image's inputs needs the build to pin its digest. tag.sh hashes ci-image.yml, so editing it would also force a repin.

### The published image restarts in place under rootless runc, hardened
**Chose:** image.yml's push step, once the image is pushed, starts it by digest from the job's local registry under the CI image's runc, rootless. The trial's settings hold: user 65534, a read-only root mount, an empty capability set, no new privileges, and Docker's default seccomp profile. The check reads them back from the running process, saves `server.mode` and checks it restarted in place. A second start hides `/proc`; there a save exits non-zero and names `/proc/self/exe`.
**Over:** a Docker daemon or a privileged pod, which widen the runner for one check; and `setpriv` on the unpacked image.
**Because:** runc is in the runner image already, and job pods allow user namespaces. What it took:
- runc wants the container's root mapped to the caller. The image's 65534 maps to the job user's first subordinate id, through `newuidmap`.
- A setuid `newuidmap` fails in a pod without `CAP_SYS_ADMIN`. A file capability keeps the caller's uid, which owns the new namespace. install.sh sets it; ci-image.yml's `tar --xattrs` keeps it.
- The pod's `/proc` has masked entries, so the kernel refuses a new procfs. The container binds the pod's.
- No network namespace: it serves on the pod's loopback.
- The profile is moby's `seccomp/default.json`, pinned in install.sh and resolved as dockerd does for amd64 with no capabilities.

It runs in the image job, not a job of its own, because a second job waits for another runner: 1 to 15 minutes on 2026-12-18.
**Revisit if:** job pods set `allowPrivilegeEscalation: false`, which strips the file capability.
