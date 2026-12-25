#!/usr/bin/env bash
# Usage: release.sh pack|publish <folder>
# Releases the image :main names, the newest whose image.yml run passed its checks, under the
# version it is already stamped with: no build, no new number.
#   pack      writes the release into the folder. Needs main's full history and the tags.
#   publish   publishes what is there. sign-packages.sh ran in between.
set -euo pipefail
mode=$1 folder=$2
image=ghcr.io/delicatematter/bowerbird
api="$GITHUB_API_URL/repos/$GITHUB_REPOSITORY"
work=$(mktemp -d)
draft=
# Out of the environment, so no program this starts has it.
tag_key=${RELEASE_TAG_KEY:-}
unset RELEASE_TAG_KEY

fail() { echo "::error::$*"; exit 1; }
call() { curl -fsS -H "Authorization: Bearer $GITHUB_TOKEN" -H "Accept: application/vnd.github+json" "$@"; }
cleanup() {
  [ -z "$draft" ] || call -X DELETE "$api/releases/$draft" || true
  rm -rf "$work"
}
trap cleanup EXIT
printf '%s' "$GITHUB_TOKEN" | crane auth login ghcr.io -u "$GITHUB_ACTOR" --password-stdin 2>/dev/null

if [ "$mode" = publish ]; then
  field() { jq -r ".$1" "$folder/release.json"; }
  tag=$(field tag) commit=$(field commit) digest=$(field digest)
  minor=${tag%.*}
  (cd "$folder/assets" && sha256sum -- *.tgz *.deb *.rpm >SHA256SUMS && cat SHA256SUMS)
  # A draft until its files are up. Publishing it makes the tag, unless the deploy key pushed it.
  jq --rawfile notes "$folder/notes" \
    '{tag_name: .tag, name: .tag, target_commitish: .commit, body: $notes, draft: true}' "$folder/release.json" >"$work/release"
  call "$api/releases" -d @"$work/release" >"$work/created"
  draft=$(jq -er .id "$work/created")
  upload=$(jq -er '.upload_url | sub("\\{.*"; "")' "$work/created")
  for file in "$folder"/assets/*; do
    call -H "Content-Type: application/octet-stream" --data-binary @"$file" "$upload?name=$(basename "$file")" >/dev/null
  done
  for name in "$tag" "$minor" "${minor%.*}" latest; do crane tag "$image@$digest" "$name"; done
  id=$draft
  if [ -n "$tag_key" ]; then
    printf '%s\n' "$tag_key" | .github/push-tag.sh "$tag" "$commit"
    # Nobody can delete the tag, so the draft stays too.
    draft=
    echo "Pushed $tag. If the next step fails, publish its draft release by hand."
  fi
  call --retry 5 --retry-all-errors -X PATCH "$api/releases/$id" -d '{"draft": false, "make_latest": "true"}' | jq -r .html_url
  draft=
  # The dnf source is on the site.
  call "$api/actions/workflows/pages.yml/dispatches" -d '{"ref": "main"}'
  exit 0
fi

previous=$(git tag --list 'v[0-9]*' --sort=-version:refname | head -n 1)
range=origin/main
if [ -n "$previous" ]; then
  git merge-base --is-ancestor "$previous" origin/main || fail "$previous is not on main"
  range="$previous..origin/main"
fi
echo "Previous release: ${previous:-none}"

# The digest from here on: :main may move meanwhile.
digest=$(crane digest "$image:main")
crane config --platform linux/amd64 "$image@$digest" >"$work/config"
label() { jq -r --arg name "org.opencontainers.image.$1" '.config.Labels[$name] // empty' "$work/config"; }
commit=$(label revision)
version=$(label version)
if ! git rev-list --first-parent "$range" | grep -xF -- "$commit" >/dev/null; then
  echo "Nothing to release: :main is at $commit, which is not a commit since then"
  exit 0
fi
[[ $version =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || fail "$image@$digest is stamped '$version', not X.Y.N"
tag="v$version"
# The labels are whatever the pusher wrote. This is GitHub's own record of the build.
GH_TOKEN=$GITHUB_TOKEN gh attestation verify "oci://$image@$digest" --repo "$GITHUB_REPOSITORY" \
  --signer-workflow "$GITHUB_REPOSITORY/.github/workflows/image.yml" --source-ref refs/heads/main --source-digest "$commit" ||
  fail "$image@$digest was not built by image.yml from $commit on main"

mkdir -p "$folder/assets"
for arch in amd64 arm64; do
  mkdir "$work/$arch"
  crane export --platform "linux/$arch" "$image@$digest" - | tar -x -C "$work/$arch" --no-same-owner bowerbird THIRD-PARTY-NOTICES
  file -b "$work/$arch/bowerbird"
  .github/packages.sh "$version" "$arch" "$work/$arch" "$folder/assets"
done

if [ -n "$previous" ]; then
  # A squash merge's subject is its pull request's title and number.
  git log --first-parent --format='- %s' "$previous..$commit" >"$folder/notes"
else
  echo "First release" >"$folder/notes"
fi
jq -n --arg tag "$tag" --arg commit "$commit" --arg digest "$digest" '$ARGS.named' >"$folder/release.json"
echo "tag=$tag" >>"$GITHUB_OUTPUT"

echo "Commit: $(git log -1 --format=%s "$commit")"
cat "$folder/release.json"
ls -l "$folder/assets"
echo "Notes:"; cat "$folder/notes"
