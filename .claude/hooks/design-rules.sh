#!/usr/bin/env bash
# Claude Code hook (.claude/settings.json). The first time an agent touches ui/, it is shown "The
# first rules" of docs/design-language.md. Subagents too: each has its own agent_id.
# Why not a .claude/rules file: docs/architecture/ci.md.
set -euo pipefail
command -v jq >/dev/null || exit 0
input=$(cat)
get() { jq -r "$1 // empty" <<<"$input"; }

agent=$(get .agent_id)
seen=${TMPDIR:-/tmp}/bowerbird-design-rules/$(get .session_id)-${agent:-main}
if [ "$(get .hook_event_name)" = PostCompact ]; then
  rmdir "$seen" 2>/dev/null || true # the summary may have dropped the rules
  exit 0
fi
[ ! -d "$seen" ] || exit 0

tool=$(get .tool_name) cwd=$(get .cwd)
bases=("$cwd") paths=()
if [ "$tool" = Bash ]; then
  paths+=("$cwd")
  words=$(get .tool_input.command | tr -s "[:space:]\"'\`;&|()<>=" '\n')
  while IFS= read -r base; do bases=("$base" "${bases[@]}"); done < <(grep -A1 -xE -e 'cd|-C' <<<"$words" | grep '^/' || true)
  while IFS= read -r path; do paths+=("$path"); done < <(grep -E '(^|/)ui(/|$)|(^|/)docs/components\.md$' <<<"$words" || true)
else
  paths+=("$(get '.tool_input.file_path // .tool_input.path')")
fi

# The document comes from the checkout the path is in: a worktree may be ahead of the session's.
doc=
for path in "${paths[@]}"; do
  for base in "${bases[@]}"; do
    full=$path/
    [[ $path == /* ]] || full=$base/$path/
    case $full in
      */ui/*) root=${full%/ui/*} ;;
      */docs/components.md/) root=${full%/docs/components.md/} ;;
      *) continue ;;
    esac
    [ -f "$root/docs/design-language.md" ] || continue
    doc=$root/docs/design-language.md
    break 2
  done
done
[ -n "$doc" ] || exit 0

rules=$(awk '/^## /{on = $0 == "## The first rules"} on && /^[0-9]+\. /' "$doc")
[ -n "$rules" ] || exit 0
mkdir -p "${seen%/*}"
mkdir "$seen" 2>/dev/null || exit 0 # a parallel call showed them

text="The first design rules of this repository, from $doc:

$rules

The rest of that document has the numbered rules for colors, tables, fields and buttons; docs/components.md lists the components to reuse. CI refuses a change to the look or text of ui/ until .github/design-review.sh has passed it: commit, then run it with your screenshots."
# Context arrives with the tool's result, too late for an edit. So a first touch that edits is refused once.
case $tool in
  Edit | Write) jq -n --arg t "$text

Nothing was written. Make the same call again, in line with these rules." \
    '{hookSpecificOutput: {hookEventName: "PreToolUse", permissionDecision: "deny", permissionDecisionReason: $t}}' ;;
  *) jq -n --arg t "$text" '{hookSpecificOutput: {hookEventName: "PreToolUse", additionalContext: $t}}' ;;
esac
