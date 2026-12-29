#!/usr/bin/env bash
# A fresh agent judges what the branch changes in the UI against docs/design-language.md and the principles.
#   design-review.sh [screenshot...]  reviews; a pass is recorded in the last commit's message.
#                                     A layout change needs each page at 1512 and 1728 CSS pixels wide
#   design-review.sh check            fails when the UI changed and no pass is recorded for it
# The record names the change by its patch-id, so a rebase keeps it and a further edit does not.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
base=$(git merge-base origin/main HEAD)
diff=$(git diff "$base" HEAD -- ui/src 'ui/*.html' ':!*.test.ts' ':!*.test.tsx')
[ -n "$diff" ] || { echo "no change to the UI"; exit 0; }
id=$(git patch-id --stable <<<"$diff" | cut -d' ' -f1)
# No grep -q: it stops at the match, git log then fails on the closed pipe, and pipefail reads that as no pass.
recorded() { git log --format='%(trailers:key=Design-review,valueonly)' "$base..HEAD" | grep -x "pass $id" >/dev/null; }

if [ "${1:-}" = check ]; then
  recorded || { echo "The UI changed and no design review passed this version. Commit, then run .github/design-review.sh <screenshots>"; exit 1; }
  echo "design review: pass $id"
  exit 0
fi
! recorded || { echo "already passed: $id"; exit 0; }
[ -z "$(git status --porcelain --untracked-files=no)" ] || { echo "commit your work first"; exit 2; }

shots= dirs=()
for shot in "$@"; do
  [ -f "$shot" ] || { echo "no such file: $shot"; exit 2; }
  dir=$(cd "$(dirname "$shot")" && pwd -P)
  dirs+=(--add-dir "$dir")
  size=$(file -b "$shot" | grep -oE '[0-9]+ ?x ?[0-9]+' | tail -1 || true)
  shots+="- $dir/$(basename "$shot") (${size:-size unknown})"$'\n'
done

prompt="Read docs/design-language.md, docs/components.md, docs/design-principles.md and docs/behavior-principles.md. On stdin is a change to the web UI: its commit messages, then its diff.
${shots:+Look at each screenshot of the result:
$shots}
List each place where the change breaks a rule of docs/design-language.md, the first rules included, or a principle of docs/design-principles.md or docs/behavior-principles.md, by its label (D or B).
- Only what the added lines cause, or what they show in a screenshot. Nothing that was there before.
- Only a break you can prove from the rule's or principle's own words. Read the code around it before you list it. No taste, no advice, nothing you could not check.
- Rule 10, for every control the change adds or renames that adds a thing: a bare Add, or a word that is not the UI's own name for the thing, is a break. A bare Add passes only where Exceptions lists it, and only for space.
- Rule 74, for every page the change touches: write down each number it shows and what it counts, from the added lines and the screenshots. Two units for the same films and shows, or a count of episodes in a show's row of a list about something else, is a break. Read a sentence the server writes in the Rust code.
- Rule 81, for every label, sentence and message the change adds or edits, in Rust too: a capital in the middle is a break, unless the word is a real name or starts a label the sentence names. Quote the word.
- Rule 77, when the change moves, sizes, wraps, cuts, shows or hides anything: a page it touches with no screenshot 1512 or none 1728 pixels wide (3024 and 3456 at double density) is a break. Name the page and the missing width. In those screenshots, a word broken in two, text cut or wrapped beside free room, and things out of line are breaks too.
- What the document lists under Exceptions is allowed.
One per line: - <first rule N, rule N, D<N> or B<N>>: <file:line>: <what breaks it, and what would not>
When a break is of a rule and of a principle, name both.
If nothing breaks a rule or a principle, answer only PASS."

# --safe-mode leaves out CLAUDE.md, memory, hooks and plugins: the reviewer knows only the rules.
answer=$({ git log --format=%B "$base..HEAD"; echo "$diff"; } | claude -p "$prompt" --model opus --safe-mode --strict-mcp-config \
  --tools Read,Grep,Glob ${dirs[@]+"${dirs[@]}"} --no-session-persistence \
  --system-prompt "You review a UI change against written rules. Answer only in the format asked, no preamble.")
if [ "$(tr -d '[:space:]' <<<"$answer")" != PASS ]; then
  echo "$answer"
  exit 1
fi
git -c trailer.ifexists=replace commit -q --amend --no-edit --trailer "Design-review: pass $id"
echo "design review: pass $id, recorded in the last commit"
