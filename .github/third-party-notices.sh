#!/usr/bin/env bash
# Usage: third-party-notices.sh [crate], bowerbird by default
# Prints the license texts of everything linked into the crate's binary: linked-packages.sh's
# list, the UI's fonts for bowerbird, and Rust's standard library.
# Each text once, under the names of the packages that carry it.
set -euo pipefail
cd "$(dirname "$0")/.."
crate=${1:-bowerbird}
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
tab=$'\t'

.github/linked-packages.sh "$crate" >"$work/packages"

mkdir "$work/texts"
# The fonts the UI embeds are in no package.
fonts=()
[ "$crate" != bowerbird ] || fonts=(ui/src/fonts/*-LICENSE.txt)
for file in ${fonts[@]+"${fonts[@]}"}; do
  text=$work/texts/$(git hash-object "$file")
  cp "$file" "$text"
  echo "$(basename "$file" -LICENSE.txt) font (OFL-1.1)" >>"$text.names"
done
while IFS=$tab read -r name version license repository folder _; do
  found=
  # Two levels down for C sources a crate carries, such as aws-lc.
  while IFS= read -r file; do
    found=1
    text=$work/texts/$(git hash-object "$file")
    cp "$file" "$text"
    echo "$name $version ($license)" >>"$text.names"
  done < <(find "$folder" -maxdepth 2 -type f \( -iname 'licen[sc]e*' -o -iname 'copying*' -o -iname 'notice*' -o -iname 'copyright*' \) | sort)
  [ -n "$found" ] || echo "$name $version ($license) $repository" >>"$work/without"
done <"$work/packages"

echo "The $crate binary contains the packages below, each under its own license."
if [ -s "$work/without" ]; then
  printf '\nThese ship no license file; their license is named after each:\n\n'
  sort -u "$work/without"
fi
for names in "$work"/texts/*.names; do
  printf '\n%s\n\n' "$(printf '=%.0s' {1..80})"
  sort -u "$names"
  echo
  cat "${names%.names}"
done
printf '\n%s\n\n' "$(printf '=%.0s' {1..80})"
sed 's/<[^>]*>//g; s/&#60;/</g; s/&#62;/>/g; s/&#34;/"/g; s/&#39;/'\''/g; s/&amp;/\&/g' \
  "$(rustc --print sysroot)/share/doc/rust/COPYRIGHT-library.html" | cat -s
