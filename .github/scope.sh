#!/usr/bin/env bash
# What a run must check, for $GITHUB_OUTPUT. Everything, except on a branch dispatched by hand,
# where what the branch changed since main decides:
#   tests=pages  only the UI, docs or site: the tests of the crates that read those files.
#   link=true    dependencies, a build script or CI: the binaries might stop being static.
# Needs main's history (fetch-depth: 0).
set -euo pipefail
tests=all link=true
if [ "$GITHUB_EVENT_NAME" = workflow_dispatch ] && [ "$GITHUB_REF_NAME" != main ]; then
  changed=$(git diff --name-only "$(git merge-base origin/main HEAD)" HEAD)
  echo "$changed" >&2
  grep -qvE '^(ui|docs|site)/|^[^/]+\.md$' <<<"$changed" || tests=pages
  grep -qE '(^|/)Cargo\.(toml|lock)$|(^|/)build\.rs$|^rust-toolchain\.toml$|^\.cargo/|^\.github/' <<<"$changed" || link=false
fi
printf 'tests=%s\nlink=%s\n' "$tests" "$link"
