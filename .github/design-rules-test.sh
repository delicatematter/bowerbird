#!/usr/bin/env bash
# Tests .claude/hooks/design-rules.sh and `design-review.sh check`, in a throwaway repository.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd -P)
dir=$(cd "$(mktemp -d)" && pwd -P)
trap 'rm -rf "$dir"' EXIT
export TMPDIR=$dir/tmp GIT_CONFIG_GLOBAL=/dev/null GIT_AUTHOR_NAME=t GIT_AUTHOR_EMAIL=t GIT_COMMITTER_NAME=t GIT_COMMITTER_EMAIL=t
failed=0
fail() { echo "FAIL: $*"; failed=1; }

main=$dir/main tree=$dir/tree
mkdir -p "$TMPDIR" "$main/ui/src" "$main/crates/bowerbird-ui/src" "$main/docs"
cp "$root/docs/design-principles.md" "$main/docs/"
echo a >"$main/ui/src/a.tsx"
git -C "$main" init -qb main
git -C "$main" add -A
git -C "$main" commit -qm one
git -C "$main" update-ref refs/remotes/origin/main main
git -C "$main" worktree add -q -b change "$tree"

# hook <agent> <tool> <its path or command>
hook() {
  jq -n --arg a "$1" --arg t "$2" --arg v "$3" --arg c "$main" '{session_id: "s", agent_id: $a, cwd: $c, tool_name: $t,
    hook_event_name: "PreToolUse", tool_input: (if $t == "Bash" then {command: $v} else {file_path: $v} end)}' |
    "$root/.claude/hooks/design-rules.sh"
}

n=0
while IFS='|' read -r tool value from; do
  n=$((n + 1))
  out=$(hook "shown$n" "$tool" "$value" | jq -r '.hookSpecificOutput | .additionalContext // .permissionDecisionReason')
  [ "$(grep -cE '^## D[0-9]+\. ' <<<"$out")" -ge 12 ] || fail "$tool $value: not all the principles"
  grep -qF "from $from/docs/design-principles.md" <<<"$out" || fail "$tool $value: not from $from"
  [ -z "$(hook "shown$n" "$tool" "$value")" ] || fail "$tool $value: shown twice"
done <<SHOWN
Read|$tree/ui/src/a.tsx|$tree
Edit|$tree/ui/src/a.tsx|$tree
Bash|cat ui/src/a.tsx|$main
Bash|cd $tree && sed -i s/a/b/ "ui/src/a.tsx"|$tree
Bash|cd $tree/ui && pnpm check|$tree
Bash|cd ui && ls|$main
Bash|cd $tree && grep -rn Save ui|$tree
Bash|cat $tree/docs/components.md|$tree
SHOWN
[ "$(hook new Write "$tree/ui/src/b.tsx" | jq -r .hookSpecificOutput.permissionDecision)" = deny ] || fail 'a first touch that edits goes ahead'

while IFS='|' read -r tool value; do
  [ -z "$(hook other "$tool" "$value")" ] || fail "shown for: $tool $value"
done <<OTHER
Edit|$tree/crates/bowerbird-ui/src/lib.rs
Bash|cargo test -p bowerbird-ui && ls crates/bowerbird-ui/src
Bash|cd $tree && git commit -m "a quick build"
Read|$dir/elsewhere/ui/src/a.tsx
OTHER

jq -n '{session_id: "s", agent_id: "shown1", hook_event_name: "PostCompact"}' | "$root/.claude/hooks/design-rules.sh"
[ -n "$(hook shown1 Read "$tree/ui/src/a.tsx")" ] || fail 'not shown again after a compaction'

check() { (cd "$tree" && "$root/.github/design-review.sh" check >/dev/null); }
commit() { git -C "$tree" add -A && git -C "$tree" commit -qm "$1"; }
echo t >"$tree/ui/src/a.test.ts"
commit test
check || fail 'a change to a test needs a review'
echo b >>"$tree/ui/src/a.tsx"
commit look
! check || fail 'an unreviewed change passes'
id=$(git -C "$tree" diff origin/main HEAD -- ui/src/a.tsx | git patch-id --stable | cut -d' ' -f1)
git -C "$tree" commit -q --amend --no-edit --trailer "Design-review: pass $id"
check || fail 'a reviewed change is refused'
echo c >>"$tree/ui/src/a.tsx"
commit more
! check || fail 'a change after the review passes'
exit $failed
