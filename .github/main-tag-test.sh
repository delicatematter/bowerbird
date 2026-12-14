#!/usr/bin/env bash
# Tests main-tag.sh against a throwaway repository: main is a → b → c, side branches off a.
set -euo pipefail
script="$(cd "$(dirname "$0")" && pwd)/main-tag.sh"
repo=$(mktemp -d)
trap 'rm -rf "$repo"' EXIT
cd "$repo"
export GIT_AUTHOR_NAME=t GIT_AUTHOR_EMAIL=t@example.invalid GIT_COMMITTER_NAME=t GIT_COMMITTER_EMAIL=t@example.invalid
git init -q -b main
commit() { git commit -q --allow-empty -m "$1" && git rev-parse HEAD; }
a=$(commit a) b=$(commit b) c=$(commit c)
git switch -q -c side "$a"
side=$(commit side)
git switch -q --orphan gone
gone=$(commit gone)

failed=0
expect() { # expect <moves|stays> <built> <current>
  local got=stays
  if "$script" "$2" "$3" "$c" >/dev/null; then got=moves; fi
  if [ "$got" != "$1" ]; then echo "FAIL: built=$2 current=$3: want $1, got $got"; failed=1; fi
}
expect moves "$c" "$a"    # newer
expect stays "$a" "$c"    # older
expect stays "$c" "$c"    # same
expect stays "$side" "$a" # built is not on main
expect stays "$c" ""      # :main unknown
expect moves "$c" "$gone" # main's history was rewritten
exit $failed
