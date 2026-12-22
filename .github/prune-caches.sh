#!/usr/bin/env bash
# Usage: prune-caches.sh <key prefix...>
# Keeps main's newest Actions cache for each prefix and deletes every other: an older one, a
# branch's, one of a key no workflow uses now. At 10 GiB GitHub evicts, and it may take one in use.
# Needs GITHUB_TOKEN with actions: write.
set -euo pipefail
api="$GITHUB_API_URL/repos/$GITHUB_REPOSITORY/actions/caches"
auth=(-H "Authorization: Bearer $GITHUB_TOKEN" -H "Accept: application/vnd.github+json")
curl -fsS "${auth[@]}" "$api?sort=created_at&direction=desc&per_page=100" \
  | jq -r --args '
      .actions_caches as $all
      | [$ARGS.positional[] as $p | first($all[] | select(.ref == "refs/heads/main" and (.key | startswith($p)))).id] as $keep
      | $all[] | select(.id | IN($keep[]) | not) | "\(.id) \(.ref) \(.key)"' "$@" \
  | while read -r id name; do
      echo "deleting $name"
      curl -fsS -X DELETE "${auth[@]}" "$api/$id" || echo "::warning::could not delete cache $id"
    done
