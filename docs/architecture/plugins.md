# Plugins and Scripts

This doc says how Bowerbird calls the parts behind a trait (a metadata source, a site, a download client) and how it runs a Script. Read it before you add or change a plugin trait, a host function or a Script limit. Without it, it is easy to add a trait that cannot be picked at run time, or a host function that lets a Script run past its limits.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../diagrams/plugins-dark.svg">
  <img src="../diagrams/plugins-light.svg" alt="The engine calls each outside part through a trait in core, and Config and settings pick what stands behind it at run time. Adapters, behind IndexerProtocol, run as Rhai Scripts. The Script host calls one function with one input, under limits. It gives back a typed value, a typed failure the Script threw, or a Script error for a limit hit or a fault.">
</picture>

The engine knows only the traits. Config and settings pick what stands behind each one while Bowerbird runs. Placing, unpacking and reading a video file are traits too. One of them, `IndexerProtocol`, is filled by Adapters, and an Adapter's logic is a Script. What an Adapter must do is in [indexers.md](indexers.md). An Automation's code is a Script too, with functions of its own ([automations.md](automations.md)).

## Plugin traits

### Async methods return boxed futures
**Chose:** async plugin methods return `futures::future::BoxFuture<'_, Result<_, OperationError>>`. Implementations write `async move { … }.boxed()`.
**Over:** the `async-trait` macro; native `async fn` in traits.
**Because:** a trait with a native `async fn` cannot be `dyn`, and plugins are picked at run time. `async-trait` writes the same boxed future, but a macro hides the signature from readers and tools. `futures` is already in core.
**Revisit if:** stable Rust makes `async fn` traits `dyn`-compatible.

### Traits, and the types that cross them, live in core
**Chose:** every plugin trait is in `bowerbird_core::plugin`. So is the data that crosses it, except `Release`, `ParsedRelease` and `Profile`, which are at the root of `bowerbird-core`. Other crates hold only implementations.
**Over:** a `bowerbird-plugin` crate; each trait in the crate that first implemented it.
**Because:** a plugin then needs one light dependency, and code can read a `ParsedRelease` without compiling the parser's regexes. A separate crate would be a second dependency for everyone.
**Revisit if:** core's compile time starts to hurt the crates that use it.

### Every plugin fails with `OperationError`
**Chose:** one error type for every trait that fails, but for `ContainerReader`, whose `ReadFailure` says what is wrong with a file.
**Over:** an error type per trait.
**Because:** a Step's failure is stored in its step result and shown on every surface, and all of those already show an `OperationError`. Its kind tells the engine to try again (`unavailable`) or to ask for help.

### Parsing, matching and Rules are sync
**Chose:** plain `fn`. They read only what they are given.
**Over:** async everywhere, to be uniform.
**Because:** Script calls are sync, and a sync chain is simpler to run and test.

## Scripts

### Rhai for scripting
**Chose:** Rhai for Adapters and Automations.
**Over:** Luau, through `mlua`.
**Because:** Rhai is pure Rust, so no C++ is compiled into the binary. It has no I/O of its own to lock away.
**Revisit if:** agents write Rhai clearly worse than they would Lua.

### A call runs one function, and no top-level code
**Chose:** a caller names a function, which takes one input and returns one value. Top-level statements never run, `const` included.
**Over:** running the whole Script with variables put into its scope.
**Because:** input and output are typed at the edge, through serde. A Script can hold several entry functions. Nothing runs on load that the limits would have to cover.
**Revisit if:** Scripts need shared setup that costs too much to repeat on each call.

### Wall time is checked between operations
**Chose:** each call has a deadline, read every 1024 Rhai operations.
**Over:** a watchdog thread; no wall-time limit.
**Because:** Rhai can stop a Script only from its progress callback. Reading the clock on every operation would cost more than the operation. The deadline cannot stop a host function, so one that may run long calls `check_deadline` or keeps a limit of its own, as HTML parsing does.
**Revisit if:** a host function must wait on something outside the process.

### Host functions are pure, and every Adapter gets the same ones
**Chose:** an Adapter's host functions are registered once, on one Rhai Engine: JSON, HTML, dates, relative times, sizes, numbers, regex with cached patterns, URLs that keep Secret markers whole, `episode_tag` and `access(name)`. `adapter_check` gets the same ones. An Automation's functions are on an Engine of their own.
**Over:** an Engine for each Adapter; one Engine for Adapters and Automations.
**Because:** none reads a file, the network, the clock or a Secret. `access` returns a marker, and the time zones are compiled in. A relative time such as "2 hours ago" counts back from the answer's `received_at`, which is input, so a kept fixture reads the same later. So sharing costs nothing, and `adapter_check` runs an Adapter just as production does.
**Revisit if:** a host function needs state or I/O. It then belongs to one caller, not to the shared Engine.

### A site's local time is read in its own zone
**Chose:** `date(text, format, zone)` reads a time with no offset in an IANA zone. The zones come from the database jiff bundles (`tzdb-bundle-always`).
**Over:** a fixed offset in the Adapter; the host's zoneinfo.
**Because:** some sites write local time, and where the clocks change a fixed offset is wrong half the year. The image is built from scratch and has no zoneinfo. A database read at run time would also make an Adapter's output depend on the host. The cost is a few hundred KiB, and zone rules only as new as the jiff-tzdb release.
**Revisit if:** a zone's rules change before a jiff-tzdb release has them, or a crate turns on jiff's `tzdb-zoneinfo`. Cargo would then turn it on for all, and the host's zoneinfo would be read first.

### A thrown value reaches the host
**Chose:** `ScriptError::thrown` keeps what an Adapter threw. `signed_out(msg)`, `challenge(msg)`, `site_said(msg)` and `changed(msg)` build values that the Indexer reads back as typed failures.
**Over:** matching on the error's message.
**Because:** Rhai wraps a thrown value once per call frame and adds a position to its text. The value itself does not change.
**Revisit if:** another caller of Scripts needs typed failures with other words. Give it its own functions, not new meanings for these.
