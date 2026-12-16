# Operations

### Explicit registration, one line per crate
**Chose:** each crate exposes `register(&mut Registry, <handles>)`; the binary calls each one.
**Over:** link-time collection (`linkme`, `inventory`), which needs no line at all.
**Because:** a new crate already needs a dependency line in the binary's `Cargo.toml`, so link-time magic saves one line and costs a hidden mechanism plus a check that it works in the static musl binary. Adding an operation inside an existing crate touches no shared file either way.
**Revisit if:** registration lines become a regular merge conflict.

### Handles live in the operation, not in a shared app state
**Chose:** an operation carries what it needs (store, clients) as fields; `CallContext` holds only per-call data.
**Over:** one `App` struct of every handle, passed to every call.
**Because:** core cannot name types from crates that depend on it, and a shared struct is a file every parallel PR would edit.
**Revisit if:** many operations need the same long list of handles.

### Surfaces in their own crates
**Chose:** `bowerbird-rest` and `bowerbird-mcp` as crates.
**Over:** all surfaces in the binary, or all in core.
**Because:** core stays free of axum and rmcp, so domain crates compile without them, and the auth and MCP work can change a surface without touching the binary.
**Revisit if:** a surface crate ends up holding nothing but a re-export.

### The binary only serves
**Chose:** `bowerbird` starts the server and takes only the four folder flags, `--help` and `--version`; settings come from `settings.yaml` and the environment. Agents call REST or MCP with a Token.
**Over:** a CLI generated from the operation list, run in-process or against a server, and MCP over stdio.
**Because:** the project (#520): agents call the API themselves. A second process opening the store is what needed cross-process locks and checks (#530). The cost: no reset of a forgotten password from the host; with one account and no other way in, the store is wiped.
**Revisit if:** an agent needs host-side recovery, such as a forgotten only password.

### MCP: one protocol revision
**Chose:** MCP `2026-07-28` (`bowerbird_mcp::SERVED`), the specification's current revision, over stateless Streamable HTTP. Any other revision is refused with `-32022` and `supported: ["2026-07-28"]`. `initialize` is refused the same way whatever revision it names, with a message saying this revision has none, since rmcp's own refusal named the served revision as unsupported.
**Over:** rmcp's default, every revision it knows, with `initialize` negotiation and sessions for the older ones.
**Because:** a product decision. The cost: a client that only knows `2025-11-25` or older cannot connect.
**Revisit if:** the specification names a newer current revision: move `SERVED` to it.

### Schemas from schemars, not rmcp's helpers
**Chose:** core generates draft 2020-12 schemas with schemars directly: input in deserialize mode and rooted at an object, output in serialize mode.
**Over:** `rmcp::handler::server::tool::schema_for_input`.
**Because:** it keeps rmcp out of core. Same settings as rmcp's helpers, so REST and MCP publish identical schemas.
**Revisit if:** rmcp's helpers start doing something our schemas need.

### MCP: unknown tool is a protocol error, failures are tool results
**Chose:** an unknown tool returns JSON-RPC `-32602`; an `internal` failure returns a JSON-RPC internal error; every other `OperationError` returns `isError: true` with the error as its JSON text, and so does an answer its operation calls refused (`Operation::refused`: a `settings_save` that wrote nothing).
**Over:** everything as `isError` results.
**Because:** the model reads tool results and can react to bad input or a missing Want; it cannot fix our bugs.
**Revisit if:** a client needs to tell bad input apart from a failed call without parsing results.

### MCP: a lean tool list, each answer once as text
**Chose:** `tools/list` and `GET /api/v1/operations` carry no output schemas; `GET /api/v1/operations/<name>` serves one with its output schema, and the MCP server's instructions name it. Every schema drops `$schema`, numeric `format` widths and `"default": null`; the tool list's input schemas also drop `"additionalProperties": false` (#1265), since a call with an unknown key is refused by name anyway. In them (#1367), an embedded Config item is a pointer to `config_schema`; a definition used once is inlined; an optional `anyOf: [T, null]` is `T`, since serde reads null as absent; a field's own description stands for its type's, unless the type is a Config item's pointer to `config_schema`. A tool answers its JSON once, as `content[0].text`, with no `structuredContent`.
**Over:** output schemas in the list (425 of 514 KB, #859); raising the 100 KB budget (#1367 took the list from 98.7 KB to 83.2 KB); the answer twice, as text and as `structuredContent`, which the specification suggests when a tool declares an output schema.
**Because:** an agent pays for `tools/list` in every session and for each answer in its context. Clients hand the model the text content; `structuredContent` serves code that validates against an output schema, and no tool declares one now. An answer's JSON names its own fields.
**Revisit if:** a client we care about reads only `structuredContent`, or agents keep fetching output schemas: then serve them over MCP.

### A tool's description picks the tool; its schemas describe the fields
**Chose:** `tools/list` stays under 100 KB and each description under 1,300 bytes (#2146). A description says what the tool does, what tells it from its neighbors, and what it refuses. An answer's fields are described in the output schema, which `GET /api/v1/operations/<name>` serves, and an input's on the field.
**Over:** raising the budget for each new operation; descriptions that walk through the answer field by field (the list reached 101.8 KB with 77 tools).
**Because:** an agent chooses a tool from the list alone and pays for it in every session, but reads an answer's fields only once it calls.
**Revisit if:** an agent picks the wrong tool because a moved sentence no longer tells two apart: put that sentence back.

### Secret inputs are `writeOnly` in the schema
**Chose:** a secret Operation input carries `#[schemars(extend("writeOnly" = true))]`.
**Over:** a core newtype for secret strings.
**Because:** `writeOnly` is standard JSON Schema, so agents reading REST and MCP schemas see the mark with no new type.

### Search text is `name`, and only `name`
**Chose:** `title_search` and `title_list` take the text to look for as `name`, the word `want_add` uses for the same thing; `query` is refused as an unknown field.
**Over:** `query`, or accepting both.
**Because:** an agent that searches and then adds passes the same field along. Two spellings for one input means two to document and test, and the schema stops saying which is right.
**Revisit if:** a search operation gains free text that is not a Title's name.

### `want_add` answers before the match
**Chose:** `want_add` stores the Want and answers with the Title as given; the worker's match fills year, ids and Parts in turn, one Want a minute (`want_matched`). `match_at` on `want_add`, `want_get` and `want_list` says when a pending Want's turn is due: the earliest, not a promise, since show refreshes share the match pacer and the worker takes it on its next tick (#883).
**Over:** looking the Title up inside `want_add` when the caller gives an id.
**Because:** the wants crate does not reach the Metadata source, and a call that waits on the source fails when the source does. The UI follows `want_add` with `want_match` when it has an id.
**Revisit if:** agents keep reading the answer as final.

### `want_match` answers a Want matched meanwhile
**Chose:** `want_match` on a Want already matched to the Title its ids name answers that Want with `change` null. Ids naming another Title are a conflict (#1871).
**Over:** a conflict for every matched Want, and the UI skipping `want_match` while the worker is due.
**Because:** `want_add` wakes the worker, which usually matches before the UI's `want_match` arrives. A conflict left the page reading Not matched beside a Matched Event. The page cannot tell from its clock whether the worker took the Want.
**Revisit if:** the worker stops waking on `want_added`.

### `show`, not `series`, names the Kind
**Chose:** the Kind is `show`; `series` is refused with an error naming `show`, never an alias.
**Over:** `series`, Sonarr's word; accepting both.
**Because:** people, the UI, the docs and the Classifier's tag all say show, and TMDB says `tv`, so no outside word is shared anyway. Two accepted words would split scripts and stored rows between spellings.
**Revisit if:** agents trip over the refusal often; the error already names the right word.

### One Page for every list; the event log also pages by Event id
**Chose:** every list operation takes `offset` and `limit` (`bowerbird_core::Page`: 1 to 500, default 100) and answers `items`, `total` and `next_offset`. `event_list` also takes `before` and `after`, an Event id each (#778), and `oldest_first` (#915). A read that answers a list without a Page is named with its reason in `crates/bowerbird/src/lists.rs`, or the test fails.
**Over:** each crate's own `limit` check and default and its own list field; offset alone for the log.
**Because:** an agent pages one list and knows them all. Offset on the log broke once a year of Events was kept: "since I last looked" shifts as Events arrive, and paging back to the oldest walks every skipped row. A `before`/`after` Event id is read as the log's `seq`, so nothing shifts it and the read starts at an index. Retention can delete that Event, which answers not_found rather than an empty page. `job_list` keeps offset alone: Jobs are 90 days and change state, so an id is no position. Activity pages ended Jobs by offset: a Job that moved up meanwhile comes twice and is shown once, by id; one skips only when retention deletes a Job between pages.
**Revisit if:** Activity's ended Jobs skip or repeat often enough to notice.

### Events leave by `event_list`, not pushed
**Chose:** a reader of every Event follows `event_list` and keeps its own cursor, as the operation's description says (#915).

**Over:** a Sink that POSTs each Event to a receiver, signed, with retries.
**Because:** a reader that pulls needs no receiver, signing, retries or delivery state in Bowerbird, and an agent reads the log the same way.

### A write answers what it did
**Chose:** `title_set`, `want_set` and `warning_answer` answer the record beside what followed: the Event's `change` words, the Jobs started, a reason word when nothing was searched (`not_searched`), the Want a `file_gone` answer made and the search it started.
**Over:** the bare record, with the outcome only in the Event log.
**Because:** an agent branched on what its own call did by reading `event_list` (#783). Reusing the Event's words keeps one text for the page and the agent.
**Revisit if:** a write's outcome grows past what its Event says.

### A search that would search nothing says why
**Chose:** `want_search` on a Title it could not search (no Tracker, a read-only Media path, no Media path), plan or not, starts nothing and answers `not_searched`, the reason word `title_set` already answers. Each Want as served (`want_add`, `want_list`, `want_get`) carries the same word from the same rule (`NotSearched::of`), and the pages read it.
**Over:** a 409, a Job started only to fail Search, or a page that reads `tracker_list` or the Media path's state itself (#766, #861).
**Because:** an agent asking why nothing downloads had to piece it together from four other operations, while the Wants page worked it out on its own; a search that cannot run is a state it can name, not a failure.
**Revisit if:** an answer needs to say which Parts it would search once the reason clears.

### A Schedule is named by its name or its id
**Chose:** `schedule_id` on `schedule_set` and `schedule_run` takes `missing_search` as readily as the id (`ScheduleRef`).
**Over:** the name as the id, which re-keys stored Schedules, their runs and Events.
**Because:** the five names are fixed and unique, and are what a person says; the stored id costs nothing to keep accepting.
**Revisit if:** Schedules become user-defined, so a name can repeat.

### A repeat changes nothing and says so
**Chose:** a write given what is already so writes nothing, logs no Event and answers `change` null; `change` otherwise says what it did, as `title_set` and `want_set` answered first. `EXEMPT` in `repeats.rs` lists every write without it and why (#899). A repeated `want_add` changes only the fields it names that differ, each as its own operation would; a field left out keeps its value.
**Over:** replaying the call's defaults over what a person set since, and logging every call; a `changed` flag, which says less than the words and would be a second field beside `title_set`'s.
**Because:** an agent retries a call it is unsure went through (#860 reset a Profile that way), and the log is what changed: a repeat changed nothing (#865). One field means a retry is read the same way on every write.
**Revisit if:** a repeat must redo something, such as retrying a match; give that its own operation.

### Ignores are undone through `library_ignore`
**Chose:** `library_ignore` takes `undo`, and `library_unmatched` answers `ignored` by Media path.
**Over:** a `library_unignore` operation and a separate read.
**Because:** the smallest change: one more field on the write and on the read an agent already uses when settling what a scan left. The Library's Unmatched tab lists only what a scan could not match, so it has no place for ignores and shows none.
**Revisit if:** people need to undo ignores from a page.
