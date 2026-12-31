# CI

How GitHub Actions checks, builds and publishes Bowerbird. Read it before you change a workflow, the CI image or `renovate.json`. The jobs run on self-hosted runners, so one wrong trigger or setting lets a stranger's code run on them, and one wrong tag ships the wrong build.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../diagrams/ci-dark.svg">
  <img src="../diagrams/ci-light.svg" alt="An agent's and Renovate's pull requests go through ci.yml; green lets one merge to main, red blocks it. A fork's pull request starts nothing. Main starts image.yml, which builds amd64 and arm64, joins them in one image, signs it, checks a hardened restart and moves :main forward.">
</picture>

ci.yml also tests main each hour.

## What runs when

| Case | ci.yml | ci-image.yml |
|---|---|---|
| An agent's pull request opened or pushed to, drafts too | checks and test, cut to what it changes | — |
| Renovate's pull request opened or pushed to | checks and test; retry if one failed | — |
| A fork's pull request | — | — |
| Push to a branch other than main | — | builds the image and throws it away, if its inputs changed |
| Push to main | — | builds and publishes the image, if its inputs changed |
| Each hour on main | checks and test, without the static link | — |
| `gh workflow run ci.yml --ref <branch>` | checks and test | — |
| `gh workflow run ci-image.yml` | — | rebuilds and publishes the image; on a branch, throws it away |

### ci.yml runs on our own pull requests, never on a fork's
**Chose:** ci.yml starts on `pull_request`. What keeps a stranger's code off the runners is outside the files:
- Only people with write access can open a pull request (Settings > General).
- A run from a fork waits for approval, whoever sent it (Settings > Actions > General).
- The Actions policy refuses every event but push, schedule, dispatch and `pull_request` (Settings > Actions > Policies).

Each job also skips a pull request whose branch is in another repository. `.github/check-runs-on.sh` fails a job without that condition, and every other pull request event.
**Over:** starting each run by hand, which leaves the pull request's page without checks; `pull_request_target`, which gives a fork's pull request our token.
**Because:** the runners are our own machines. GitHub reads a pull request's workflows from the pull request itself, so a fork can delete the condition or add a workflow. The condition only stops a fork that left the files alone; the settings stop the rest.
**Watch for:**
- A run that waits for approval is a stranger's. Nobody approves it, agents included.
- A new event needs the policy changed first. Until then its runs fail with "Event ... is not allowed".
- GitHub starts no run while the pull request conflicts with main. Rebase first.
- A run tests the pull request merged with main as it was at the push, not the branch alone.

### Main takes only a commit that passed
**Chose:** the ruleset for main requires the checks `fmt, deny, clippy, UI` and `test`. A new push cancels the older run of the same pull request.
**Over:** the agent's word that CI was green; requiring a branch to be up to date with main, which would start every open pull request again after each merge.
**Because:** both jobs run on every pull request, for a change to only the docs too, so neither can leave it waiting. GitHub's auto-merge waits for these two and nothing else.
**Watch for:**
- Auto-merge stays on through a later push. To hold a pull request back, turn it off: `gh pr merge <number> --disable-auto`.
- A pull request that conflicts with main waits until someone rebases it.
- A job that is renamed needs the ruleset changed with it, or nothing merges.
- A run started by hand does not count, even when it is green on the same commit.

### A pull request's run checks what its change can break
**Chose:** `.github/scope.sh` looks at what an agent's pull request changes on main.
- A change to only `ui/`, `docs/`, `site/` or a page at the root skips clippy, and runs the tests of the two crates that read those files.
- The static link runs only when dependencies, a build script, the toolchain or `.github/` changed.
- Main, Renovate's pull requests and a run by hand get every check, but the hourly run on main leaves the static link to image.yml and relay.yml.

**Over:** an input that the caller sets, which can be wrong; a separate job that decides, which adds a minute to every run.
**Because:** every agent's pull request waits for this run.
**Revisit if:** a skipped check fails on main.

### Commits and pull requests are checked for leaks
**Chose:** `.github/leak-check.sh` refuses a home folder with a user name, an email address that is not a noreply one, a private network address and a secret. ci.yml runs it on a pull request's title and body, and on the messages, authors and committers of its commits. The same check runs before a commit and a push once you turn the hooks on in your clone: `git config core.hooksPath .githooks`.
**Over:** a review by eye; a secret scanner, which knows only the last. For files, it looks for secrets and a test, `no_private_server_details_are_in_the_tree`, for the rest.
**Because:** a merged message stays in the history for good, and GitHub keeps every edit of a pull request's text. A hook stops the text before it leaves the machine; CI catches a clone without hooks.
**Watch for:**
- Both say what they found and where, never the text, because CI's log is as public.
- An edit to a pull request's title or body starts no run, so it is checked only at the next push.
- It knows shapes, not meaning: a host name or a quote passes.

### Agents are shown the design principles
**Chose:** a Claude Code hook, `.claude/hooks/design-rules.sh`. When an agent first touches `ui/` or `docs/components.md`, the hook shows it the principles of `docs/design-principles.md`, read from the checkout it works in. Each session and each subagent is shown them once; a session that was compacted is shown them again. A first touch with Edit or Write is refused once, because a hook's text arrives with the tool's result.
**Over:** a line that tells agents to read the document, which they skipped; a `.claude/rules` file with `paths`, which [does not load for a sibling worktree](https://code.claude.com/docs/en/memory#path-specific-rules), where most agents work; an import in `AGENTS.md`, which every agent would pay for.
**Watch for:**
- Claude Code takes the hook from the checkout the session started in. An old checkout there has no hook.
- A shell command that edits, such as `sed -i`, is not refused. The principles then come with its result, unless an earlier command named `ui`.
- An agent that draws a mock without opening `ui/` or `docs/components.md` is shown nothing.

### A UI change needs a passed design review
**Chose:** `.github/design-review.sh` gives the change, and any screenshots, to a fresh agent that reads only `docs/design-language.md`, `docs/components.md`, `docs/design-principles.md` and `docs/behavior-principles.md`. A pass is recorded in the last commit's message as `Design-review: pass <patch-id>`. ci.yml fails an agent's pull request that changes `ui/src/` or a page in `ui/`, tests aside, without a pass for that exact change. A layout change passes only with screenshots 1512 and 1728 CSS pixels wide (rule 77).
**Over:** the hook alone, since an agent can ignore what it was shown; a review inside CI, which would need a Claude key on the runners.
**Because:** `design-check` finds only what a pattern can find. Wording, spacing and needless text need a reader.
**Watch for:**
- CI trusts the record. An agent could write the line by hand.
- A rebase keeps the pass unless main changed the lines around the edit.
- Whether a change is one of layout is the reviewer's call. Without screenshots it judges only what the code shows.

## Runners

### Every job runs on `catflap-linux`, on either architecture
**Chose:** `runs-on: catflap-linux`, a self-hosted label that arm64 and x86_64 runners both take. So a job on it runs in the CI image, uses no Docker, and puts `runner.arch` in its cache keys. `.github/check-runs-on.sh` accepts only `catflap-linux` and `catflap`. It reads lines, not YAML, and refuses what it does not understand.
**Over:** GitHub's own runners, whose minutes and rate limits every agent would share; a label per architecture, which leaves some runners idle while others queue.
**Because:** GitHub then spreads the jobs by itself.
**On `catflap`, arm64 only:** ci-image.yml, which needs Docker, and the arm64 halves of image.yml and rust-cache.yml. Without such a runner nothing is published.
**Given up:** clippy and the tests cover the architecture the job landed on, though both ship.
**Watch for:**
- A runner may mount its own CA bundle over `/etc/ssl/certs`. Nothing from there may go into an image. relay.yml takes the public roots from the CI image.
- In a Kubernetes pod a step ends only once its output closes. A background process left running hangs the job.

### A token only where it is used
**Chose:** no job that compiles or runs dependencies' code gets a token that can delete caches. That is why `prune` is its own job. In image.yml and relay.yml only the job that pushes may write packages, and it compiles nothing. In relay.yml that job alone gets the Cloudflare secrets, from the `relay` environment, and it installs wrangler without install scripts. In release.yml only the `sign` step gets the package signing key, from the `release` environment, and no program it starts has the key in its environment. Every checkout sets `persist-credentials: false`, and `check-runs-on.sh` fails one that does not.
**Over:** one set of permissions per workflow, with the token left in `.git/config` for every later step.
**Because:** a hijacked crate's build script runs in those jobs and could otherwise push an image.

## The CI image

### The toolchain is baked into an image
**Chose:** `ghcr.io/delicatematter/bowerbird-ci`: the Actions runner image plus every tool a job needs (`.github/ci-image/install.sh`). ci-image.yml builds it for amd64 and arm64. The other workflows pin it by tag and digest, and ci.yml fails if they pin different ones.
**Over:** installing each tool in every run, about 30 s from five hosts.
**Because:** a run should not depend on five hosts being up and not limiting us. The base stays the runner image so that Kubernetes container hooks can drive it. The amd64 half is built under QEMU, because no label asks for x86_64 with Docker.
**Still from the network:** the image itself, crates, npm packages, and the advisory database that cargo-deny reads.
**Revisit if:** the runners get a registry mirror or a crate cache.

### A change to the image takes two pull requests
**Chose:** only main publishes the image, so its digest exists only after the merge.
1. The first pull request changes the image's inputs and leaves the pin alone. Each push to it builds both architectures and throws them away. A download that fails or has the wrong sha256 stops the build. Turn auto-merge on once that run is green, because GitHub does not wait for it.
2. The merge starts ci-image.yml on main, which publishes the image. Its summary has the command that moves the pin.
3. An agent runs that command and opens the second pull request. It changes `.github/`, so ci.yml runs every check in the new image.

The workflows run in the old image until the second one merges. ci.yml then only warns that the pin is behind, but it refuses to move the pin to an image that main's inputs do not make.
**Over:** publishing from the branch, where nobody has reviewed the image yet; the workflow opening the second pull request, since GitHub starts no checks on one opened with a workflow's token; Renovate, since the tag is a hash and has no order; a floating tag.
**Because:** a pinned digest makes a run repeatable, and an image that breaks the checks stops at the second pull request, with main still on the old one.
**Watch for:**
- A workflow can use a new tool only from the second pull request on.
- A new Rust or pnpm version works at once: until the pin moves, rustup and pnpm download it in each job.
- If ci-image.yml fails on main, nothing moves. Run it again, or fix the inputs in another pull request.
- To go back to an older image, revert the inputs and the pin in one pull request.
- `tag.sh` also hashes ci-image.yml, so an edit to that file needs a new pin too.

### A published tag is not rebuilt
**Chose:** ci-image.yml asks ghcr.io if the tag exists. If so, it prints the digest and stops. A run by hand always rebuilds.
**Over:** rebuilding on every push that touches the inputs.
**Because:** a rebuild takes minutes and moves the tag off the digest already pinned. prune-images.yml keeps the pinned digest, with or without its tag. The check is curl against the registry, because this job runs outside the CI image and has no crane.

## Builds and caches

### CI builds everything for musl
**Chose:** the CI image sets `CARGO_BUILD_TARGET` to the machine's own musl target for clippy and the tests. What ships names its target.
**Over:** clippy and tests for the host's target, plus a separate musl build.
**Because:** the C code (SQLite, crypto) then compiles once. The target is set only in CI, so `cargo` on a Mac stays native.

### x86_64 binaries are cross-built on arm64
**Chose:** in the arm64 CI image, zig compiles the C code, and clang with lld links it against Rust's own musl. The image sets cargo's variables for this, so a workflow only names the target. Each job checks that its binary is static and for the right architecture before it is published.
**Over:** a build under emulation; publishing only from x86_64 runners.
**Because:** either architecture can then build it. With zig as the linker the binary would not be static-pie.

### One dependency cache per runner architecture
**Chose:** Swatinem/rust-cache, in GitHub's cache.
- rust-cache.yml builds the dependencies of ci.yml's jobs and saves them on main when they change. ci.yml only reads them.
- No label asks for x86_64, so rust-cache.yml starts eight copies of that job. Those that land on arm64 end at once. An hourly run tries again if none landed on x86_64.
- image.yml saves its own release caches on main. A branch reads main's caches and saves none.
- ci.yml's `prune` job deletes every cache but main's newest of each kind.
- `profile-hash.sh` puts the build profiles in each key. rust-cache leaves them out, so a changed profile would restore a stale cache and never save a new one. The whole `Cargo.toml` changes far more often than its profiles.

**Over:** saving from ci.yml's own run on main, which left the other architecture cold; one cache per job; caching our own crates, which most changes rebuild anyway.
**Because:** a warm cache cuts the tests' build on x86_64 from about 10 minutes to under 4. Restoring takes 30 to 40 s. An entry is about half a gigabyte of GitHub's 10 GB.
**Revisit if:** the runners get a lasting target folder or sccache.

## Publishing

### Only main publishes
**Chose:** image.yml's two builds run only on main, and every later job needs them. A run started by hand on a branch skips every job. relay.yml and pages.yml do the same. On a branch, ci-image.yml [builds without pushing](#a-change-to-the-image-takes-two-pull-requests), and release.yml and prune-images.yml only do a dry run.
**Over:** building Bowerbird on a branch without the push, which still leaves binaries to download from the run.
**Because:** what people can download was reviewed and passed CI.
**Watch for:** a branch runs its own copy of the workflow. One from before this rule still publishes until it is rebased.

### One image tag for amd64 and arm64
**Chose:** image.yml builds a binary per architecture in its own job. A third job joins them under one OCI index with crane. Every tag, and the digest on the `Image:` line, is the index's.
**Over:** a tag per architecture, which each user would have to pick; both builds in one job, which takes twice as long.
**Because:** Docker and Kubernetes pick the architecture from the index.

### Images are put together in a registry inside the job
**Chose:** `crane registry serve` runs in the job. Images are built and changed there. ghcr.io only gets the finished copy.
**Over:** changing and tagging images on ghcr.io; trying reads again.
**Because:** ghcr.io can answer `MANIFEST_UNKNOWN` for a manifest it accepted half a second earlier. A local registry sees its own writes.
**Revisit if:** crane learns to change an image in a tar file offline.

### `:main` only moves forward
**Chose:** `.github/main-tag.sh` moves `:main` to a build whose commit is newer on main than the commit in `:main`'s revision label. A `:main` whose commit is no longer on main moves to any build there.
**Over:** moving it only when the build's commit is still main's newest; copying on every push, so running an old run again would move `:main` back.
**Because:** a build takes long enough that main has nearly always moved on. With the first choice `:main` would stay on an old build all day.
**Revisit if:** main's image runs no longer wait for each other. The read, compare and tag would then race.

### `:main` moves only to a build that passed
**Chose:** image.yml pushes the image by digest with no tag. Its last job moves `:main` once the image is signed and the hardened restart passed. `release.sh` releases what `:main` names.
**Over:** a tag per commit, which fills a public package with tags nobody should use; moving `:main` at the push, where a build that then fails its checks could be released.
**Because:** the release needs no list of finished runs, and what is released is what people could try as `:main`.

### Packages come from GitHub alone
**Chose:** a release holds the deb and rpm files and apt's list of them. The site holds only dnf's list, which points at the release ([release.md](../release.md#packages)).
**Over:** the package files on the site, about 110 MB in every deploy and against GitHub Pages' monthly traffic limit; a package host, which is one more account to keep safe.
**Because:** `releases/latest/download/` works as an apt source as it is.
**Watch for:**
- apt's list names the deb files by the release's tag. Under `latest`, a list from yesterday would not match today's file.
- The dnf source has `repo_gpgcheck=1` and `gpgcheck=0`: the signed list holds each package's checksum. With `gpgcheck=1`, dnf 4 refuses packages signed with a new subkey, because rpm keeps the root key as it first saw it.
- dnf keeps its own copy of the public key, so `after-install.sh` renews that too.

### A failed release is done again from the start
**Chose:** `release.sh` counts from the last published release, and each of its steps can be repeated. It tries an image tag up to ten times, until the tag reads back.
**Over:** counting from the newest `v` tag, which stays after a failed publish, so the next run would find nothing to release; resuming a half-made release, which needs a record of how far it got.
**Because:** the daily run has nobody watching. The next one finishes what it left.
**What it takes:** a run that fails between the tag and the publishing leaves its draft, which only maintainers see. It is not deleted, because a lost answer can hide that it was published, and a deleted release's tag cannot be used again.

### Old images are deleted by a rule of our own
**Chose:** `.github/prune-images.sh`, each day in prune-images.yml. `image-keep.jq` holds the rule, and `image-keep-test.sh` tests it. [release.md](../release.md#how-long-an-image-stays) says what stays.
**Over:** `actions/delete-package-versions`, which does not know that an index is made of untagged versions, and would delete the platforms' images of a kept one.
**Because:** each merge adds three versions. GitHub states no limit on them, but about 80 builds a day would add some 90,000 a year.
**What it takes:** `packages: write` in that one job, which runs no dependency's code, and the Admin role on each package.

### Main's newest push waits its turn
**Chose:** GitHub's default for main's image runs (`cancel-in-progress: false`): one runs and one waits, and a newer push replaces the one that waits.
**Over:** `queue: max`, which builds every push in turn and never catches up.
**Because:** a run that has started is never canceled, so main always gets a finished image. Main cannot go ahead of a pull request's runs, because GitHub has no priority among runs on the same runners ([concurrency docs](https://docs.github.com/en/actions/how-tos/write-workflows/choose-when-workflows-run/control-workflow-concurrency)).

### The published image restarts in place under rootless runc
**Chose:** after the push, image.yml's `hardened-restart` job starts the image by digest under the CI image's runc, without root. It runs under strict settings: user 65534, a read-only root, no capabilities, no new privileges and Docker's default seccomp profile. The check reads these back from the running process, checks that a new install starts in shadow, saves active and checks that Bowerbird restarted in place. A second start hides `/proc`. There, a save must exit non-zero and name `/proc/self/exe`. ci.yml's `test` job runs the same script on the binary its tests built, so a change that breaks it is red before it merges.
**Over:** a Docker daemon or a privileged pod, which widen the runner for one check; `setpriv` on the unpacked image.
**Because:** a hardened deployment uses these settings, and runc is already in the runner image.
**What it takes:**
- runc wants the container's root mapped to the caller. The image's 65534 maps to the job user's first subordinate id, through `newuidmap`.
- A setuid `newuidmap` fails in a container without `CAP_SYS_ADMIN`. A file capability works, because it keeps the caller's uid, which owns the new namespace. install.sh sets it.
- A pod's `/proc` has masked entries, so the kernel refuses a new procfs. The container binds the pod's.
- There is no network namespace. Bowerbird serves on the pod's loopback.
- Under Docker the job container is privileged, because Docker's own profile refuses user namespaces. That gives `test` nothing new: the runner mounts Docker's socket into every job container.
- The profile is moby's `seccomp/default.json`, pinned in install.sh and resolved as dockerd does for a container with no capabilities.

**Revisit if:** job pods set `allowPrivilegeEscalation: false`, which strips the file capability.

## Dependency updates

### Renovate opens updates and merges the green ones
**Chose:** a Renovate bot runs once a day with `renovate.json`.

| Pull request | Waits | Merged by |
|---|---|---|
| cargo minor and patch; pnpm minor and patch; each major alone | until its releases are 7 days old | GitHub's auto-merge, once green |
| A fix for a known vulnerability | no | GitHub's auto-merge, once green |
| The CI image's inputs, all in one (actions, toolchain, base, tools, pnpm) | no | an agent, after it updates the sha256s in install.sh; it then [pins the new image](#a-change-to-the-image-takes-two-pull-requests) |
| Lock files, on the first of each month | no | an agent, after it reads the diff and looks up versions younger than 7 days |

- Renovate turns on auto-merge when it opens or updates a pull request, so GitHub squash-merges it as soon as the two required checks pass. If that failed, Renovate's next run merges a green one itself.
- When a run is red, ci.yml's `retry` job adds the `rebase` label. Renovate's next run then rebuilds the branch on current main.
- `retry` labels only a branch whose newest commit is Renovate's, because a rebase drops other people's commits. It never labels the CI image's.

**Over:** Dependabot, which cannot group the CI image's inputs or read install.sh; Renovate merging on its next run (`platformAutomerge: false`), which leaves a green pull request open for a day, and longer when that run updates the branch; an agent merging every pull request; a weekly window; running a failed run again, which tests the old commit without main's fixes.
**Because:** groups keep the queue short, and the tests catch an update that breaks the build. A hijacked release is usually found within days, so most updates wait 7. Renovate cannot hold back what a lock file refresh brings in, so an agent reads that one. The two required checks test every update that merges by itself. Its default of two pull requests an hour would hold some back for days, so that limit is off.
**Revisit if:** an update that passed CI breaks the running product.

### Known vulnerabilities are checked in CI and daily
**Chose:** `cargo deny check` and `pnpm audit --prod` for `ui/` run in ci.yml. `advisories.yml` checks main each day: `cargo deny`, and `pnpm audit` with dev dependencies for `ui/` and `deploy/relay`. It opens or updates one `security` issue titled `Known vulnerability: <ids>`.
**Over:** auditing dev dependencies in ci.yml too; one issue per failure.
**Because:** a new advisory on an unchanged lock file fails no pull request, so main needs its own check. Only production packages ship in the UI, and an advisory on a build tool would block every pull request. A build tool still runs beside our source, and wrangler beside the deploy token, so each day's check covers them.
**Revisit if:** a pull request adds a build tool with a known advisory, and a day is too long to wait.
