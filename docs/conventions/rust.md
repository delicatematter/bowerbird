# Rust conventions

- [Google Rust Style Guide](https://google.github.io/styleguide/rustguide.html): the base. Bowerbird is application code, so its API-design rules are strong defaults, not law; `[chrome]`/`[fuchsia]` rules don't apply.
- [Rust Style Guide](https://doc.rust-lang.org/style-guide/) and [Rust API Guidelines](https://rust-lang.github.io/api-guidelines/): what Google defers to.
- [Comprehensive Rust: Idiomatic Rust](https://google.github.io/comprehensive-rust/idiomatic/welcome.html): Google's worked examples for naming, newtypes, errors.

Below are only the rules that change how code is written here. Clippy enforces what it can; review catches the rest.

## Layout

- `crates/bowerbird`: the binary. Wiring, its arguments and `serve`; no domain logic. Its library holds what only the binary uses (events, observability, onboarding, MCP), so their tests can link it.
- `crates/bowerbird-relay`: a second binary, the metadata relay. Bowerbird never depends on it; build.md has the why.
- `crates/bowerbird-core`: ids, the model types and `Event`, `Operation`, `Registry`, `OperationError`. Small; a type goes here only when several crates need it.
- `crates/bowerbird-upstream/src/metadata_types`: the plain types the relay's mappings read into (`TitleMetadata`, `Kind`, `Language` ...); core re-exports them. A type the relay encodes goes here, not in core.
- `crates/bowerbird-http/src/rest.rs`, `crates/bowerbird/src/mcp.rs`: surfaces over the registry. They never name an operation.
- `crates/bowerbird-ui`: embeds the built `ui/` app and serves it as the HTTP fallback. Not a surface, no operations.
- A new area is a module of the crate it belongs with. A new crate needs one of four reasons: it is its own deliverable, it holds a boundary the compiler should keep, it keeps a heavy dependency out of the rest, or dependency direction forces it. Add it to `[workspace.dependencies]`; `members = ["crates/*"]` picks it up.
- Its operations: one `impl Operation` per capability (see `crates/bowerbird/src/system.rs`), a `pub fn register(registry: &mut Registry, <handles>) -> Result<(), RegistryError>` in the crate, and one line calling it in `crates/bowerbird/src/main.rs`. Handles the operation needs (store, clients) are fields of the operation value, passed in at registration.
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
- `cargo machete` in CI: a declared dependency no code uses fails the build. One used only through a macro goes in that crate's `[package.metadata.cargo-machete] ignored`, with a reason.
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

A record struct is stored as its `body` ([store.md](../architecture/store.md)); serde reads every body the store holds. An Event is stored too, and embeds whole served structs (`Title`, `Want`, `Part`, `Warning`, ...): a field added to one of them follows these rules as well.

A time in a body is UTC RFC 3339 to the second, `2026-12-13T03:43:47Z` (`date::timestamp`), and a day `YYYY-MM-DD`: fixed width, so `json_extract` compares them as text, with 'now' bound in the same form. A field that computes with a time holds Unix seconds under `#[serde(with = "date::stored")]` (or `stored_option`, `stored_day`). `stored_option` refuses a missing key, so a field added with it also needs `#[serde(default)]`.

| Change | Rule |
|---|---|
| Field added | `#[serde(default)]` whose value is true of every record written before it; if none is, an `Option` and the code says what `None` means. |
| Field removed | delete it. Never `deny_unknown_fields` on a record: the old key is ignored and gone at the next write. |
| Enum gains a variant | nothing; no downgrades. |
| Stored word leaves its enum | the field is `Word<T>`: a word no variant names reads as `Word::Retired`, its raw text, and is served so; `T`'s schema stays, as new records never hold one (#2682). |
| Table | `tables.sql` only adds: a table (read sensibly empty on an older store) or an index. |
| Anything else: a rename, a reshape, a removed variant (a removed word is the `Word<T>` row above), a fixed column or id format | ask in the issue first. |

A stored field keeps its default forever: installed stores still hold rows written before it.
`crates/bowerbird/tests/kept_state.rs` checks it, reading a row of every table and Event kind that an older build wrote ([fixture](../../crates/bowerbird/tests/fixtures/kept_state/README.md)); a new table or Event kind adds its row.

Where a missing field would read as permission (a pause, a spent quota), refuse it instead: `RateLimitState.paused_until` uses `date::stored_option`, which refuses a missing field; elsewhere, `deserialize_with = "Option::deserialize"`.

## Code shape

- One runtime, tokio. Never block inside an `async fn`: filesystem and CPU work go through `spawn_blocking`. One exception: `Secrets::get`, `is_set` and `names` read a file under 1 KB or list one folder, microseconds, and are called from sync code too ([secrets.md](../architecture/secrets.md#a-secret-is-read-from-its-file-when-it-is-used)).
- No glob imports except `use super::*` in test modules (`clippy::wildcard_imports`): readers find where a name came from.
- Call free functions through their module (`fs::read`), use types unqualified (`PathBuf`): lowercase bare names stay local.
- Name a file after its primary item; non-leaf modules hold only `mod` and `pub use`.
- Annotate the type of `.parse()`, `.into()` and long iterator chains.
- No combinator chain in a `for` header and no `for_each`: bind the chain to a named variable, or loop.
- `format!`/`write!` over `+` for more than two pieces.
- Plain functions first, then `macro_rules!`, then our own proc macros last: macros make dialects tooling can't follow.
- `unsafe` is denied workspace-wide; an exception needs a `// SAFETY:` comment proving soundness.
- Doc comments only where they say something the signature doesn't.
