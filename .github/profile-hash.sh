#!/usr/bin/env bash
# Prints hash=<the root Cargo.toml's build profiles>, for a cache key. rust-cache's own key leaves
# them out: a changed profile would restore an exact hit, never save, and rebuild on every run.
set -euo pipefail
printf 'hash=%s\n' "$(sed -n '/^\[profile/,$p' "$(dirname "$0")/../Cargo.toml" | sha256sum | cut -c1-12)"
