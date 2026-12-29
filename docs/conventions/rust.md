# Rust conventions

The Rust rules that change how code is written here: where new code goes, which errors and types to use, and how a stored record may change. Read it before you add a crate, a type, an operation or a stored field. A mistake in most of it costs a review round; a mistake in [Stored records](#stored-records) makes an installed Bowerbird unable to read its own data. The principles behind what Bowerbird does are in [behavior-principles.md](../behavior-principles.md), and those behind how it is built in [engineering-principles.md](../engineering-principles.md).

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../diagrams/rust-dark.svg">
  <img src="../diagrams/rust-light.svg" alt="Where new code goes. A type one crate needs stays in that crate, one that several need goes in bowerbird-core, and one the relay also encodes goes in bowerbird-upstream. A new area is a module of a crate it belongs with, or a new crate for one of four reasons. Either way it registers its operations, called from main.rs.">
</picture>

The base is the [Google Rust Style Guide](https://google.github.io/styleguide/rustguide.html). Bowerbird is an application, so its API rules are strong defaults, and its `[chrome]` and `[fuchsia]` rules do not apply. It leaves the rest to the [Rust Style Guide](https://doc.rust-lang.org/style-guide/) and the [Rust API Guidelines](https://rust-lang.github.io/api-guidelines/). [Comprehensive Rust](https://google.github.io/comprehensive-rust/idiomatic/welcome.html) has worked examples. Clippy enforces what it can, and review catches the rest.

## Layout

- `crates/bowerbird`: the binary. Wiring, its arguments and `serve`; no domain logic. Its library holds what only the binary uses (events, observability, onboarding, MCP), so their tests can link it.
- `crates/bowerbird-relay`: a second binary, the metadata relay. Bowerbird never depends on it ([build.md](../architecture/build.md)).
- `crates/bowerbird-core`: ids, the model types and `Event`, `Operation`, `Registry`, `OperationError`. Small; a type goes here only when several crates need it.
- `crates/bowerbird-upstream/src/metadata_types`: the plain types the relay's mappings read into (`TitleMetadata`, `Kind`, `Language` ...); core re-exports them. A type the relay encodes goes here, not in core.
- `crates/bowerbird-http/src/rest.rs`, `crates/bowerbird/src/mcp.rs`: surfaces over the registry. They never name an operation.
- `crates/bowerbird-ui`: embeds the built `ui/` app and serves it as the HTTP fallback. Not a surface, no operations.
- A new area is a module of the crate it belongs with. A new crate needs one of four reasons:
  1. it is shipped on its own;
  2. it holds a boundary the compiler should keep;
  3. it keeps a heavy dependency out of the rest;
  4. the direction of dependencies forces it.

  Add it to `[workspace.dependencies]`; `members = ["crates/*"]` picks it up.
- An area's operations: one `impl Operation` per capability (see `crates/bowerbird/src/system.rs`), a `pub fn register(registry: &mut Registry, <handles>) -> Result<(), RegistryError>` in the crate, and one line calling it in `crates/bowerbird/src/main.rs`. What an operation needs (the store, clients) is a field of its value, passed in at registration.
- Operations with no arguments take `bowerbird_core::NoInput`.
- A plugin crate implements a trait from `bowerbird_core::plugin`, takes the shared `bowerbird_http::HttpClient` (built once in `main.rs`) as a parameter, and tests against `bowerbird_core::fake`.
- Every third-party dependency is declared once in `[workspace.dependencies]`; members use `dep.workspace = true`.

## Toolchain and gate

- `rust-toolchain.toml` pins channel, `rustfmt`, `clippy`: every machine and CI compile alike.
- Gate: `cargo clippy --all-targets --all-features -- -D warnings`. A warning is a failure, so nothing rots.
- `cargo fmt`, stock rustfmt, no `rustfmt.toml`: formatting is never a review topic.
- Lints live in root `[workspace.lints]`; members set `lints.workspace = true`. Relax with `#[allow(lint, reason = "...")]`, never by weakening the workspace entry.
- `cargo deny check` in CI: a dependency with a bad license or a known advisory fails the build.
- A new dependency needs its row in [dependencies.md](../dependencies.md): what it is for, why not our own, and its risk. A test checks it.
- No declared crate is unused: `no_declared_crate_is_unused` (`crates/bowerbird/tests/source_rules.rs`) looks for `name::` or `use name` in the crate that declares it.
- How to write a test, and what a reviewer checks: [tests.md](tests.md).
- Stable Rust only, no `#![feature]`: the pinned stable toolchain must build it.

## Errors and panics

- `thiserror` in library crates, `anyhow` in the binary: callers of a library need variants to match on.
- No `unwrap`/`expect` outside tests (`clippy::unwrap_used`, `expect_used`; `clippy.toml` allows them in tests). Encode the invariant in the type; where that's impossible, `#[allow(..., reason)]` plus an `expect` message that proves it.
- `Option` when the cause is obvious, `Result` when the caller must tell failures apart, panic only for a bug.
- Match instead of check-then-unwrap: `if let Some(v) = x`, not `if x.is_some() { x.unwrap() }`.
- `assert!` says why it holds (`clippy::missing_assert_message`): the message lands in logs.
- Never `catch_unwind`; never read through a poisoned mutex.

## Types and APIs

- Newtypes, not bare `String`/`u64`/`PathBuf`, for ids, tokens and paths: swapped arguments become compile errors.
- Ids are strings: entity ids come from `bowerbird_core::id` (`generate`, `FromStr`, `.as_str()`), config ids are names (`new`, `.as_str()`). Pass them by reference.
- Named fields over tuples beyond a newtype: `.0`/`.1` stop meaning anything fast.
- `enum` instead of a `bool` parameter whose meaning isn't obvious at the call site.
- Take `&str`, `&[T]`, `Option<&T>`; never `&String`, `&Vec<T>`, `&Option<T>`.
- Implement std traits (`FromStr`, `Display`, `From`, `Default`) rather than look-alike methods; `#[derive]` when possible.
- A unit-variant enum that is stored or sent as one word uses `bowerbird_core::text_enum!`: serde, `as_str`, `Display` and `FromStr` share one spelling.
- A trait only for generics or `dyn`; not to group methods. Extension traits end in `Ext`.
- Prefer ownership and borrows over `Rc`/`Arc`; `Arc` for state shared across tasks is fine.
- Names: `new`/`try_new`; getters `foo()`, `foo_mut()`, `set_foo()`, no `get_`; `as_`/`to_`/`into_` by cost; no abbreviations outsiders would not know.

## Stored records

A record struct is stored as JSON in its row's `body` ([store.md](../architecture/store.md)), and serde must read every body an installed store holds, however old. An Event is stored too, and holds whole served structs (`Title`, `Want`, `Part`, `Warning`, ...). A field added to one of those follows these rules as well.

| Change | Rule |
|---|---|
| Field added | `#[serde(default)]`, with a value that is true of every record written before it. If there is none, an `Option`, and the code says what `None` means. |
| Field removed | Delete it. The old key is ignored, and gone at the next write, so a record never has `deny_unknown_fields`. |
| Enum gains a variant | Nothing to do: an older build never reads a newer store. |
| Stored word leaves its enum | Make the field `Word<T>`. A word no variant names reads as `Word::Retired` and is served as its raw text. `T`'s schema stays, as new records never hold one. |
| Table | `tables.sql` only adds: an index, or a table whose reader copes with it being empty on an older store. |
| Anything else: a rename, a new shape, a change to a fixed column or an id's format | Ask on the radio ([AGENTS.md](../../AGENTS.md)) and wait for a yes. |

**A stored field keeps its default forever.** Installed stores still hold rows written before the field. `crates/bowerbird/tests/kept_state.rs` reads a row of every table an older build wrote ([fixture](../../crates/bowerbird/tests/fixtures/kept_state/README.md)). A new table adds its row there. Before v1 an Event kind may be renamed or removed: its older rows are not shown.

**A missing field must not read as permission.** For a pause or a spent quota, refuse the record instead: `date::stored_option` for a time, as `RateLimitState.paused_until` does, else `deserialize_with = "Option::deserialize"`.

**Times have a fixed width**, so that `json_extract` can compare them as text, with "now" bound in the same form.

- A time is UTC RFC 3339 to the second, `2026-12-13T03:43:47Z` (`date::timestamp`). A day is `YYYY-MM-DD`.
- A field the code computes with holds Unix seconds under `#[serde(with = "date::stored")]`, `stored_option` or `stored_day`.
- `stored_option` refuses a missing key, so a field added with it also needs `#[serde(default)]`.

## Settings

`settings.yaml` refuses a key it does not know, so a key that a save could have written needs care when it goes.

- **Added:** add it, with a value that is not its default, to [`older_settings/settings.yaml`](../../crates/bowerbird/tests/fixtures/older_settings/settings.yaml).
- **Removed:** name it in `GONE` (`crates/bowerbird/src/gone_settings.rs`), so a start drops it.
- **Renamed:** before v1 nothing carries the value over, and a start stops on the old key. The pull request names the old key and the new one, and the key changes in that file too.
- **Its value takes another form:** add a step to `older_state::rewrite` that carries the old value over.

Take no key out of that file, and change none but a renamed one. It is what 0.4.104 saved with every setting filled, plus each key added since. One test starts from it, and fails when a key stops the start or its value is lost.

A renamed key of a Config item stops the start the same way. `ConfigKind::rename_old_keys` reads the keys renamed before this rule.

## Code shape

- One runtime, tokio. Never block inside an `async fn`: filesystem and CPU work go through `spawn_blocking`, in an operation through `bowerbird_core::blocking`. One exception: `Secrets::get`, `is_set` and `names` read a file under 1 KB or list one folder. That takes microseconds, and sync code calls them too ([secrets.md](../architecture/secrets.md)).
- No glob imports except `use super::*` in test modules (`clippy::wildcard_imports`): readers find where a name came from.
- Call free functions through their module (`fs::read`), use types unqualified (`PathBuf`): lowercase bare names stay local.
- Name a file after its primary item; non-leaf modules hold only `mod` and `pub use`.
- Annotate the type of `.parse()`, `.into()` and long iterator chains.
- No combinator chain in a `for` header and no `for_each`: bind the chain to a named variable, or loop.
- `format!`/`write!` over `+` for more than two pieces.
- Plain functions first, then `macro_rules!`, then our own proc macros last: macros make dialects tooling can't follow.
- `unsafe` is denied workspace-wide; an exception needs a `// SAFETY:` comment proving soundness.
- Doc comments only where they say something the signature doesn't.
