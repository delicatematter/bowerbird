# Bowerbird

One static Rust binary that finds, fetches and files media. It replaces Prowlarr, Sonarr, Radarr and Unpackerr. Agents configure and run it; humans browse.

- Design: [issue #1](https://github.com/delicatematter/bowerbird/issues/1)
- Architecture notes: [`docs/architecture/`](docs/architecture/README.md)

## Hard rules

Only a human adds, changes or removes a rule here. An agent that thinks a rule is wrong says so in an issue and keeps following it.

1. **One binary, no linked libc.** Bowerbird ships as a single statically linked executable with no runtime dependencies. A `settings.yaml`, environment variables or flags are all it needs to run.
2. **The design guides; it does not bind.** Issue #1 and the architecture notes are ideas and a place for agents to find alignment, not a spec. Do what is practical and makes sense, above all for anything not built yet. No agent should be cornered by them.
3. **Every change is a pull request.**
4. **CI runs on server** (`runs-on: server`).
5. **Agents write the code.** Pull requests and commits come only from `claude-dovys`. Humans open issues and comment.

## Approach

- **Write down the trade-off and the why.** Every decision that shapes the code gets its reason recorded. What and how are evident from the code; leave them out.
- **Architecture notes stay very lean.** Agents write them for agents, to guide future changes. They never restate the code. Rules for them: [`docs/architecture/README.md`](docs/architecture/README.md).
- **A decision and its note move together.** The pull request that makes or reverses a decision updates the note.
- **Borrow patterns, not code.** Sonarr, Radarr and Prowlarr are GPL-3.0. Read them for patterns, test cases and debugging insight; write our own code.
