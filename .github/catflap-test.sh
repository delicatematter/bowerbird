#!/usr/bin/env bash
# cargo test --locked --all-features, within a Catflap VM's small disk. bowerbird-engine
# has over a hundred integration tests, each a static binary; built at once they fill it. So
# they build and run a batch at a time, and each batch's binaries go before the next.
set -euo pipefail
# /tmp is a 4 GB tmpfs, too small for kept_files' copies.
export TMPDIR=$RUNNER_TEMP
batch=${BATCH:-12}
out=target/$CARGO_BUILD_TARGET/debug

# Test binaries are <name>-<16 hex>; build scripts keep theirs, or they would rebuild.
drop_tests() {
  find "$out" -regextype posix-extended -type f -perm -u+x -regex '.*-[0-9a-f]{16}' ! -name 'build[-_]script*' -delete
}

cargo test --locked --all-features --workspace --exclude bowerbird-engine
drop_tests
cargo test --locked --all-features -p bowerbird-engine --lib --bins
cargo test --locked --all-features -p bowerbird-engine --doc
drop_tests

# No process substitution: a Catflap VM has no /dev/fd.
mapfile -t tests <<<"$(find crates/bowerbird-engine/tests -maxdepth 1 -name '*.rs' -exec basename {} .rs \; | grep -vx kept_files | sort)"
for ((i = 0; i < ${#tests[@]}; i += batch)); do
  args=()
  for t in "${tests[@]:i:batch}"; do args+=(--test "$t"); done
  cargo test --locked --all-features -p bowerbird-engine "${args[@]}"
  drop_tests
done

# Each kept_files test copies sparse videos of several GB in full; run together they fill the
# disk.
cargo test --locked --all-features -p bowerbird-engine --test kept_files -- --test-threads=1
