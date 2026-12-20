# Dependencies

Each direct dependency and what we would lose without it. The gotchas for each one are in the root `Cargo.toml`.

The rule: do not rebuild what a clean, well-kept library does. Drop what is unused, what duplicates std or another dependency, and what is not core.

`cargo machete` finds dependencies that no code uses. CI runs it.

## Every direct dependency

`sentry` is left out: #1348 removes it.

| Crate | For | Without it |
|---|---|---|
| `anyhow` | Errors when the binary starts | A hand-written error type for `main` |
| `argon2` | Hashes passwords | No password sign-in |
| `aws-lc-rs` | TLS, OIDC signature checks, sealing Secrets | No HTTPS, OIDC or Secrets |
| `axum` | The HTTP server | No REST, MCP or UI |
| `bytes` | Named only by `instant-acme`'s client trait | Nothing; `http` links it anyway |
| `base64` | Session keys, PKCE, tokens | Our own base64, with its edge cases |
| `clap` | Command-line flags, `--help`, `--version` | Hand-parsed flags. No hand parsing, and it only runs at boot |
| `flate2` | Tests only: gzip test answers | No tests of gzip answers |
| `futures` | Streams, and joining many futures | Our own stream helpers. `rmcp` links it anyway |
| `getrandom` | Random ids and tokens | No safe random tokens. Kept, like `hmac` |
| `instant-acme` | Talks to Let's Encrypt (ACME) | No Let's Encrypt. Its `hyper-rustls` is off: it sends through our `reqwest` |
| `hmac` | Signs Sessions and Tokens (HS256) | The operator kept it: use the crate made for this, not the TLS library |
| `html5ever` | Parses tracker HTML for Adapters | Adapters cannot read HTML pages |
| `markup5ever_rcdom` | The tree `html5ever` builds | Our own tree sink |
| `http` | The request parts `rmcp` hands us | No MCP caller identity |
| `jiff` | Dates and time zones in Adapters | Tracker dates read wrong |
| `metrics` | Counters, gauges and histograms | No `/metrics` |
| `metrics-exporter-prometheus` | Serves `/metrics` as Prometheus text | The operator kept it: no Prometheus exporter of our own |
| `rcgen` | The Let's Encrypt key and request, and the TLS-ALPN-01 answer | Hand-built DER |
| `rar-reader` | Unpacks RAR downloads | RAR releases stay packed |
| `regex` | Parses release names | No parser |
| `reqwest` | The HTTP client | No indexers, download clients or metadata |
| `rhai` | Runs Adapters | No scripted Indexers |
| `rmcp` | The MCP server | No MCP |
| `rusqlite` | The store, with SQLite bundled | No store |
| `rustls`, `tokio-rustls` | Serves HTTPS with the Let's Encrypt certificate | No HTTPS without a proxy in front. `reqwest` links them anyway |
| `rustix` | Free disk space, filesystem type, no core dumps | `unsafe` libc calls of our own |
| `schemars` | JSON Schemas for operations | No MCP tool schemas |
| `serde` | Reads and writes every format | Everything |
| `serde-saphyr` | Reads and writes YAML | No `settings.yaml` or Config files |
| `serde_json` | JSON everywhere | Everything on the wire |
| `serde_path_to_error` | Names the bad field in input | Errors without the field name |
| `sha1` | v1 torrent info hashes | Kept, like `hmac` |
| `sha2` | v2 info hashes, PKCE, cache file names | Kept, like `hmac` |
| `tempfile` | Tests only: scratch folders | Each test cleans up by hand |
| `thiserror` | Error enums in the libraries | Hand-written `Display` impls |
| `tokio` | The async runtime | Nothing runs |
| `tower` | Tests only: sends a request to a router | Tests need a real socket |
| `tracing` | Logs and spans | No logs |
| `tracing-subscriber` | JSON and text log output, filters | No log output |
| `unicode-normalization` | Turns `Amélie` into `amelie` | Accented names fail to match. `rmcp` links it anyway |
| `url` | Parses and builds URLs | Our own URL code |
| `webpki-root-certs` | Trusted CA roots, built into the binary | No HTTPS on a bare image |
| `zeroize` | Wipes keys from memory | Keys stay in freed memory |
| `zip` | Unpacks zip downloads | Zip releases stay packed |

## The large ones

**`rhai`**, **`reqwest`**, **`url`**, **`serde-saphyr`** and **`rmcp`** bring several crates each. Each is the one way we do that job: Scripts, HTTP, URLs, YAML and MCP.
