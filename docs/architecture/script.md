# Script

### One entry function per call, no top-level code
**Chose:** a caller names a Script function that takes one input and returns one value; top-level statements, `const` included, never run.
**Over:** running the whole Script with variables pushed into its scope.
**Because:** input and output become typed at the boundary (serde both ways), a Script can hold several entry points, and nothing runs on load that the limits would have to cover.
**Revisit if:** Scripts need shared setup that is too costly to repeat per call.

### Wall time checked between operations
**Chose:** a per-call deadline read every 1024 Rhai operations.
**Over:** a watchdog thread, or no wall-time limit.
**Because:** Rhai can only stop a Script from its progress callback, and reading the clock on every operation costs more than the operation.
**Revisit if:** a host function can block: the deadline cannot interrupt it, so it needs its own timeout.

### Host functions are pure and shared by every Script
**Chose:** the Indexer script functions (JSON, XML, dates without a zone database, sizes, regex with cached patterns, URLs that keep Secret markers whole, `episode_tag`, `imdb_number`, `access(name)`) are registered on the one Engine, so placement and Rule scripts and `script_check` see them too.
**Over:** a second Engine for Indexer scripts.
**Because:** none reads a file, the network, the clock or a secret (`access` returns a marker), so sharing them costs nothing and `script_check` tries an Indexer script under production's limits as is. No HTML yet: its parser's MPL-2.0 dependencies wait for the first site that needs it (#327).
**Revisit if:** a host function needs state or I/O: it then belongs to one caller, not the shared Engine.

### A thrown value reaches the host
**Chose:** `ScriptError::thrown` keeps what a script threw; `signed_out(msg)`, `site_said(msg)` and `changed(msg)` build values the Indexer host reads back as typed failures.
**Over:** matching on the error's message.
**Because:** Rhai wraps a thrown value per call frame and adds a position to its text; the value itself is stable.
**Revisit if:** another host needs typed failures with different words: give it its own builders, not new meanings for these.
