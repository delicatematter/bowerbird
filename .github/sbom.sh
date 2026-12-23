#!/usr/bin/env bash
# Usage: sbom.sh <version>
# Prints what is linked into the bowerbird binary as CycloneDX JSON: linked-packages.sh's list and
# Rust's standard library.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd -P)
"$here/linked-packages.sh" | jq -Rn --arg version "$1" --arg rust "$(rustc --version | cut -d' ' -f2)" \
  --arg serial "$(node -p 'crypto.randomUUID()')" '
  [inputs | split("\t") | {type: "library", "bom-ref": .[5], name: .[0], version: .[1], purl: .[5]}
    # An older crate writes MIT/Apache-2.0, which is no license expression.
    + (if .[2] == "see its file" then {} else {licenses: [{expression: (.[2] | gsub(" */ *"; " OR "))}]} end)]
  | {bomFormat: "CycloneDX", specVersion: "1.6", serialNumber: "urn:uuid:\($serial)", version: 1,
     metadata: {component: {type: "application", "bom-ref": "bowerbird", name: "bowerbird", version: $version}},
     components: (. + [{type: "library", "bom-ref": "rust-std", name: "rust-std", version: $rust,
       purl: "pkg:generic/rust@\($rust)"}])}'
