#!/usr/bin/env bash
# Prints a page of site/ as it is published: its address filled in, the code blocks colored,
# and the star count shown if it is given. Usage: site-build.sh <page> [address] [stars]
set -euo pipefail
cd "$(dirname "$0")/.."

awk -v url="${2:-https://bowerbird.sh}" -v stars="${3:-}" '
  function span(class, text) { return "<span class=\"" class "\">" text "</span>" }
  function color(line,  start) {
    if (match(line, /^ *#/)) return substr(line, 1, RLENGTH - 1) span("comment", substr(line, RLENGTH))
    if (match(line, /^ *[a-z_]+:( |$)/)) {
      match(line, /[a-z_]+/)
      start = substr(line, 1, RSTART - 1) span("key", substr(line, RSTART, RLENGTH))
      line = substr(line, RSTART + RLENGTH)
    }
    gsub(/"[^"]*"/, span("string", "&"), line)
    return start line
  }
  /<!-- / && /SITE_URL/ { next }
  { gsub(/SITE_URL/, url) }
  /<!-- / && /COUNT/ { next }
  /aria-label=.*COUNT stars/ { sub(/, COUNT stars/, stars == "" ? "" : ", " stars (stars == 1 ? " star" : " stars")) }
  /class="stars"/ {
    if (stars == "") next
    count = stars < 1000 ? stars : sprintf("%.1fk", stars / 1000)
    sub(/\.0k/, "k", count)
    sub(/COUNT/, count)
  }
  # A browser keeps a stylesheet for 10 minutes: a changed one needs a new address, or a new page shows with the old one.
  /rel="stylesheet"/ {
    match($0, /[a-z-]+\.css/)
    if ((("cksum < site/" substr($0, RSTART, RLENGTH)) | getline sum) != 1) exit 1
    sub(/ .*/, "", sum)
    sub(/\.css/, ".css?v=" sum)
  }
  match($0, /<pre[^>]*><code>/) {
    printf "%s", substr($0, 1, RSTART + RLENGTH - 1)
    $0 = substr($0, RSTART + RLENGTH)
    code = 1
  }
  /<\/code><\/pre>/ { code = 0 }
  { print code ? color($0) : $0 }
' "site/$1"
