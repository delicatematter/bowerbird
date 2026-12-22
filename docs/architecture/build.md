# Build

### aws-lc-rs as the rustls provider
**Chose:** aws-lc-rs, the default of rustls and reqwest 0.13. `deny.toml` bans `ring`, `openssl-sys` and `native-tls`.
**Over:** ring.
**Because:** ring's provider is deprecated in rustls 0.23.48 (no post-quantum), which fails clippy under `-D warnings`, and turning off rustls defaults in every crate that pulls it in is a constant fight. aws-lc-rs builds static for x86_64 musl without cmake. It costs about 13 s more on a cold build and 2 MB of binary.
**Revisit if:** aws-lc-sys stops building on musl without cmake, or binary size matters.

### TLS roots compiled in
**Chose:** Mozilla's roots from `webpki-root-certs`, set with reqwest's `tls_certs_only` in `bowerbird_http::client_builder`. Every reqwest client starts from that builder; it is the workspace's one roots crate.
**Over:** reqwest's default platform verifier, which reads `/etc/ssl/certs` on Linux; and `webpki-roots`, whose parsed trust anchors reqwest's `Certificate::from_der` cannot take.
**Because:** the image is `FROM scratch` ([invariant 5](../../INVARIANTS.md)), so it has no CA store. The verifier stays linked (reqwest's `rustls` feature pulls it in) but is never called. Roots update when the crate does, not with the host.
**Revisit if:** someone needs a private CA; add a setting that merges extra roots.

### Images assembled by crane, not Docker
**Chose:** `crane` in `image.yml`, onto an empty base.
**Over:** `docker build`/buildx, or Nix `streamLayeredImage` plus skopeo.
**Because:** `catflap-linux` jobs have no Docker daemon, and the image is a single file, so a Dockerfile or Nix adds nothing. crane is one checksummed static binary, baked into the CI image ([ci.md](ci.md)). `local/Dockerfile` exists only for the local Compose build, because a laptop has Docker and no crane; it is never published, and CI images stay crane-built.
**Revisit if:** the image needs more than the binary.

### Third-party licenses ship with the binary
**Chose:** `.github/third-party-notices.sh` writes `/THIRD-PARTY-NOTICES` into each published image, and `release.sh` puts it beside the released binary: the license files of the linked crates, the UI's packages and Rust's standard library, read from the sources the build used.
**Over:** `cargo-about`; a list kept in the repository; texts compiled into the binary.
**Because:** most of these licenses ask that their text go with the binary. A short script needs no new tool in the CI image, and a list made with each image cannot go stale.
**Revisit if:** the relay or the local build is given to others; neither has the file.

### The UI is embedded if built, a placeholder if not
**Chose:** `bowerbird-ui`'s build script embeds `ui/dist` when it exists and a placeholder page otherwise; CI and the image workflow run `pnpm build` first and set `BOWERBIRD_UI_REQUIRED=1` so a missing build fails there.
**Over:** a build script that runs pnpm, or committing the built assets.
**Because:** most contributors touch only Rust and should not need node to build and test. Running pnpm from `build.rs` forces node on everyone and hides a network step inside cargo; committed assets go stale and bloat every diff. The UI step costs CI a few seconds.
**Revisit if:** a release ever ships with the placeholder, i.e. some build path skips CI's env.

### No cross-crate LTO in release
**Chose:** `lto = false` in `[profile.release]`: each crate is optimized on its own, and codegen runs per crate as it compiles.
**Over:** thin LTO, which held all the codegen back to the final link of `bowerbird`.
**Because:** image.yml's job pod gets 2 CPUs (cgroup `cpu.max` 200000/100000, though `nproc` says 16). Measured there on a merge-like rebuild (every workspace crate rebuilt): thin 292 s, off 215 s. The binary is 61.0 MB, not 61.7 MB. Nothing in Bowerbird is CPU-bound enough to miss cross-crate inlining.
**Revisit if:** a profile shows hot code split across crates.

### Small dev profile
**Chose:** line tables only for workspace crates, no debug info for dependencies, incremental off (`[profile.dev]` in `Cargo.toml`). CI's static-link step runs `cargo build --all-targets`.
**Over:** cargo's defaults: full debug info everywhere, incremental on, and a plain `cargo build` after `cargo test`.
**Because:** every agent worktree has its own `target/`, and together they filled the disk. Full debug info and incremental data were over half of a `target/`; nobody here steps through a debugger, and line tables keep file and line in panics and backtraces of our code. sccache, which agents use, cannot cache an incremental crate, so incremental off lets it cache the workspace across worktrees. A plain `cargo build` resolves features without the tests' dev-dependencies (tokio `test-util`), so it recompiled the whole workspace a second time.
**Revisit if:** someone needs a debugger (set `CARGO_PROFILE_DEV_DEBUG=full` for that build), or edit-rebuild loops without sccache get slow.

### Dependencies optimized in dev
**Chose:** `opt-level = 3` for every dependency in the dev profile; workspace crates stay unoptimized.
**Over:** the dev default, unoptimized; the workspace optimized too.
**Because:** the tests spend much of their time in dependencies' code. Side by side on two runners the test programs took 732 s without and 477 s with, for 164 s more building from nothing; a build from the cache pays none of that. Optimizing the workspace as well had not finished after 30 minutes.
**Revisit if:** most runs build from nothing.

### One test program per crate
**Chose:** a crate with many test files sets `autotests = false`, and each file in `tests/` is a module of `tests/main.rs`. `cargo test -p bowerbird-engine --test main choosing::` runs one file. A file is its own program, a `[[test]]` in the crate's `Cargo.toml`, only when it sets something process-wide (a log subscriber, a panic hook), fills the disk, or is run by hand.
**Over:** cargo's default, a program per file; cargo-nextest.
**Because:** every program links the whole workspace again, and programs run one after another. On a runner the builds went from 463 s to 287 s. `every_test_file_runs` fails on a file nothing names, which cargo would skip without a word.
**Revisit if:** tests in one program disturb each other.

### Known vulnerabilities: checked in CI and daily on main
**Chose:** `cargo deny check` and `pnpm audit --prod` in ci.yml; both again daily in `advisories.yml`, which opens or updates one open `security` issue titled `Known vulnerability: <ids>`.
**Over:** auditing dev dependencies too; one issue per failure.
**Because:** only production packages ship in the embedded UI; an advisory against a build tool would block every PR. An issue per run would add one a day until the fix lands.
**Revisit if:** a dev dependency gets access to something beyond the build.

### The relay is a second binary in this workspace
**Chose:** crate `bowerbird-relay`, its own binary. Of Bowerbird's crates it links only `bowerbird-upstream`, which holds everything the relay and Bowerbird's relay client must agree on. Its deploy files are in `deploy/relay/`; hosting decisions are in [relay.md](relay.md).
**Over:** its own repository, depending on Bowerbird's by git revision and copying the client's paths and spelling.
**Because:** the project's ruling. A copy drifts with nothing failing, and CI could not fetch a private git dependency. Here the contract test drives `RelayFormat` itself against the relay. Bowerbird's binary is unchanged: no Bowerbird crate depends on the relay.
**Revisit if:** the relay needs a crate of Bowerbird's beyond those two.

### The relay's own release profile
**Chose:** `[profile.relay]`: release with fat LTO and one codegen unit. `relay.yml` and `deploy/relay/Dockerfile` build with it.
**Over:** the workspace's release profile (no cross-crate LTO).
**Because:** the relay is small, so its slower link costs little. Fat LTO makes it 5.5 MB, not 7.4 MB. Bowerbird, ten times larger, skips LTO for its build time.
**Revisit if:** the relay's link time matters.

### The version is counted by CI and compiled in
**Chose:** `.github/version.sh` counts commits on main since the workspace version's value last changed; CI hands the result in as `BOWERBIRD_VERSION`, which `option_env!` bakes into the `bowerbird` binary's crate (the relay's `main.rs` for the relay) and `main` hands to `build::stamp` first thing; every other crate reads `build::version()`. Without it a build reads `X.Y.0+unstamped`; a commit off main reads `X.Y.0+branch`. Both order as `X.Y.0`. `build` lives in `bowerbird_upstream::metadata_types`, re-exported from `bowerbird-core`.
**Over:** the version read in `bowerbird_upstream::metadata_types`, which recompiled 34 crates on every merge where now 1 recompiles; the version passed down as a value through every constructor (a set-once value read from one place is the same to every caller and touches fewer crates); a `build.rs` that runs git; a version read from the environment at run time; an unstamped build reading as `0.0.0` or refused by a relay.
**Because:** the project: one edit of `Cargo.toml` (and the lock lines it implies), and the binary states the same version whatever it runs in. A `build.rs` running git would rebuild the workspace on every local commit and fail in a tree without `.git`. `X.Y.0` is the floor of every build of that minor, so a relay's `min_version` of `X.Y.0` takes local and branch builds and the in-process test relays keep passing.
**Revisit if:** a relay must tell local builds apart, or main stops squash-merging (a merge commit would count once on the first-parent line, its branch's commits not at all).
