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

### Surfaces in their own crates, CLI in the binary
**Chose:** `bowerbird-rest` and `bowerbird-mcp` as crates; the CLI is part of the binary.
**Over:** all surfaces in the binary, or all in core.
**Because:** core stays free of axum and rmcp, so domain crates compile without them, and the auth and MCP work can change a surface without touching the binary. The CLI is the binary's own argument parsing.
**Revisit if:** a surface crate ends up holding nothing but a re-export.

### Schemas from schemars, not rmcp's helpers
**Chose:** core generates draft 2020-12 schemas with schemars directly: input in deserialize mode and rooted at an object, output in serialize mode.
**Over:** `rmcp::handler::server::tool::schema_for_input`.
**Because:** it keeps rmcp out of core. Same settings as rmcp's helpers, so REST and MCP publish identical schemas.
**Revisit if:** rmcp's helpers start doing something our schemas need.

### MCP: unknown tool is a protocol error, failures are tool results
**Chose:** an unknown tool returns JSON-RPC `-32602`; an `internal` failure returns a JSON-RPC internal error; every other `OperationError` returns `isError: true` with the error as structured content.
**Over:** everything as `isError` results.
**Because:** the model reads tool results and can react to bad input or a missing Want; it cannot fix our bugs.
**Revisit if:** a client needs to tell bad input apart from a failed call without parsing results.

### Secret inputs are `writeOnly` in the schema
**Chose:** a secret Operation input carries `#[schemars(extend("writeOnly" = true))]`; the CLI turns it into `--<input>-stdin` or `BOWERBIRD_<INPUT>` and refuses it in `--json`.
**Over:** a core newtype for secret strings, or a list of names in the CLI.
**Because:** `writeOnly` is standard JSON Schema, so agents reading REST and MCP schemas see the same mark the CLI acts on, with no new type. A flag would put the value in `ps` and shell history.

### Search text is `name`, and only `name`
**Chose:** `title_search` and `title_list` take the text to look for as `name`, the word `want_add` uses for the same thing; `query` is refused as an unknown field.
**Over:** `query`, or accepting both.
**Because:** an agent that searches and then adds passes the same field along. Two spellings for one input means two to document and test, and the schema stops saying which is right.
**Revisit if:** a search operation gains free text that is not a Title's name.

### `want_add` answers before the match
**Chose:** `want_add` stores the Want and answers with the Title as given; the worker's match fills year, ids and Parts seconds later (`want_matched`), and the description says so.
**Over:** looking the Title up inside `want_add` when the caller gives an id.
**Because:** the store crate does not reach the metadata source, and a call that waits on TMDB fails when TMDB does. The UI already follows `want_add` with `want_match` when it has a `tmdb_id`.
**Revisit if:** agents keep reading the answer as final.

### `show`, not `series`, names the Kind
**Chose:** the Kind is `show`; `series` is refused with an error naming `show`, never an alias.
**Over:** `series`, Sonarr's word; accepting both.
**Because:** people, the UI, the docs and the Classifier's tag all say show, and TMDB says `tv`, so no outside word is shared anyway. Two accepted words would split scripts and stored rows between spellings.
**Revisit if:** agents trip over the refusal often; the error already names the right word.

### One Page for every list
**Chose:** every list operation takes `offset` and `limit` (`bowerbird_core::Page`: 1 to 500, default 100) and answers `items`, `total` and `next_offset`; `job_list` and `event_list` dropped their `before` cursor for it. A read that answers a list without it is named with its reason in `crates/bowerbird/src/lists.rs`, or the test fails.
**Over:** each crate's own `limit` check and default (50 in some, 100 in others) and its own list field (`titles`, `jobs`); a cursor for the logs.
**Because:** an agent pages one list and knows them all, and one check means one error message. A cursor would have been one more input for two lists; offset on a newest-first log shows an item twice when new ones arrive between pages, which ids dedupe. The two fields sit in each input rather than a flattened struct because serde will not flatten into an input that refuses unknown fields.
**Revisit if:** someone pages deep into a log and the repeats or the `OFFSET` scan cost show.
