#!/usr/bin/env bash
# Deletes every Actions cache whose key starts with $1 except the newest. rust-cache keys
# change with Cargo.lock and the toolchain, and GitHub keeps each until the 10 GiB limit
# evicts it; pruning holds this repo to about one entry per job.
# Needs GITHUB_TOKEN with actions: write.
set -euo pipefail
api="$GITHUB_API_URL/repos/$GITHUB_REPOSITORY/actions/caches"
auth=(-H "Authorization: Bearer $GITHUB_TOKEN" -H "Accept: application/vnd.github+json")
curl -fsS "${auth[@]}" "$api?key=$1&ref=refs/heads/main&sort=created_at&direction=desc&per_page=100" \
  | jq -r '.actions_caches[1:][].id' \
  | while read -r id; do
      echo "deleting cache $id"
      curl -fsS -X DELETE "${auth[@]}" "$api/$id" || echo "::warning::could not delete cache $id"
    done
