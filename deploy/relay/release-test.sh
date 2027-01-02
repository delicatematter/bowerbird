#!/usr/bin/env bash
# Tests `release.sh id`, the rule for when the relay is built and deployed, on a copy of this
# repository's tracked files.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd -P)
copy=$(mktemp -d)
trap 'rm -rf "$copy"' EXIT
(cd "$here/../.." && git ls-files -z | COPYFILE_DISABLE=1 tar --null -T - -cf -) | tar -xf - -C "$copy"
cd "$copy"
git init -q
git add -A
id() { deploy/relay/release.sh id; }
before=$(id)

failed=0
# expect <same|new> <what> <path>: appends a line to path, compares, then puts it back.
expect() {
  local want=$1 what=$2 path=$3 got=same
  cp "$path" "$copy.keep"
  echo "# touched" >>"$path"
  [ "$(id)" = "$before" ] || got=new
  mv "$copy.keep" "$path"
  if [ "$got" != "$want" ]; then echo "FAIL: $what ($path): want $want build, got $got"; failed=1; fi
}
expect new "the relay crate" crates/bowerbird-relay/src/main.rs
expect new "a crate it links" crates/bowerbird-metadata-api/src/lib.rs
expect new "a module of that crate" crates/bowerbird-metadata-api/src/metadata_types.rs
expect new "the lock file" Cargo.lock
expect new "the workspace manifest" Cargo.toml
expect new "the toolchain" rust-toolchain.toml
expect new "the hosted config" deploy/relay/cloudflare.toml
expect new "the Worker" deploy/relay/worker/index.ts
expect new "the workflow" .github/workflows/relay.yml
expect new "the license texts" .github/third-party-notices.sh
expect new "their list of packages" .github/linked-packages.sh
expect same "the relay's tests" crates/bowerbird-relay/tests/about.rs
expect same "the relay's README" crates/bowerbird-relay/README.md
expect same "an unrelated crate" crates/bowerbird-engine/src/lib.rs
expect same "a dev-dependency of the relay" crates/bowerbird-core/src/lib.rs
expect same "the UI" ui/package.json
expect same "another workflow" .github/workflows/ci.yml
expect same "the behavior list" BEHAVIORS.md
expect same "a crate the relay does not link yet" crates/bowerbird-ui/src/lib.rs

# A crate the relay comes to link counts from then on.
manifest=crates/bowerbird-metadata-api/Cargo.toml
awk '{ print } /^\[dependencies\]$/ { print "bowerbird-ui = { path = \"../bowerbird-ui\" }" }' "$manifest" >"$copy.toml"
mv "$copy.toml" "$manifest"
before=$(id)
expect new "a crate newly linked" crates/bowerbird-ui/src/lib.rs

[ "$(cd / && "$copy/deploy/relay/release.sh" id)" = "$before" ] || { echo "FAIL: the id depends on the working directory"; failed=1; }
exit $failed
