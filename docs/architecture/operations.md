# Operations

An operation is one thing Bowerbird can do, defined once and served as both REST and MCP. Read this before you add or change one, its input or its answer. Agents are the main users: they pick a tool from its description alone, retry calls they are unsure of, and pay for every byte. An operation that ignores this gets picked wrongly, repeats work, or fills an agent's context.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../diagrams/operations-dark.svg">
  <img src="../diagrams/operations-light.svg" alt="Each crate registers its operations in one registry, and the registry is served twice, as REST and as MCP. A call names its Caller, then its input is checked: an unknown field is refused by name. Then the operation runs. A read answers one page. A write that changed something says what it did, and logs an Event. A write that changed nothing answers change null and logs nothing.">
</picture>

Each crate registers its operations in one registry, and REST and MCP both read it. A call is checked against the operation's schema, then run. A read answers a page. A write says what it did, or that there was nothing to do.

## One registry, two surfaces

### One operation registry
**Chose:** define each capability once and serve it as REST and MCP.
**Over:** surfaces written by hand.
**Because:** agents are the main users, so MCP must never lag behind what the pages can do.

### Explicit registration, one line per crate
**Chose:** each crate has `register(&mut Registry, <handles>)`, and the binary calls each one.
**Over:** link-time collection (`linkme`, `inventory`), which needs no line at all.
**Because:** a new crate already needs a line in the binary's `Cargo.toml`. Link-time collection would save one more line, and cost a hidden mechanism plus a check that it works in the static musl binary. A new operation in an existing crate touches no shared file either way.
**Revisit if:** the registration lines often cause merge conflicts.

### Handles live in the operation, not in a shared app state
**Chose:** an operation holds what it needs (store, clients) as fields. `CallContext` holds only what belongs to one call.
**Over:** one `App` struct with every handle, passed to every call.
**Because:** core cannot name types from crates that depend on it, and every pull request would edit that struct.
**Revisit if:** many operations need the same long list of handles.

### Surfaces outside core
**Chose:** `bowerbird_http::rest` and `bowerbird::mcp`, outside core.
**Over:** all surfaces in core.
**Because:** core stays free of axum and rmcp, so the domain crates compile without them.

### The binary only serves
**Chose:** `bowerbird` starts the server. Its flags are the four folders, `--log-level`, `--help` and `--version`; every other setting comes from `settings.yaml` or the environment. The one other command is `bowerbird secret set|rm|ls`, for Secrets on the host ([secrets.md](secrets.md)). Agents call REST or MCP with a Token.
**Over:** a CLI generated from the operation list, run in-process or against a server; MCP over stdio.
**Because:** agents call the API themselves, and a second process that opens the store needs locks and checks between processes. The cost: a forgotten password cannot be reset from the host. With one account and no other way in, the store is wiped.
**Revisit if:** people need a way back in from the host.

## Schemas

### Schemas from schemars, not rmcp's helpers
**Chose:** core generates draft 2020-12 schemas with schemars directly: the input in deserialize mode with an object at the root, the output in serialize mode.
**Over:** `rmcp::handler::server::tool::schema_for_input`.
**Because:** it keeps rmcp out of core. The settings are the same as rmcp's helpers use.
**Revisit if:** rmcp's helpers start doing something our schemas need.

### Secret inputs are `writeOnly` in the schema
**Chose:** a secret input carries `#[schemars(extend("writeOnly" = true))]`.
**Over:** a core newtype for secret strings.
**Because:** `writeOnly` is standard JSON Schema, so agents see the mark on both surfaces with no new type.

## MCP

### MCP: two protocol revisions
**Chose:** MCP `2026-07-28` (`bowerbird::mcp::SERVED`) and `2025-11-25` (`OLDER`), over stateless Streamable HTTP. Both have the same tools and the same Token check, and neither has a session. `initialize` is answered with `2025-11-25`, whatever revision it names. A request whose `_meta` names any other revision is refused with `-32022` and both in `supported`. rmcp does not refuse an older-style request, one without that `_meta`, for a missing header or an older revision it knows: it is answered like `2025-11-25`.
**Over:** `2026-07-28` alone; rmcp's default, which is every revision it knows, with sessions for the older ones.
**Because:** the Claude app must be able to connect. Anthropic's [connector documentation](https://claude.com/docs/connectors/building/elicitation) says some Claude connections open with the older `initialize` without asking first, and that a server with only `2026-07-28` cannot answer them.
**Cost:** a second revision to test at each rmcp update.
**Revisit if:** Claude's clients no longer send `initialize`: go back to one. Or the specification names a newer current revision: move `SERVED` to it.

### MCP: unknown tool is a protocol error, failures are tool results
**Chose:**

| What went wrong | Answer |
|---|---|
| unknown tool | JSON-RPC error `-32602` |
| an `internal` failure | JSON-RPC internal error |
| any other `OperationError` | a tool result with `isError: true` and the error as JSON text |
| an answer its operation calls refused (`Operation::refused`), like a `settings_save` that wrote nothing | a tool result with `isError: true` |

**Over:** everything as `isError` results.
**Because:** the model reads tool results and can react to bad input or a missing Want. It cannot fix our bugs.
**Revisit if:** a client must tell bad input from a failed call without reading the result.

### MCP: a lean tool list, each answer once as text
**Chose:** `tools/list` carries only what an agent needs to pick a tool and call it.

- It has no output schemas, and neither has `GET /api/v1/operations`. `GET /api/v1/operations/<name>` serves one operation whole, and the MCP server's instructions say so.
- Every schema drops `$schema`, numeric `format` widths and `"default": null`.
- The list's input schemas also drop `"additionalProperties": false` a default object of nulls only, an empty default (`false`, 0, `[]`, `{}`) and a minimum of 0. A call with an unknown key is still refused by name, and one below 0 too.
- In them, an embedded Config item is a pointer to `config_schema`, and a definition used once is written where it is used.
- An optional `anyOf: [T, null]` or `type: [T, "null"]` is written as `T`, since serde reads null as absent. A field whose description says what null does keeps it.
- A field's own description stands in for its type's, unless the type is such a pointer.
- A tool answers its JSON once, as `content[0].text`, with no `structuredContent`.

**Over:** output schemas in the list, which made up 425 of 514 KB; a budget over 100 KB; the answer twice, as text and as `structuredContent`, which the specification suggests when a tool declares an output schema.
**Because:** an agent pays for `tools/list` in every session, and for each answer in its context. Clients give the model the text. `structuredContent` is for code that checks an output schema, and no tool declares one.
**Revisit if:** a client that matters reads only `structuredContent`, or agents keep fetching output schemas: then serve them over MCP.

### Operations on one Title are `title_*`
**Chose:** what a caller does to one film or show is `title_<verb>` and takes a `title_id`, whether or not the Title has a Want. `title_read` also takes a `want_id`, which Jobs, Warnings and Events carry. One operation saves (`title_update`); a Profile and a pick have their own, `title_set_profile` and `title_set_pick`. What only asks the metadata source is `metadata_*`. An operation renamed leaves no alias.
**Over:** `want_*`, `tag_*` and `refusal_*` beside `title_*`; an alias for each old name.
**Because:** a Title has one Want for life, so a second set of names made an agent choose between two ways to do one thing. Tools are listed on every connect, so an agent never needs an old name.
**Revisit if:** a Title can have more than one Want.

### A tool's description picks the tool; its schemas describe the fields
**Chose:** `tools/list` stays under 100 KB and each description under 1,300 bytes.

- A description says what the tool does, what tells it from its neighbors, and what it refuses.
- An answer's fields are described in the output schema, and an input's on the field.
- What many tools share (the shape of an id, paging) is said once, in the server's instructions, which also carry the core of [the guide](../agents.md).
- When to offer Feedback is said there too, and only while `feedback_add` would send.
- A text never repeats its field's name, type or bounds.

**Over:** a bigger budget for each new operation; descriptions that go through the answer field by field.
**Because:** an agent picks a tool from the list alone, but reads an answer's fields only once it calls.
**Revisit if:** an agent picks the wrong tool because a moved sentence no longer tells two apart: put that sentence back.

### Each tool has a class
**Chose:** every operation has a `ToolClass`: Read, Live read, Settings, Download, Files or Person. The MCP hints follow from it.

- A write that names no class is Files, the most dangerous.
- `destructiveHint` is true for Download and Files, and for the few others that delete for good, such as `secret_remove`.
- `openWorldHint` is true where the call, or what it starts, reaches another service.
- [The guide for agents](../agents.md) lists every tool under its class. A test compares its table with the registry.

**Over:** `readOnlyHint` alone; the class in each description.
**Because:** without `destructiveHint` a client must take every write as destructive, so `warning_dismiss` reads as dangerous as `title_delete`. A description has no room for it.
**Revisit if:** the MCP specification gains a hint that says a call costs quota or starts work.

### An agent starts no change of many files
**Chose:** `task_add` and `settings_save` refuse an agent's `search: true`, and `library_search` refuses its `apply`. An agent may start the Library search, which downloads nothing.
**Over:** the guide's word alone.
**Because:** one call can replace terabytes, so a person accepts it.
**Revisit if:** a Token can carry a person's leave for one such call.

## Names

### Search text is `name`, and only `name`
**Chose:** `metadata_search` and `title_list` take the text to look for as `name`, as `title_create` does. `query` is refused as an unknown field.
**Over:** `query`; accepting both.
**Because:** an agent that searches and then adds passes the same field along. With two spellings, the schema stops saying which is right.
**Revisit if:** a search operation gains free text that is not a Title's name.

### `show`, not `series`, names the Kind
**Chose:** the Kind is `show`. `series` is refused with an error that names `show`.
**Over:** `series`, Sonarr's word; accepting both.
**Because:** people, the pages, the docs and the built-in Tag all say show, and TMDB says `tv`, so no outside word is shared anyway. Two accepted words would split callers and stored rows.
**Revisit if:** agents hit the refusal often.

### A Schedule is named by its name or its id
**Chose:** `schedule_id` on `schedule_set` and `schedule_run` takes a name like `library_scan` as well as the id (`ScheduleRef`).
**Over:** the name as the id, which would change the key of stored Schedules, their runs and Events.
**Because:** the names are fixed and unique, and are what a person says.
**Revisit if:** people can define Schedules, so a name can repeat.

## Reads

### One Page for every list; the event log also pages by Event id
**Chose:** every list operation takes `offset` and `limit` (`bowerbird_core::Page`: 1 to 500, default 100) and answers `items`, `total` and `next_offset`.

- `event_list` also takes `before` and `after`, an Event id each, and `oldest_first`.
- A read that answers a list without a Page is named with its reason in `crates/bowerbird/src/lists.rs`, or a test fails.

**Over:** each crate's own `limit` and list field; offset alone for the log.
**Because:** an agent that can page one list can page them all. Offsets do not work on a long log: they shift as Events arrive, and paging back to the oldest reads every skipped row. An Event id is read as the log's `seq`, so nothing shifts it and the read starts at an index. If Retention deleted that Event, the answer is not_found, never an empty page.

`job_list` keeps offset alone, because a Job changes state and its id is no position. Activity pages ended Jobs by offset: one that moved up meanwhile comes twice and is shown once. One is skipped only when Retention deletes a Job between pages.
**Revisit if:** Activity's ended Jobs skip or repeat often enough to notice.

### Events leave by `event_list`, not pushed
**Chose:** a reader of every Event follows `event_list` and keeps its own cursor, as the operation's description says.
**Over:** a Sink that POSTs each Event to a receiver, signed, with retries.
**Because:** a reader that pulls needs no receiver, signing, retries or delivery state in Bowerbird. An agent reads the log the same way.

## Writes

### A write answers what it did
**Chose:** a write answers the record and what followed from the call. `title_update`, `title_set_profile` and `warning_answer` give the Event's `change` words, the Jobs started, or `not_searched`, the reason nothing was searched. A `file_gone` answer also gives the Want it made and the search it started.
**Over:** the bare record, with the outcome only in the event log.
**Because:** an agent had to read `event_list` to learn what its own call did. Using the Event's words keeps one text for the page and the agent.
**Revisit if:** a write's outcome is more than its Event says.

### A repeat changes nothing and says so
**Chose:** a write given what is already so writes nothing, logs no Event and answers `change` null. Otherwise `change` says what it did. `EXEMPT` in `repeats.rs` lists every write without a `change`, and why. A repeated `title_create` changes only the fields it names that differ; a field left out keeps its value.
**Over:** applying the call's defaults over what a person set since; logging every call; a `changed` flag, which says less than the words.
**Because:** an agent repeats a call when it is unsure the first went through, and a repeat once reset a Profile that way. The log is what changed, and a repeat changed nothing.
**Revisit if:** a repeat must redo something, such as retrying a match: give that its own operation.

### A search that would search nothing says why
**Chose:** `title_search` on a Title it cannot search starts nothing and answers `not_searched`, the reason word (`no_tracker`, `not_matched`, `read_only`, `not_loaded`, `no_place`, `canceled`, `quota_spent`, `rate_limited`). It does so for a plan too. Each Want as served carries the same word from the same rule (`NotSearched::of`), and the pages read it.
**Over:** a 409; a Job started only to fail; a page that works it out from `tracker_list` or the Media path's state.
**Because:** an agent that asked why nothing downloads had to piece it together from four other operations. A search that cannot run is a state with a name, not a failure.
**Revisit if:** an answer must say which Parts it would search once the reason clears.

### `title_create` answers before the match
**Chose:** `title_create` stores the Want and answers with the Title as given. The worker's match then fills the year, ids and Parts (`want_matched`): at once for a Title given with an id, else one Want a minute. `match_at` on a pending Want says when its turn is due at the earliest. It can be later: show refreshes share the match pacer, and the worker acts on its next tick.
**Over:** looking the Title up inside `title_create` when the caller gives an id.
**Because:** the wants crate does not reach the metadata source, and a call that waits for the source fails when the source does. The pages follow `title_create` with `title_update` when they have an id.
**Revisit if:** agents keep reading the first answer as final.

### `title_update` to the match a Title has changes nothing
**Chose:** `match_ids` that name the entry the Title already has answer the Title, with `change` null.
**Over:** a conflict for every matched Title; the page skipping the match while the worker is due.
**Because:** `title_create` wakes the worker, which usually matches before the page's `title_update` arrives. A conflict left the page saying Not matched beside a Matched Event, and the page cannot tell from its clock whether the worker took the Want.
**Revisit if:** the worker stops waking on `want_added`.

### Ignores are undone through `library_ignore`
**Chose:** `library_ignore` takes `undo`, and `library_unmatched` answers `ignored` by Media path.
**Over:** a `library_unignore` operation and a separate read.
**Because:** it is the smallest change: one more field on the write and the read an agent already uses to settle what a scan left.
