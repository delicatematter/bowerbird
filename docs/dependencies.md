# Dependencies

The reason behind each direct dependency. Taking one on adds risk in return for the work it saves ([invariant 11](../INVARIANTS.md)), so none is here without its reason.

**Adding one?** Add its row in the same pull request. Removing one? Take its row out. `every_dependency_is_justified` (`crates/bowerbird/tests/source_rules.rs`) fails when a Rust crate or npm package has no row, when a row has an empty cell, and when a row names one that is gone. It does not read the CI table.

**Do not rebuild what a clean, well-kept library does.** Drop what no code uses, what repeats std or another dependency, and what is not core. A row that says **unjustified: remove?** has no good reason we could find.

The Risk column says who can publish it and how many other crates or packages it pulls in, directly or not. Crates share most of those, so the numbers do not add up: the whole workspace links 326 crates on Linux, our own 17 included. Counted on 22 December 2026. Known vulnerabilities are checked daily (`advisories.yml`), licenses and banned crates by `deny.toml`, and unused crates by `cargo machete`. Feature choices and their reasons are beside each crate in the root `Cargo.toml`.

## Rust crates

| Crate | For | Why not our own | Risk |
|---|---|---|---|
| `anyhow` | Errors with context when a binary starts | A hand-written error type for every startup step | One maintainer (dtolnay), used everywhere. Pulls in 0 |
| `argon2` | Hashes passwords | Never write our own password hashing | RustCrypto team. 17 |
| `aws-lc-rs` | TLS, OIDC signature checks, sealing Secrets | Never write our own cryptography | AWS. C and assembly inside, built from source. 16 |
| `axum` | The HTTP server | REST, MCP and the UI all sit on it | Tokio team. 63, most shared with `reqwest` |
| `base64` | Session keys, PKCE, tokens | Small, but its edge cases sit in sign-in code | Two maintainers. 0 |
| `bytes` | The body type in `instant-acme`'s client trait | The trait names this type, so ours would not fit | Tokio team. 0. axum links it already, so it adds nothing |
| `clap` | Command-line flags, `--help`, `--version` | Flag parsing by hand gets errors and quoting wrong | clap team. 3. Runs only at start |
| `crc32fast` | Tests only: checksums of hand-built RAR headers | A test should not check our code against our own checksum | One maintainer. 1, already linked by `zip` |
| `flate2` | Gzip answers in the relay, and in tests | Compression is easy to get subtly wrong | Rust project. 6 |
| `futures` | Streams, and waiting for many futures at once | Hand-written polling code is a source of hangs | Rust project. 15 |
| `getrandom` | Random ids, keys and tokens | Asking each system for safe randomness differs by system | rust-random team. 3 |
| `hmac` | Signs Sessions and Tokens (HS256) | Never write our own cryptography. A crate made for it is clearer than going through the TLS library | RustCrypto team. 8 |
| `html5ever` | Parses tracker pages for Adapters | Sites send broken HTML. This reads it as a browser does | Servo project. 29 |
| `http` | Request and response types `rmcp` and `instant-acme` hand us | They hand us these types, so ours would not fit | hyper team. 2. axum links it already, so it adds nothing |
| `http-body-util` | Whole bodies in the relay and the Let's Encrypt client | hyper leaves these small body types to it | hyper's maintainer. 6 |
| `hyper` | The HTTP server of the relay, and of `serve` under axum | HTTP parsing faces the internet: use the tested one. Bare hyper keeps the relay small | hyper team. 39 |
| `hyper-util` | Joins hyper to tokio, and a clean stop, in the relay and `serve` | Glue that must follow hyper's own changes | hyper's maintainer. 50 |
| `instant-acme` | Asks Let's Encrypt for certificates (ACME) | A signed protocol with many steps and failures | Two rustls maintainers, a small user base. 114, nearly all shared: 2 are its own |
| `jiff` | Dates and time zones in Adapters | Time zone rules change and are easy to get wrong | One maintainer (BurntSushi). 4 |
| `markup5ever_rcdom` | The tree `html5ever` builds | It is widely used and follows `html5ever`'s releases. We looked at `scraper`: a net 9 more crates, and 4 license exceptions (MPL-2.0) | One publisher. Upstream made it for its own tests and gives no support. We copy its tree at once, and refuse very deep pages before it sees them. 31 |
| `metrics` | Counters, gauges and histograms | Every crate records through it without knowing the exporter | Two maintainers. 2 |
| `metrics-exporter-prometheus` | Serves `/metrics` as Prometheus text | Histograms and escaping must match what Prometheus reads | One maintainer. 38, of which 10 are its own |
| `rars` | Unpacks RAR archives | RAR decoding is large, and it reads files from the internet | **High.** One maintainer, and releases come often, so the version is exact. About 200,000 lines, with unsafe code for SIMD. We set every limit on reading. 12, of which 4 come only with it |
| `rcgen` | The Let's Encrypt key, its request and the check's answer. The relay's test certificates | Certificates are DER, painful to write by hand | rustls team. 52 |
| `regex` | Parses release names and folder names | Safe on hostile input: its time is bounded | Rust project. 4 |
| `reqwest` | The HTTP client for trackers, download clients and metadata | TLS, proxies, redirects and pooling | One main maintainer (seanmonstar), used everywhere. 143, of which 14 are its own |
| `rhai` | Runs Adapters | Agents add a site without a new build. A sandboxed language is a project of its own | Three publishers, a small team. 38, of which 16 are its own |
| `rmcp` | The MCP server | The protocol still changes. This is its official Rust SDK | MCP project. New major versions come often. 70, of which 6 are its own |
| `rusqlite` | The store, with SQLite built in | SQLite is the store. This is the safe way to call it | Two maintainers. SQLite is C. 19 |
| `rustix` | Free disk space, filesystem type, renames that never overwrite, no core dumps | std has none of these, and calling libc needs `unsafe` | Bytecode Alliance. 4 |
| `rustls` | TLS for Bowerbird's own certificate and for the relay | Never write our own TLS | rustls team. 26 |
| `schemars` | JSON Schemas of every operation, for agents and the UI's types | Schemas written by hand drift from the code | One maintainer. 16 |
| `serde` | Reads and writes every stored and sent type | Everything rests on it | dtolnay and the serde team. 6. Runs code at build time |
| `serde-saphyr` | Reads and writes YAML: `settings.yaml` and Config files | YAML is a large, tricky format | One maintainer, first released September 2025. 26, of which 10 are its own |
| `serde_json` | JSON on the wire and in the store | Everything on the wire uses it | dtolnay and the serde team. 4 |
| `serde_path_to_error` | Names the bad field in what was sent | serde's own errors do not say where | One maintainer (dtolnay). 2 |
| `sha1` | v1 torrent info hashes | Never write our own hashes. A crate made for it is clearer than going through the TLS library | RustCrypto team. 10 |
| `sha2` | v2 info hashes, PKCE, release ids, cache file names | As `sha1` | RustCrypto team. 10 |
| `tempfile` | Tests only: scratch folders | Each test would have to clean up after a failure | One maintainer. 11 |
| `thiserror` | Error enums in the libraries | The same `Display` and `From` code for every error | One maintainer (dtolnay). 5. Runs code at build time |
| `tokio` | The async runtime | The server, timers and signals run on it | Tokio team. 12 |
| `tokio-rustls` | TLS over tokio's connections | Glue that must follow rustls's own changes | rustls team. 36, all linked by `reqwest` too |
| `toml` | The relay's config file, and the test that checks this page | YAML would bring 26 crates into the relay, and this brings 10 | toml-rs team. 10 |
| `tower` | Tests only: sends a request to the router | Tests would need a real socket | Tower team. 25, linked by `axum` too |
| `tracing` | Logs and spans | axum, rmcp and hyper already log through it | Tokio team. 7 |
| `tracing-subscriber` | Writes logs as text or JSON, with a level filter | Filtering spans across tasks is not simple | Tokio team. 30, of which 7 are its own |
| `unicode-normalization` | Turns `Amélie` into `amelie` to compare names | It is a large table from the Unicode standard | unicode-rs team. 1 |
| `url` | Parses and builds URLs | Checks on where a Secret may go depend on parsing right | Servo project. 35 |
| `webpki-root-certs` | Trusted certificate roots, built in | The container is empty, so the system has none | rustls team, from Mozilla's list. 7. An old build keeps an old list |
| `zeroize` | Wipes keys from memory | The compiler removes a plain overwrite | RustCrypto team. 5 |
| `zip` | Unpacks zip archives | It reads files from the internet, and the format has many traps | Two maintainers. New major versions come often. 25, of which 3 are its own |

## npm packages

The web UI (`ui/package.json`, 169 packages in its lock file) and the relay's deploy tool (`deploy/relay/package.json`, 269). Only React and the fonts reach a browser. The rest run while building, and npm packages that build can run any code on the build machine.

| Package | For | Why not our own | Risk |
|---|---|---|---|
| `@fontsource-variable/inter` | The Inter font files | Fonts ship in the binary, so a page asks no other host. This keeps them versioned | Fontsource, two publishers. Files only. 0 |
| `@fontsource-variable/inter-tight` | The Inter Tight font files, for headings | As above | As above. 0 |
| `@fontsource-variable/jetbrains-mono` | The JetBrains Mono font files, for keys and code | As above | As above. 0 |
| `@types/react` | React's types | Without them the type check cannot see React | DefinitelyTyped community. Types only. 1 |
| `@types/react-dom` | React DOM's types | As above | As above. 0 |
| `@vitejs/plugin-react` | JSX and live reload in Vite | It must follow both React and Vite | Vite team. Build only |
| `react` | Draws the UI | Live pages over shared state are what it does. Routing and data loading are ours | Meta. 0 |
| `react-dom` | Puts React on the page | As above | Meta. 1 |
| `typescript` | The type check | It catches a UI that no longer matches the API's types | Microsoft. Build only |
| `vite` | Bundles the UI, and the dev server | Bundling, hashing and splitting files is a project of its own | Vite team. Most of the UI's lock file. Build only |
| `wrangler` | Deploys the relay to Cloudflare | Cloudflare's own tool, and its API changes with it | Cloudflare. All of the relay's 269 packages. It runs with the deploy token |

## CI actions, tools and images

Actions are pinned to a commit. Downloaded tools are pinned to a version and a checksum. No test reads this table.

| Name | For | Why not our own | Risk |
|---|---|---|---|
| `actions/checkout` | Gets the source in each job | Tokens and refs handled by hand leak easily | GitHub. Sees the job's token |
| `Swatinem/rust-cache` | Keeps compiled crates between runs | Knowing what to keep and prune is most of the work | **One maintainer.** What it restores goes into the build |
| `cargo-deny` | Checks advisories, licenses and banned crates | It reads the RustSec database | Embark Studios |
| `cargo-machete` | Finds crates no code uses | A plain text search misses renames and macros | One maintainer |
| `actions/upload-artifact`, `actions/download-artifact` | Hand each architecture's binary to the job that joins them | GitHub's artifact API is only for its actions | GitHub. See the binaries that ship |
| `crane` | Builds and pushes images without Docker | Registry protocols and image formats | Google. Sees the registry token |
| `node`, `pnpm` | Run and install the UI's build | They are the npm toolchain | OpenJS Foundation; pnpm team |
| `rustup` and the Rust toolchain | Compile Bowerbird | They are the compiler | Rust project |
| `zig` | Its `zig cc` builds the C parts for x86-64 on an ARM runner | A C cross compiler with musl | Zig Software Foundation, before 1.0 |
| `gcc`, `musl-tools`, `clang`, `lld` | Compile and link the C parts (`aws-lc-rs`, SQLite) | They are the C toolchain | The distribution's packages |
| `moby/profiles` (seccomp) | Docker's default limits, for the test that restarts the image under them | The test must use the limits people really have | Docker. A data file |
| `ghcr.io/actions/actions-runner` | Base of the CI image | It carries the runner GitHub expects | GitHub. Pinned by digest |
| `scratch` | Base of Bowerbird's image | It is empty | None |
| `rust:alpine` | Builds the local image and the relay's laptop build | Rust with musl, ready to use | Docker's official images. Not pinned |
| `node:lts-alpine` | Builds the UI in the local image | Node, ready to use | Docker's official images. Not pinned |
| `busybox:musl` | Base of the relay's Cloudflare image, which starts from a shell script | The script needs a shell | Docker's official images. Not pinned |
| `lscr.io/linuxserver/qbittorrent` | A real download client for a local run | The point is to test against the real one | LinuxServer.io. Pinned by digest. Never shipped |
