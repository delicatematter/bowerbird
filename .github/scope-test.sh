#!/usr/bin/env bash
# Tests scope.sh in a throwaway repository.
set -euo pipefail
scope=$(cd "$(dirname "$0")" && pwd -P)/scope.sh
dir=$(mktemp -d)
trap 'rm -rf "$dir"' EXIT
cd "$dir"
export GIT_CONFIG_GLOBAL=/dev/null GIT_AUTHOR_NAME=t GIT_AUTHOR_EMAIL=t GIT_COMMITTER_NAME=t GIT_COMMITTER_EMAIL=t
git init -q -b main
git commit -q --allow-empty -m base
git update-ref refs/remotes/origin/main HEAD

failed=0
# expect <tests> <link> <event> <ref> <changed path...>
expect() {
  local want="tests=$1 link=$2" event=$3 ref=$4 got path
  shift 4
  git checkout -q --detach origin/main
  for path in "$@"; do mkdir -p "$(dirname "$path")"; echo x >"$path"; done
  git add -A
  git commit -q --allow-empty -m change
  got=$(GITHUB_EVENT_NAME=$event GITHUB_REF_NAME=$ref "$scope" 2>/dev/null | xargs)
  [ "$got" = "$want" ] || { echo "FAIL: $event on $ref, $*: want $want, got $got"; failed=1; }
}
expect pages false workflow_dispatch b ui/src/a.ts docs/x.md BEHAVIORS.md site/index.html
expect all false workflow_dispatch b ui/src/a.ts crates/bowerbird/src/main.rs
expect all false workflow_dispatch b crates/bowerbird/README.md
expect all true workflow_dispatch b Cargo.lock
expect all true workflow_dispatch b crates/bowerbird-ui/build.rs
expect all true workflow_dispatch b .github/workflows/ci.yml
expect all true workflow_dispatch main ui/src/a.ts
expect all true push renovate/ui ui/pnpm-lock.yaml
expect all true schedule main ui/src/a.ts
exit $failed
