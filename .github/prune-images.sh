#!/usr/bin/env bash
# Usage: prune-images.sh dry-run|delete <package> releases|newest <keep> <leftover days> [<tag or digest to keep>...]
# Deletes the old versions of one of our container packages; image-keep.jq is the rule.
# Prints each one. Needs GITHUB_TOKEN with packages: write, and the Admin role on the package.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
mode=$1 package=$2 rule=$3 keep=$4 leftover=$5
shift 5
[[ $mode == dry-run || $mode == delete ]] || { echo "first argument: dry-run or delete"; exit 2; }
image="ghcr.io/$GITHUB_REPOSITORY_OWNER/$package"
api="$GITHUB_API_URL/orgs/$GITHUB_REPOSITORY_OWNER/packages/container/$package/versions"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
call() { curl -fsS -H "Authorization: Bearer $GITHUB_TOKEN" -H "Accept: application/vnd.github+json" "$@"; }

page=1
while :; do
  call "$api?per_page=100&page=$page" >"$work/page"
  jq '.[] | {id, digest: .name, created_at, tags: .metadata.container.tags}' "$work/page" >>"$work/versions"
  [ "$(jq length "$work/page")" -eq 100 ] || break
  page=$((page + 1))
done

# An index names its platforms' images, which have no tag of their own. One that cannot be
# read stops the run: its parts would look left over.
printf '%s' "$GITHUB_TOKEN" | crane auth login ghcr.io -u "$GITHUB_ACTOR" --password-stdin 2>/dev/null
jq -r 'select(.tags != [] or (.digest | IN($ARGS.positional[]))) | .digest' "$work/versions" --args "$@" >"$work/kept"
while read -r digest; do
  crane manifest "$image@$digest" >"$work/manifest"
  jq --arg digest "$digest" '{($digest): [.manifests[]?.digest]}' "$work/manifest" >>"$work/parts"
done <"$work/kept"

jq -n --slurpfile versions "$work/versions" --slurpfile parts "$work/parts" \
  '{versions: $versions, parts: ($parts | add)}' \
  | jq -r --arg rule "$rule" --argjson keep "$keep" --argjson leftover "$leftover" --argjson now "$(date +%s)" \
    '$ARGS.positional as $pins | '"$(cat "$here/image-keep.jq")"' | "\(.id) \(.digest) \(.created_at) \(.tags | join(","))"' \
    --args "$@" >"$work/delete"

all=$(jq -s 'map(select(.tags != [])) | length' "$work/versions") due=$(wc -l <"$work/delete") deleted=0
echo "$package: $(jq -s length "$work/versions") versions, $all tagged; $((due)) to delete"
while read -r id name; do
  if [ "$mode" = dry-run ]; then echo "would delete $name"; continue; fi
  # GitHub refuses one that was downloaded over 5,000 times.
  if call -X DELETE "$api/$id"; then
    echo "deleted $name"; deleted=$((deleted + 1))
  else
    echo "::warning::could not delete $package $name"
  fi
done <"$work/delete"
[ "$mode" = dry-run ] || [ "$due" -eq 0 ] || [ "$deleted" -gt 0 ] || { echo "::error::deleted none of $((due))"; exit 1; }
