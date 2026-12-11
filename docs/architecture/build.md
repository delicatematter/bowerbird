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

### TLS roots compiled in
**Chose:** Mozilla's roots from `webpki-root-certs`, set with reqwest's `tls_certs_only` in `bowerbird_http::client_builder`. Every reqwest client starts from that builder; it is the workspace's one roots crate.
**Over:** reqwest's default platform verifier, which reads `/etc/ssl/certs` on Linux; and `webpki-roots`, whose parsed trust anchors reqwest's `Certificate::from_der` cannot take.
**Because:** the image is `FROM scratch` with no CA store, and hard rule 1 allows no runtime dependency. The verifier stays linked (reqwest's `rustls` feature pulls it in) but is never called. Roots update when the crate does, not with the host.
**Revisit if:** someone needs a private CA; add a setting that merges extra roots.

### Images assembled by crane, not Docker
**Chose:** `crane` in `image.yml`, onto an empty base.
**Over:** `docker build`/buildx, or Nix `streamLayeredImage` plus skopeo.
**Because:** the server runner pods have no Docker daemon, and the image is a single file, so a Dockerfile or Nix adds nothing. crane is one checksummed static download. `playground/Dockerfile` exists only for local Compose builds, because a laptop has Docker and no crane; it is never published, and CI images stay crane-built.
**Revisit if:** the image needs more than the binary.

### The UI is embedded if built, a placeholder if not
**Chose:** `bowerbird-ui`'s build script embeds `ui/dist` when it exists and a placeholder page otherwise; CI and the image workflow run `pnpm build` first and set `BOWERBIRD_UI_REQUIRED=1` so a missing build fails there.
**Over:** a build script that runs pnpm, or committing the built assets.
**Because:** most contributors touch only Rust and should not need node to build and test. Running pnpm from `build.rs` forces node on everyone and hides a network step inside cargo; committed assets go stale and bloat every diff. The UI step costs CI a few seconds.
**Revisit if:** a release ever ships with the placeholder, i.e. some build path skips CI's env.
