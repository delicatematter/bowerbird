#!/usr/bin/env bash
# Usage: linked-packages.sh [crate], bowerbird by default
# Prints the packages linked into the crate's binary: its crates for $CARGO_BUILD_TARGET and, for
# bowerbird, the UI's packages from ui/node_modules. Tab-separated: name, version, license,
# repository, folder, package URL.
set -euo pipefail
cd "$(dirname "$0")/.."
crate=${1:-bowerbird}
cargo metadata --locked --format-version 1 --filter-platform "$CARGO_BUILD_TARGET" | jq -r --arg crate "$crate" '
  (.packages | map({key: .id, value: .}) | from_entries) as $packages
  | (.resolve.nodes | map({key: .id, value: [.deps[] | select(any(.dep_kinds[]; .kind == null)) | .pkg]})
      | from_entries) as $links
  | {seen: {}, next: [$packages[] | select(.name == $crate) | .id]}
  | until(.next == []; .seen += (.next | map({key: ., value: true}) | from_entries)
      | .seen as $seen | .next |= ([.[] | $links[.][]] | unique | map(select($seen[.] | not))))
  | .seen | keys[] | $packages[.] | select(.source != null)
  | [.name, .version, .license // "see its file", .repository // "-", (.manifest_path | rtrimstr("/Cargo.toml")),
     "pkg:cargo/\(.name)@\(.version)"]
  | @tsv'
[ "$crate" = bowerbird ] || exit 0
(cd ui && pnpm licenses list --prod --json) | jq -r '
  .[][] | . as $p | range(.versions | length)
  | [$p.name, $p.versions[.], $p.license, $p.homepage // "-", $p.paths[.],
     "pkg:npm/\($p.name | sub("^@"; "%40"))@\($p.versions[.])"]
  | @tsv'
