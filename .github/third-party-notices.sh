#!/usr/bin/env bash
# Prints the license texts of everything linked into the bowerbird binary: its crates for
# $CARGO_BUILD_TARGET, the UI's packages from ui/node_modules and its fonts, and Rust's standard library.
# Each text once, under the names of the packages that carry it.
set -euo pipefail
cd "$(dirname "$0")/.."
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
tab=$'\t'

# Both lists: name, version, license, repository, folder.
cargo metadata --locked --format-version 1 --filter-platform "$CARGO_BUILD_TARGET" | jq -r '
  (.packages | map({key: .id, value: .}) | from_entries) as $packages
  | (.resolve.nodes | map({key: .id, value: [.deps[] | select(any(.dep_kinds[]; .kind == null)) | .pkg]})
      | from_entries) as $links
  | {seen: {}, next: [$packages[] | select(.name == "bowerbird") | .id]}
  | until(.next == []; .seen += (.next | map({key: ., value: true}) | from_entries)
      | .seen as $seen | .next |= ([.[] | $links[.][]] | unique | map(select($seen[.] | not))))
  | .seen | keys[] | $packages[.] | select(.source != null)
  | [.name, .version, .license // "see its file", .repository // "-", (.manifest_path | rtrimstr("/Cargo.toml"))]
  | @tsv' >"$work/packages"
(cd ui && pnpm licenses list --prod --json) | jq -r '
  .[][] | [.name, (.versions | join(", ")), .license, .homepage // "-", .paths[0]] | @tsv' >>"$work/packages"

mkdir "$work/texts"
# The fonts the UI embeds are in no package.
for file in ui/src/fonts/*-LICENSE.txt; do
  text=$work/texts/$(git hash-object "$file")
  cp "$file" "$text"
  echo "$(basename "$file" -LICENSE.txt) font (OFL-1.1)" >>"$text.names"
done
while IFS=$tab read -r name version license repository folder; do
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

echo "Bowerbird contains the packages below, each under its own license."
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
