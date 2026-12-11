# Build

### aws-lc-rs as the rustls provider
**Chose:** aws-lc-rs, the default of rustls and reqwest 0.13. `deny.toml` bans `ring`, `openssl-sys` and `native-tls`.
**Over:** ring.
**Because:** ring's provider is deprecated in rustls 0.23.48 (no post-quantum), which fails clippy under `-D warnings`, and turning off rustls defaults in every crate that pulls it in is a constant fight. aws-lc-rs builds static for x86_64 musl without cmake. It costs about 13 s more on a cold build and 2 MB of binary.
**Revisit if:** aws-lc-sys stops building on musl without cmake, or binary size matters.

### CI builds everything for musl
**Chose:** one CI job with `CARGO_BUILD_TARGET=x86_64-unknown-linux-musl` for clippy, tests and the static-link check.
**Over:** host-target clippy and tests plus a separate musl build.
**Because:** the C code (SQLite, crypto) compiles once, and the static check inspects the debug binary the tests already built. The target is set only in CI so `cargo` on a Mac stays native.
**Revisit if:** CI time is dominated by something a split job would parallelise.
