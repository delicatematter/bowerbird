#!/usr/bin/env bash
# Tests version.sh against a throwaway repository whose main edits Cargo.toml's version.
set -euo pipefail
script="$(cd "$(dirname "$0")" && pwd)/version.sh"
repo=$(mktemp -d)
trap 'rm -rf "$repo"' EXIT
cd "$repo"
export GIT_AUTHOR_NAME=t GIT_AUTHOR_EMAIL=t@example.invalid GIT_COMMITTER_NAME=t GIT_COMMITTER_EMAIL=t@example.invalid
git init -q -b main
# manifest <workspace version> [dependency version]: a dependency's `version =` line is never it.
manifest() {
  printf '[workspace]\nmembers = ["crates/*"]\n\n[workspace.package]\nversion = "%s"\nrust-version = "1.100"\n\n[workspace.dependencies.serde]\nversion = "%s"\n' \
    "$1" "${2:-1}" >Cargo.toml
}
commit() { git add -A && git commit -q --allow-empty -m "$1" && git rev-parse HEAD; }

manifest 0.1.0
first=$(commit first)
second=$(commit second)
third=$(commit third)
manifest 0.1.0 2
dependency=$(commit dependency)
manifest 0.1.0 2
rewritten=$(sed 's/^version = "0.1.0"/version   =   "0.1.0"/' Cargo.toml) && printf '%s\n' "$rewritten" >Cargo.toml
same=$(commit "the line rewritten, its value kept")
manifest 0.2.0
minor=$(commit minor)
after_minor=$(commit "after minor")
manifest 1.0.0
major=$(commit major)
after_major=$(commit "after major")
git switch -q -c branch "$third"
manifest 0.3.0
branch=$(commit branch)
git switch -q main

failed=0
expect() { # expect <name> <commit> <version>
  local got
  git switch -q --detach "$2"
  got=$("$script" main 2>&1) || got="failed: $got"
  if [ "$got" != "$3" ]; then echo "FAIL $1: want $3, got $got"; failed=1; fi
}
expect "the commit that sets it is X.Y.0" "$first" 0.1.0
expect "an unchanged version counts up" "$second" 0.1.1
expect "and up" "$third" 0.1.2
expect "a dependency's version resets nothing" "$dependency" 0.1.3
expect "a rewrite with the same value resets nothing" "$same" 0.1.4
expect "a minor change is X.Y.0 at that commit" "$minor" 0.2.0
expect "and X.Y.1 at the next" "$after_minor" 0.2.1
expect "a major change is X.0.0 at that commit" "$major" 1.0.0
expect "and X.0.1 at the next" "$after_major" 1.0.1
expect "a commit off main says so, with its own X.Y.0" "$branch" 0.3.0+branch
git switch -q main
manifest 1.0.2
git commit -q -am "a third number"
expect "a third number other than 0 is refused" HEAD "failed: version.sh: the workspace version '1.0.2' is not X.Y.0"
exit $failed
