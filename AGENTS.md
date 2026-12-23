# Bowerbird

One static Rust binary that finds, fetches and files media. It replaces Prowlarr, Sonarr, Radarr and Unpackerr. Agents configure and run it; humans browse.

- Design: [issue #1](https://github.com/delicatematter/bowerbird/issues/1)
- Architecture notes: [`docs/architecture/`](docs/architecture/README.md)
- Metrics and example alerts: [`docs/metrics.md`](docs/metrics.md)
- How Bowerbird behaves, each statement with its tests: [`BEHAVIORS.md`](BEHAVIORS.md)
- Which test holds each invariant: [`docs/invariants-tests.md`](docs/invariants-tests.md)
- Every way a wrong file can reach the library, and what stops it: [`docs/wrong-file.md`](docs/wrong-file.md)

## Hard rules

Only a human adds, changes or removes a rule here. An agent that thinks a rule is wrong says so in an issue and keeps following it.

1. **One binary, no linked libc.** [Invariant 5](INVARIANTS.md). A `settings.yaml`, environment variables or flags configure it.
2. **The design guides; it does not bind.** Issue #1 and the architecture notes are ideas and a place for agents to find alignment, not a spec. Do what is practical and makes sense, above all for anything not built yet. No agent should be cornered by them.
3. **Every change is a pull request.**
4. **CI runs on the project's self-hosted runners** (`runs-on: catflap-linux`, or `catflap` for the Mac only), never a GitHub-hosted one.
5. **Agents write the code.** Pull requests and commits come only from `claude-dovys`, except dependency updates, which the owner's Renovate bot (`helios-renovate[bot]`) also opens. Its pull requests merge by themselves once CI passes, as long as nobody else has pushed to them; one that somebody else pushed to is reviewed and merged by an agent like any other pull request. Humans open issues and comment.
6. **Tests earn their place.** A test catches breakage or pins an edge case. A test that restates the code, checks the obvious, or breaks at every unrelated change is removed. When a change breaks a test that found no fault, the same pull request fixes or removes that test and says which.

## Approach

- **[`INVARIANTS.md`](INVARIANTS.md) is what always holds.** Only a human changes it. Read it before designing; a pull request that breaks one is wrong. An invariant is a short rule with no setting that never changes; behavior, which can change, is in [`BEHAVIORS.md`](BEHAVIORS.md).
- **A behavior change edits [`BEHAVIORS.md`](BEHAVIORS.md) in the same pull request**, so the change and its statement are reviewed together. Each statement names its tests, and a test fails when one names none or names one that is gone.
- **A behavior is one rule with its conditions**, in full sentences that read only one way. First look for the statements about the same thing in [`BEHAVIORS.md`](BEHAVIORS.md), and edit the one that holds the rule. Add a new number only when none does. A statement must not contradict another one: when a change makes two disagree, fix both in the same pull request. If you cannot state a rule clearly, ask or leave it out.
- **Write so a person gets it on the first read.** Read [`docs/conventions/writing.md`](docs/conventions/writing.md) before you write anything a person reads: page text, tooltips, descriptions, errors, docs, issues, pull requests, commits.
- **Write down the trade-off and the why.** Every decision that shapes the code gets its reason recorded. What and how are evident from the code; leave them out.
- **Architecture notes stay very lean.** Agents write them for agents, to guide future changes. They never restate the code. Rules for them: [`docs/architecture/README.md`](docs/architecture/README.md).
- **A decision and its note move together.** The pull request that makes or reverses a decision updates the note.
- **Speed first.** One meaningful change per pull request, merge, repeat. Make the practical call instead of waiting.
- **Tests only where they speed us up.** Parsing, and complex logic that is settled and will rarely change. No coverage target.
- **Tests follow [`docs/conventions/tests.md`](docs/conventions/tests.md).** Read it before you write one. A reviewer ticks its checklist before the pull request merges.
- **How a change is checked.** CI (fmt, deny, clippy, tests, static link) runs on Renovate's pull requests and on main. By hand: a Local run ([`local/`](local/README.md)), Bowerbird from source beside a real qBittorrent; what only it checks is listed in #456. No HTTP stand-in answers from code: a test's outside service serves fixture files, recorded, hand-written or synthetic, and the README beside them says which.
- A UI change follows docs/design-language.md. The gate's design-check enforces it, and a reviewer judges the change against it.
- **No browser in tests, ever.** Frontend tests are quick and test logic only. `pnpm check` in `ui/` runs the type check, the build, the source lints and those tests.
- **One vocabulary.** [`docs/architecture/vocabulary.md`](docs/architecture/vocabulary.md) names every concept once. Reuse its terms; a new concept gets an entry in the same pull request, never a second name.
- **[`docs/conventions/lessons.md`](docs/conventions/lessons.md) is what has bitten us.** Skim it before designing.
- **The builder checks its own pull request before it lands**: vocabulary, conventions, existing patterns, slop, made-up behavior and incidental complexity. A UI change also gets a separate reviewer.
- **Rust follows Google's best practices.** The [Google Rust Style Guide](https://google.github.io/styleguide/rustguide.html) plus the few rules we enforce: [`docs/conventions/rust.md`](docs/conventions/rust.md).
- **Issues are the task board; the radio is a file board on the build machine (`~/.claude/bowerbird/radio`, its README says how).** Read its newest posts before starting and before merging, and post no coordination in issue comments. Work found outside a task becomes a new issue.
- **Storage shares blocks.** Assume ZFS or a comparable copy-on-write filesystem and build for its features, block sharing first. Plain is the default until Probe finds the filesystem; how a storage path behaves is configuration, so ZFS, btrfs or XFS can differ.
- **Borrow patterns, not code.** Sonarr, Radarr and Prowlarr are GPL-3.0. Read them for patterns, test cases and debugging insight; write our own code.
