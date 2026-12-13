#!/usr/bin/env bash
# Args: output files of the failed checks. curl and jq: the CI image has no gh.
set -euo pipefail
prefix="Known vulnerability:"
api="$GITHUB_API_URL/repos/$GITHUB_REPOSITORY"
auth=(-H "Authorization: Bearer $GITHUB_TOKEN" -H "Accept: application/vnd.github+json")

# Only the ids of findings: cargo deny also quotes deny.toml's ignored ids in warnings.
ids=$(grep -ohE 'ID: RUSTSEC-[0-9]{4}-[0-9]{4}|advisories/GHSA(-[0-9a-z]{4}){3}' "$@" |
  sed 's|.*[ /]||' | sort -u | paste -sd ' ' - || true)
title="$prefix ${ids:-$(for f; do basename "$f" .txt; done | paste -sd ' ' -)}"
body=$(
  printf 'The daily advisory check failed on `main`: %s/%s/actions/runs/%s\n' \
    "$GITHUB_SERVER_URL" "$GITHUB_REPOSITORY" "$GITHUB_RUN_ID"
  for f; do printf '\n### %s\n\n```\n%s\n```\n' "$(basename "$f" .txt)" "$(head -c 20000 "$f")"; done
)
payload=$(jq -n --arg t "$title" --arg b "$body" '{title: $t, body: $b, labels: ["security"]}')

open=$(curl -fsS "${auth[@]}" "$api/issues?state=open&labels=security&per_page=100" |
  jq -r --arg p "$prefix" '[.[] | select(.pull_request == null and (.title | startswith($p)))][0].number // empty')
if [ -n "$open" ]; then
  curl -fsS "${auth[@]}" -X PATCH "$api/issues/$open" -d "$payload" | jq -r '"updated " + .html_url'
else
  curl -fsS "${auth[@]}" -X POST "$api/issues" -d "$payload" | jq -r '"opened " + .html_url'
fi
