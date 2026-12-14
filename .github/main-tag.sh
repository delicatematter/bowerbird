#!/usr/bin/env bash
# Usage: main-tag.sh <built commit> <commit :main names, or empty> <main's tip>
# Exits 0 when the build should become :main, 1 when :main stays. Prints why.
# Needs main's full history in the checkout.
#
# :main only moves forward along main. A :main whose commit main no longer has
# (history rewritten) moves to any build on main, or it would never move again.
set -euo pipefail
built=$1 current=$2 tip=$3

on_main() { git merge-base --is-ancestor "$1" "$tip" 2>/dev/null; }

if ! on_main "$built"; then
  echo ":main stays: $built is not on main"; exit 1
fi
if [ -z "$current" ]; then
  echo ":main stays: it names no commit"; exit 1
fi
if [ "$built" = "$current" ]; then
  echo ":main stays: it already names $built"; exit 1
fi
if ! on_main "$current"; then
  echo ":main moves to $built: main no longer has $current"; exit 0
fi
if git merge-base --is-ancestor "$current" "$built"; then
  echo ":main moves to $built from $current"; exit 0
fi
echo ":main stays: $built is older than $current"; exit 1
