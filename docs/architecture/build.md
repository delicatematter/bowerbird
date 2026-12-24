# Build

How the binary and its image are built, and why the build profiles, TLS and tests are set up as they are. Read it before you change a profile in `Cargo.toml`, a TLS feature, the UI's build script or how the version gets in. Many of these choices were measured, and going back to a default usually costs minutes on every build. How the jobs run is in [ci.md](ci.md).

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../diagrams/build-dark.svg">
  <img src="../diagrams/build-light.svg" alt="The UI, the TLS roots, the version and the crates are compiled into one static binary. A missing UI fails the build in CI and gives a placeholder page elsewhere. crane puts the binary and the third-party licenses on an empty base to make the image.">
</picture>

Everything Bowerbird needs is inside one static binary: the web UI, SQLite, the TLS code and its roots, and the version. The image is that binary and a license file, on an empty base.

## What goes into the binary

### The UI is embedded if built, a placeholder if not
**Chose:** `bowerbird-ui`'s build script embeds `ui/dist` when it exists, and a placeholder page when it does not. CI runs `pnpm build` first and sets `BOWERBIRD_UI_REQUIRED=1`, so a missing UI fails there.
**Over:** a build script that runs pnpm; committing the built files.
**Because:** a change in Rust alone should not need node. pnpm in `build.rs` would hide a network step inside cargo. Committed files go stale and fill every diff.
**Revisit if:** a release ever ships with the placeholder.

### TLS roots compiled in
**Chose:** Mozilla's roots from `webpki-root-certs`, set in `bowerbird_http::client_builder`. Every reqwest client starts from that builder.
**Over:** reqwest's default, which reads `/etc/ssl/certs` on Linux; `webpki-roots`, whose format reqwest's `Certificate::from_der` cannot take.
**Because:** the image is empty ([invariant 5](../../INVARIANTS.md)), so it has no roots of its own.
**Given up:** roots update when the crate does, not with the host.
**Revisit if:** someone needs a private CA. Add a setting for extra roots.

### aws-lc-rs as the rustls provider
**Chose:** aws-lc-rs, the default of rustls and reqwest. `deny.toml` bans `ring`, `openssl-sys` and `native-tls`.
**Over:** ring.
**Because:** ring's provider is deprecated in rustls 0.23.48, which fails clippy under `-D warnings`. To use it, every crate that pulls in rustls would need its defaults turned off. aws-lc-rs builds static for musl without cmake.
**Given up:** about 13 s on a cold build and 2 MB of binary.
**Revisit if:** aws-lc-sys stops building on musl without cmake, or the binary's size matters.

### The version is counted by CI and compiled in
**Chose:** `.github/version.sh` counts the version, and CI passes it in as `BOWERBIRD_VERSION` ([release.md](../release.md)). Only the binary's own crate reads it. `main` hands it to `build::stamp` first, and every other crate asks `build::version()`. A build without it reads `X.Y.0+unstamped`, and one off main `X.Y.0+branch`.
**Over:**
- Reading it in a shared crate, which recompiled 34 crates on every merge. Now it is 1.
- Passing it through every constructor.
- A `build.rs` that runs git. It would rebuild the workspace on every local commit, and fail in a tree without `.git`.
- Reading it from the environment while running.
- Calling a build without a version `0.0.0`. A relay would refuse it.

**Because:** a new version is one edit in `Cargo.toml` and its lock lines, and the binary says the same version wherever it runs. `X.Y.0` is the lowest build of that minor, so a relay that asks for `X.Y.0` takes local and branch builds too.
**Revisit if:** a relay has to tell local builds apart, or main stops squash-merging, which would break the count.

## Profiles

### Small dev profile
**Chose:** line tables only for our crates, no debug info for dependencies, and incremental off (`[profile.dev]` in `Cargo.toml`).
**Over:** cargo's defaults: full debug info and incremental on.
**Because:** each worktree has its own `target/`, and many of them fill a disk. Full debug info and incremental data were over half of one. Line tables still give the file and line in panics and backtraces of our code. sccache cannot cache an incremental crate, so incremental off lets worktrees share our crates too.
**Revisit if:** edit-and-rebuild without sccache gets slow. For a debugger, set `CARGO_PROFILE_DEV_DEBUG=full` for that build.

### Dependencies optimized in dev
**Chose:** `opt-level = 3` for every dependency in the dev profile. Our crates stay unoptimized.
**Over:** no optimization, cargo's default; optimizing our crates too.
**Because:** the tests spend much of their time in dependencies' code. The test programs took 732 s without this and 477 s with it. A build from nothing takes 164 s longer; a build from the cache does not. With our crates optimized too, the build had not finished after 30 minutes.
**Revisit if:** most runs build from nothing.

### No cross-crate LTO in release
**Chose:** `lto = false` in `[profile.release]`, so each crate is optimized on its own as it compiles.
**Over:** thin LTO, which leaves all the machine code to the final link.
**Because:** after a merge, with every crate of ours rebuilt, thin LTO took 292 s and this 215 s. The binary did not grow. Nothing in Bowerbird is so busy that it misses inlining across crates.
**Revisit if:** a profile shows hot code split across crates.

### The relay's own release profile
**Chose:** `[profile.relay]`: release with fat LTO and one codegen unit. `relay.yml` and `deploy/relay/Dockerfile` build with it.
**Over:** the workspace's release profile.
**Because:** the relay is small, so a slower link costs little. Fat LTO makes it 5.5 MB in place of 7.4 MB.

## Tests

### One test program per crate
**Chose:** a crate with many test files sets `autotests = false`, and each file in `tests/` is a module of `tests/main.rs`. `cargo test -p bowerbird-engine --test main choosing::` runs one file. A file is its own program (a `[[test]]` in the crate's `Cargo.toml`) only when it:
- sets something for the whole process, like a log subscriber or a panic hook
- fills the disk
- is run by hand

**Over:** cargo's default, a program per file; cargo-nextest.
**Because:** every program links the whole workspace again, and programs run one after another. The builds went from 463 s to 287 s. `every_test_file_runs` fails on a file that nothing names, which cargo would skip silently. `a_test_program_of_its_own_says_why` lists each other program with its reason. How to write a test: [tests.md](../conventions/tests.md).
**Revisit if:** tests in one program disturb each other.

### Known vulnerabilities are checked in CI and daily
**Chose:** `cargo deny check` and `pnpm audit --prod` for `ui/` run in ci.yml. `advisories.yml` checks main each day: `cargo deny`, and `pnpm audit` with dev dependencies for `ui/` and `deploy/relay`. It opens or updates one `security` issue titled `Known vulnerability: <ids>`.
**Over:** auditing dev dependencies in ci.yml too; one issue per failure.
**Because:** a new advisory on an unchanged lock file fails no pull request, so main needs its own check. Only production packages ship in the UI, and an advisory on a build tool would block every pull request. A build tool still runs beside our source, and wrangler beside the deploy token, so each day's check covers them.
**Revisit if:** a pull request adds a build tool with a known advisory, and a day is too long to wait.

## What ships

### Images are built by crane, not Docker
**Chose:** `crane` in `image.yml`, onto an empty base.
**Over:** `docker build`; Nix with skopeo.
**Because:** jobs on `catflap-linux` have no Docker daemon, and the image is so small that a Dockerfile adds nothing. `local/Dockerfile` is for the local Compose build alone, because a laptop has Docker and no crane. It is never published.

### Third-party licenses ship with the binary
**Chose:** `.github/third-party-notices.sh` writes `/THIRD-PARTY-NOTICES` into each published image, Bowerbird's and the relay's, and `release.sh` puts it beside the released binary. It holds the license files of the linked crates, the UI's packages and fonts, and Rust's standard library, read from the sources the build used.
**Over:** `cargo-about`; a list in the repository; texts compiled into the binary.
**Because:** most of these licenses ask that their text go with the binary. A list made with each image cannot go stale, and a short script needs no new tool.
**Revisit if:** the local build is given to others. It has no such file.

### GitHub signs the image, with no key of ours
**Chose:** image.yml's `attest` job signs two statements with `actions/attest`: how the image was built, and what it contains. Both also name the two binaries, so release files need no signing of their own. `.github/sbom.sh` writes the list from the packages the license file is made from.
**Over:** a cosign key; cosign without a key, which signs through the same service; syft, which reads whole lock files and so lists build and test packages.
**Because:** a key of ours could leak or get lost. Only this job may sign, and it runs no dependency's code.
**Watch for:** GitHub signs for a private repository only on an Enterprise plan, so the job is skipped unless the repository is public.

### The relay is a second binary in this workspace
**Chose:** the crate `bowerbird-relay`. Of Bowerbird's crates it links only `bowerbird-upstream`, which holds everything the relay and Bowerbird's relay client must agree on. Its deploy files are in `deploy/relay/`, and [relay.md](relay.md) has its hosting.
**Over:** its own repository, with a copy of the client's paths and names.
**Because:** a copy drifts and nothing fails. Here a test drives `RelayFormat` itself against the relay. No Bowerbird crate depends on the relay.
