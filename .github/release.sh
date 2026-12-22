#!/usr/bin/env bash
# Usage: release.sh dry-run|publish
# Releases the newest commit on main whose image.yml run passed, under the version that image is
# already stamped with: no build, no new number. Needs main's full history and the tags.
set -euo pipefail
mode=$1
[[ $mode == dry-run || $mode == publish ]] || { echo "usage: release.sh dry-run|publish"; exit 2; }
image=ghcr.io/delicatematter/bowerbird
api="$GITHUB_API_URL/repos/$GITHUB_REPOSITORY"
work=$(mktemp -d)
draft=

fail() { echo "::error::$*"; exit 1; }
call() { curl -fsS -H "Authorization: Bearer $GITHUB_TOKEN" -H "Accept: application/vnd.github+json" "$@"; }
cleanup() {
  [ -z "$draft" ] || call -X DELETE "$api/releases/$draft" || true
  rm -rf "$work"
}
trap cleanup EXIT

previous=$(git tag --list 'v[0-9]*' --sort=-version:refname | head -n 1)
range=origin/main
if [ -n "$previous" ]; then
  git merge-base --is-ancestor "$previous" origin/main || fail "$previous is not on main"
  range="$previous..origin/main"
fi
echo "Previous release: ${previous:-none}"

call "$api/actions/workflows/image.yml/runs?branch=main&status=success&per_page=100" \
  | jq -r '.workflow_runs[].head_sha' >"$work/built"
git rev-list --first-parent "$range" >"$work/commits"
# grep keeps the order of its input: main's, newest first.
commit=$(grep -xFf "$work/built" "$work/commits" | head -n 1 || true)
if [ -z "$commit" ]; then
  echo "Nothing to release: $(wc -l <"$work/commits") commits since, none with a finished image"
  exit 0
fi

printf '%s' "$GITHUB_TOKEN" | crane auth login ghcr.io -u "$GITHUB_ACTOR" --password-stdin 2>/dev/null
digest=$(crane digest "$image:$commit")
version=$(crane config --platform linux/amd64 "$image@$digest" \
  | jq -r '.config.Labels["org.opencontainers.image.version"] // empty')
[[ $version =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || fail "$image:$commit is stamped '$version', not X.Y.N"
tag="v$version"

for arch in amd64 arm64; do
  name="bowerbird-$version-linux-$arch"
  mkdir "$work/$arch"
  crane export --platform "linux/$arch" "$image@$digest" - | tar -x -C "$work/$arch" --no-same-owner bowerbird THIRD-PARTY-NOTICES
  file -b "$work/$arch/bowerbird"
  mkdir -p "$work/assets"
  tar --owner=0 --group=0 --numeric-owner -czf "$work/assets/$name.tar.gz" -C "$work/$arch" bowerbird THIRD-PARTY-NOTICES
done
(cd "$work/assets" && sha256sum -- *.tar.gz >SHA256SUMS)

if [ -n "$previous" ]; then
  # A squash merge's subject is its pull request's title and number.
  git log --first-parent --format='- %s' "$previous..$commit" >"$work/notes"
else
  echo "First release" >"$work/notes"
fi

echo "Commit:  $commit $(git log -1 --format=%s "$commit")"
echo "Tag:     $tag"
echo "Image:   $image@$digest as :$version and :latest"
echo "Files:"; (cd "$work/assets" && ls -l && cat SHA256SUMS)
echo "Notes:"; cat "$work/notes"
if [ "$mode" = dry-run ]; then echo "Dry run: nothing published"; exit 0; fi

# A draft until its files are up: publishing it makes the tag.
jq -n --arg tag "$tag" --arg commit "$commit" --rawfile notes "$work/notes" \
  '{tag_name: $tag, name: $tag, target_commitish: $commit, body: $notes, draft: true}' >"$work/release"
call "$api/releases" -d @"$work/release" >"$work/created"
draft=$(jq -er .id "$work/created")
upload=$(jq -er '.upload_url | sub("\\{.*"; "")' "$work/created")
for file in "$work"/assets/*; do
  call -H "Content-Type: application/octet-stream" --data-binary @"$file" "$upload?name=$(basename "$file")" >/dev/null
done
crane tag "$image@$digest" "$version"
crane tag "$image@$digest" latest
call -X PATCH "$api/releases/$draft" -d '{"draft": false, "make_latest": "true"}' | jq -r .html_url
draft=
