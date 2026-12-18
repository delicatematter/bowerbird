#!/usr/bin/env bash
# Usage: version.sh [main ref, default origin/main]
# Prints the version of the checked-out commit (docs/release.md), which CI hands to the compiler
# as BOWERBIRD_VERSION. On main's first-parent line: X.Y.N, where X.Y.0 is the workspace version
# in Cargo.toml and N counts the commits after the newest one that changed its value. Off it (a
# branch): X.Y.0+branch, as its place among main's counts is not known.
# Needs main's full history in the checkout.
set -euo pipefail
main=${1:-origin/main}

fail() { echo "version.sh: $*" >&2; exit 1; }

[ "$(git rev-parse --is-shallow-repository)" = false ] || fail "a shallow clone cannot count (fetch-depth: 0)"

# The workspace version at <commit>; empty where it has none.
value() {
  { git show "$1:Cargo.toml" 2>/dev/null || true; } |
    awk '/^\[/ { in_package = ($0 == "[workspace.package]") }
         in_package && /^version *=/ { gsub(/^version *= *"|".*$/, ""); print; exit }'
}

head=$(git rev-parse HEAD)
own=$(value "$head")
[[ $own =~ ^[0-9]+\.[0-9]+\.0$ ]] || fail "the workspace version '$own' is not X.Y.0"

# Not grep -q: it would close the pipe early, and pipefail reads rev-list's SIGPIPE as no match.
if ! git rev-list --first-parent "$main" | grep -x "$head" >/dev/null; then
  echo "$own+branch"
  exit 0
fi

# -G only narrows the walk to commits that touch a `version =` line; the value decides.
for commit in $(git log --first-parent --format=%H -G'^version *=' "$head" -- Cargo.toml); do
  if [ "$(value "$commit")" != "$(value "$commit^")" ]; then
    echo "${own%.0}.$(git rev-list --first-parent --count "$commit..$head")"
    exit 0
  fi
done
fail "no commit on main sets the workspace version"
