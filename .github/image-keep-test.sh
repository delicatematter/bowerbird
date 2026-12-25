#!/usr/bin/env bash
# Tests image-keep.jq, the rule for which container images are deleted.
set -euo pipefail
rule="$(cd "$(dirname "$0")" && pwd)/image-keep.jq"
# v <digest> <days old> <tags>
v() { jq -n --arg d "$1" --argjson age "$2" --arg t "$3" '{id: 1, digest: $d, created_at: (1e9 - $age * 86400 | todate), tags: ($t / ",")}'; }
expect() { # expect <case> <digests to delete> <parts> <rule> <keep> <leftover days> <pin> ; versions on stdin
  local got
  got=$(jq -s --argjson parts "$3" '{versions: ., parts: $parts}' \
    | jq -r --arg rule "$4" --argjson keep "$5" --argjson leftover "$6" --argjson now 1000000000 --argjson pins "[\"$7\"]" \
      -f "$rule" | jq -r .digest | xargs)
  [ "$got" = "$2" ] || { echo "FAIL: $1: want '$2', got '$got'"; exit 1; }
}

{ v young 89 v0.5.2; v old 90 v0.5.1; v bare 200 0.4.9; } \
  | expect "a patch release goes at 90 days" "old bare" '{}' releases 90 2 ""
{ v a 300 v0.4.1,latest; v b 200 v0.4.2,main; v c 100 v0.4.3,v0.4; v d 100 v1.2.0,v1; } \
  | expect "an image a moving tag names stays" "" '{}' releases 90 2 ""
{ v a 300 v0.4.1; v a-amd 300 ""; v b 299 v0.4.2,v0.4; v b-amd 299 ""; } \
  | expect "parts stay and go with their image" "a a-amd" '{"a": ["a-amd"], "b": ["b-amd"]}' releases 90 2 ""
{ v left 2 ""; v fresh 1 ""; } \
  | expect "an untagged leftover goes after its days" "left" '{}' releases 90 2 ""
{ v one 1 h1; v two 20 h2; v three 30 h3; v pin 40 h4; v three-arm 30 ""; } \
  | expect "the newest tagged stay, and a pinned one" "three three-arm" '{"three": ["three-arm"]}' newest 2 2 h4
{ v new 1 h1; v pin 40 ""; v pin-arm 40 ""; } \
  | expect "an image pinned by digest stays without its tag" "" '{"pin": ["pin-arm"]}' newest 1 2 pin
