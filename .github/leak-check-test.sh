#!/usr/bin/env bash
# Tests leak-check.sh, and the hooks in a throwaway repository.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd -P)
check=$root/.github/leak-check.sh
dir=$(mktemp -d)
trap 'rm -rf "$dir"' EXIT
export GIT_CONFIG_GLOBAL=/dev/null GIT_AUTHOR_NAME=t GIT_AUTHOR_EMAIL=t GIT_COMMITTER_NAME=t GIT_COMMITTER_EMAIL=t
failed=0
fail() { echo "FAIL: $*"; failed=1; }

while IFS= read -r line; do
  ! "$check" text t <<<"$line" 2>/dev/null || fail "passes: $line"
done <<'LEAKS'
the log… is in /Users/jane/logs/x.txt
open file:///home/jane.doe/x
C:\Users\jane\x
Co-authored-by: Jane <jane@mail.example.co.uk>
write to jane+news@corp.io.
it answered on 192.168.1.20:8080
ssh 10.1.2.3.
(100.101.102.103)
http://172.31.0.9/
[fd12:3456:789a::1]
fe80::1
not 10.0.0.0/8 but 10.1.2.3
-----BEGIN OPENSSH PRIVATE KEY-----
use ghp_0123456789abcdefghijABCDEFGHIJ012345
LEAKS

while IFS= read -r line; do
  "$check" text t <<<"$line" || fail "refused: $line"
done <<'CLEAN'
Co-Authored-By: Claude Opus <noreply@anthropic.com>
Co-authored-by: bot <1+bot@users.noreply.github.com>
Generated with [Claude Code](https://claude.com/claude-code)
Claude-Session: https://claude.ai/code/session_0123456789abcdefghijklmn
it lives in ~/.config, /home/runner/work and /Users/<name>/x
https://example.org/home/jane
actions/checkout@v7.0.1, logo@2x.png, git@github.com:a/b.git, me@example.com
refuse 10.0.0.0/8, 192.168.0.0/16, fc00::/7 and fe80::/10
version 10.0.26100.1 and 110.1.2.3, 172.32.0.1, 192.0.2.7
std::fmt, fcntl::flock
CLEAN

"$check" text t <<<'jane@corp.io' 2>"$dir/log" || true
! grep -q jane "$dir/log" || fail 'the message repeats the leak'
mkdir "$dir/bin"
printf '#!/bin/sh\nexit 2\n' >"$dir/bin/grep"
chmod +x "$dir/bin/grep"
! PATH="$dir/bin:$PATH" "$check" text t <<<'jane@corp.io' 2>/dev/null || fail 'a grep that fails reads as clean'

git init -q --bare "$dir/remote"
git init -q -b main "$dir/repo"
cd "$dir/repo"
mkdir .github
cp "$check" .github/
git remote add origin "$dir/remote"
git config core.hooksPath "$root/.githooks"
git commit -q --allow-empty -m 'Clean' || fail 'commit-msg refused a clean message'
git push -q origin main || fail 'pre-push refused a clean commit'
! git commit -q --allow-empty -m 'By jane@corp.io' 2>/dev/null || fail 'commit-msg let a leak pass'
git commit -q --no-verify --allow-empty -m 'By jane@corp.io'
git commit -q --allow-empty -m 'Clean again'
! git push -q origin main 2>/dev/null || fail 'pre-push let a leak pass'
git reset -q --hard origin/main
"$check" commits HEAD || fail 'refused a clean author'
GIT_AUTHOR_EMAIL=jane@corp.io git commit -q --allow-empty -m 'Clean'
! "$check" commits HEAD 2>/dev/null || fail 'an author with an email address passes'
"$check" files || fail 'refused a clean tree'
echo 'AKIA0123456789ABCDEF' >key
git add key
! "$check" files 2>/dev/null || fail 'a file with a secret passes'
exit $failed
