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
**Chose:** the Indexer script functions (JSON, XML, HTML, dates, sizes, regex with cached patterns, URLs that keep Secret markers whole, `episode_tag`, `imdb_number`, `access(name)`) are registered on the one Engine, so placement and Rule scripts and `script_check` see them too.
**Over:** a second Engine for Indexer scripts.
**Because:** none reads a file, the network, the clock or a secret (`access` returns a marker; the zone database is compiled in), so sharing them costs nothing and `script_check` tries an Indexer script under production's limits as is.
**Revisit if:** a host function needs state or I/O: it then belongs to one caller, not the shared Engine.

### A site's local time is read in its zone, from a zone database compiled in ([#496](https://github.com/delicatematter/bowerbird/issues/496))
**Chose:** `date(text, format, zone)` reads a time with no offset in an IANA zone, from jiff's bundled database (`tzdb-bundle-always`).
**Over:** a fixed offset in the script; the host's zoneinfo.
**Because:** Tracker Three writes Budapest time, which moves an hour twice a year, so a fixed offset is wrong half the year. The binary runs from scratch with no zoneinfo, and a database read at run time would make a script's output depend on the host. The cost is a few hundred KiB and zone rules as of the jiff-tzdb release.
**Revisit if:** a zone's rules change before a jiff-tzdb release carries them, or a crate turns on jiff's `tzdb-zoneinfo` (feature unification would read the host's zoneinfo first).

### A thrown value reaches the host
**Chose:** `ScriptError::thrown` keeps what a script threw; `signed_out(msg)`, `site_said(msg)` and `changed(msg)` build values the Indexer host reads back as typed failures.
**Over:** matching on the error's message.
**Because:** Rhai wraps a thrown value per call frame and adds a position to its text; the value itself is stable.
**Revisit if:** another host needs typed failures with different words: give it its own builders, not new meanings for these.
