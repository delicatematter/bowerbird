# Plugins

### Boxed futures, not `async-trait`
**Chose:** async plugin methods return `futures::future::BoxFuture<'_, Result<_, OperationError>>`; implementations write `async move { … }.boxed()`.
**Over:** the `async-trait` macro, or native `async fn` in traits.
**Because:** native `async fn` traits cannot be `dyn`, and Config and Scripts pick plugins at runtime. `async-trait` writes the same boxed future behind a proc macro, which hides the signature from readers and tooling; `futures` is already in core.
**Revisit if:** stable Rust makes `async fn` traits `dyn`-compatible.

### Traits and crossing types in core
**Chose:** every trait and the data that crosses it (`ParsedRelease`, `Release`, `Profile`, the placement types) in `bowerbird-core` (`Release`, `ParsedRelease`, `Profile` at its root, the rest in `bowerbird_core::plugin`); parser and placer keep only their implementations. The Sink is the exception: `bowerbird_events::Sink`, since it sends `LoggedEvent`s from a cursor and fails with its own HTTP errors.
**Over:** a `bowerbird-plugin` crate, or each trait in the crate that first implemented it.
**Because:** a plugin crate then needs one light dependency, and a Rule can read a `ParsedRelease` without compiling the parser's regexes. A separate crate would be a second dependency everyone carries, the same reason the model is in core.
**Revisit if:** core's compile time starts to hurt plugin crates.

### Plugins fail with `OperationError`
**Chose:** one error type for every plugin method.
**Over:** a `PluginError` per trait.
**Because:** a Step's failure lands in a step result and on every surface, which already render `OperationError`; its kind tells the engine to retry (`unavailable`) or ask for help.
**Revisit if:** the engine needs to tell apart failures that share a kind.

### Rule, Parser and Matcher are sync
**Chose:** plain `fn` for the three that only read what they are given.
**Over:** async everywhere for uniformity.
**Because:** Script calls are sync, and a sync chain is simpler to run and test.
**Revisit if:** a Rule or the Matcher needs I/O.

### A Profile is its rule chain
**Chose:** `Profile { rules: [RuleEntry { rule, arguments }] }`; each Rule reads its own arguments when the rule chain is built (see rules.md).
**Over:** a fixed struct of quality fields every Rule reads.
**Because:** a new Rule, built in or Script, needs no change to the Profile type, and the order in the file is the order the chain runs.
**Revisit if:** many Rules need the same setting, so it is repeated in every entry.
