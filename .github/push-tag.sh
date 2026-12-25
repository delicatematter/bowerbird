#!/usr/bin/env bash
# Usage: push-tag.sh <tag> <commit>, with the private half of the deploy key on stdin
# Pushes the tag as the deploy key that deploy/linux/tagkey.sh made. The commit must be in this clone.
set -euo pipefail
tag=$1 commit=$2
here=$(cd "$(dirname "$0")" && pwd)
umask 077
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cat >"$work/key"

# Only this key and only the pinned host keys, whatever the machine has.
export GIT_SSH_COMMAND="ssh -F /dev/null -l git -i '$work/key' -o IdentitiesOnly=yes -o IdentityAgent=none -o BatchMode=yes \
-o StrictHostKeyChecking=yes -o UserKnownHostsFile='$here/known_hosts' -o GlobalKnownHostsFile=/dev/null"
git push "ssh://github.com/$GITHUB_REPOSITORY.git" "$commit:refs/tags/$tag"
