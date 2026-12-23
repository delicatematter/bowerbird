#!/usr/bin/env bash
# Fails unless every job in .github/workflows runs on a self-hosted label: `catflap-linux`
# (arm64 or x86_64) or `catflap` (arm64). GitHub-hosted runners would spend the account's
# minutes and API budget.
#
# Line-based, not a YAML parser, so it fails closed: every `runs-on:` must be exactly
# `catflap-linux` or `catflap` (no other label, list, matrix or expression), and every
# job needs one at its own key level, which also rejects reusable-workflow jobs (`uses:`
# instead of `runs-on:`). Quoted `jobs` and `runs-on` keys fail too.
#
# Also fails on pull_request_target and its like, and on a job that a fork's pull request would start:
# in a file that names `pull_request`, every job compares the head's repository with ours, or runs
# only on the schedule (docs/architecture/ci.md). And on a checkout that leaves its token in
# .git/config, where every later step can read it.
set -euo pipefail
cd "$(dirname "$0")/workflows"
shopt -s nullglob
files=(*.yml *.yaml)
[ ${#files[@]} -gt 0 ] || { echo "no workflows found"; exit 1; }

if grep -nE '^([^#]|#[^ ])*pull_request_' "${files[@]}"; then
  echo '::error::pull_request is the only pull request event a workflow may use'; exit 1
fi

for file in "${files[@]}"; do
  grep -qE '^([^#]|#[^ ])*pull_request' "$file" || continue
  awk -v q="'" '
  function finish() { if (job != "" && !ok) { printf "%s: %s runs for a fork\n", FILENAME, job; bad = 1 } job = ""; ok = 0 }
  BEGIN {
    ours = "github.event.pull_request.head.repo.full_name == github.repository"
    clock = "if: ${{ github.event_name == " q "schedule" q " }}"
  }
  /^[ \t]*(#.*)?$/ { next }
  /^[^ ]/ { finish(); injobs = /^jobs:/; next }
  injobs && /^  [^ ]/ { finish(); job = $1; next }
  job != "" && /^    if:/ { inif = 1 }
  job != "" && /^    [^ ]/ && !/^    if:/ { inif = 0 }
  inif && (index($0, ours) || index($0, clock)) { ok = 1 }
  END { finish(); exit bad }
  ' "$file" || { echo "::error::every job in $file must skip a fork's pull request"; exit 1; }
done

awk '
function finish() { if (step) { printf "%s:%d: checkout without persist-credentials: false\n", file, step; bad = 1 } step = 0 }
/^[ \t]*(#.*)?$/ { next }
FNR == 1 || /^ *- / || /^ {0,4}[^ ]/ { finish() }
/uses:.*actions\/checkout@/ { step = FNR; file = FILENAME }
/^ *persist-credentials:[ ]*false[ ]*(#.*)?$/ { step = 0 }
END { finish(); exit bad }
' "${files[@]}" || { echo '::error::every checkout must set persist-credentials: false'; exit 1; }

awk -v q="'" '
function finish() {
  if (job != "" && !ok) { printf "%s: job %s has no accepted runs-on\n", file, job; bad = 1 }
  job = ""; ok = 0
}
BEGIN {
  valid = "^[ ]*runs-on:[ ]*catflap(-linux)?[ ]*(#.*)?$"
  quoted = "^[ ]*[\"" q "](jobs|runs-on)[\"" q "][ ]*:"
}
FNR == 1 { finish(); injobs = 0; jind = -1; kind = -1 }
{ file = FILENAME }
/^[ \t]*(#.*)?$/ { next }
{ match($0, /^ */); ind = RLENGTH }
$0 ~ quoted { printf "%s:%d: quoted key: %s\n", file, FNR, $0; bad = 1 }
/^[ \t]*runs-on:/ && $0 !~ valid { printf "%s:%d: %s\n", file, FNR, $0; bad = 1 }
ind == 0 { finish(); injobs = ($0 ~ /^jobs:[ ]*(#.*)?$/); next }
!injobs { next }
jind < 0 { jind = ind }
ind <= jind { finish(); job = $0; sub(/^ */, "", job); kind = -1; next }
kind < 0 { kind = ind }
ind == kind && /^[ ]*runs-on:/ { ok = 1 }
END { finish(); exit bad }
' "${files[@]}" || { echo '::error::every job must have runs-on: catflap-linux or catflap'; exit 1; }
