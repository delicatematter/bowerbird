#!/usr/bin/env bash
# Usage: deploy/linux/tagkey.sh [--dry-run]
# Makes the deploy key that release.yml pushes its tags with (docs/release.md), and replaces the
# last one. Needs ssh-keygen, and gh signed in as an admin of the repository.
#
# The private half goes to GitHub alone, which never gives it back. If it is lost, run this again.
# GitHub removes the key if that gh login is revoked: then run this again too.
set -euo pipefail

repo=delicatematter/bowerbird
title="release tags"
secret=RELEASE_TAG_KEY

fail() { echo "tagkey.sh: $*" >&2; exit 1; }

case "$#:${1:-}" in
  0:) ;;
  1:--dry-run)
    cat <<END
1. Make an ed25519 key pair in a temporary folder, which is removed at the end.
2. Add the public half to $repo as the deploy key "$title", with write access.
3. Store the private half as the secret $secret of the environment "release".
4. Remove any older deploy key named "$title".
5. Print the fingerprint of the public half.
Dry run: nothing was read or changed
END
    exit 0
    ;;
  *) fail "usage: tagkey.sh [--dry-run]" ;;
esac

for tool in ssh-keygen gh; do command -v "$tool" >/dev/null || fail "$tool is not installed"; done

umask 077
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
trap 'exit 130' INT TERM HUP

gh api "repos/$repo/environments/release" --silent || fail "gh cannot read the environment \"release\" of $repo"
old=$(gh repo deploy-key list --repo "$repo" --json id,title --jq ".[] | select(.title == \"$title\") | .id") ||
  fail "gh cannot list the deploy keys of $repo"

ssh-keygen -q -t ed25519 -N '' -C "$title" -f "$work/key"
gh repo deploy-key add "$work/key.pub" --repo "$repo" --title "$title" --allow-write >/dev/null || fail "GitHub did not add the deploy key"
gh secret set "$secret" --env release --repo "$repo" <"$work/key" >/dev/null || fail "GitHub did not store the secret: run this again"
for id in $old; do
  gh repo deploy-key delete "$id" --repo "$repo" >/dev/null || fail "the new key works, but the old deploy key $id is still there"
done
ssh-keygen -lf "$work/key.pub"
