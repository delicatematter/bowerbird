#!/usr/bin/env bash
# Prints the CI image's tag: a hash of everything that decides what is in it. The image
# carries it as CI_IMAGE_TAG, so ci.yml can tell when its pinned image is stale.
set -euo pipefail
cd "$(dirname "$0")/../.."
{
  cat .github/ci-image/Dockerfile .github/ci-image/install.sh .github/workflows/ci-image.yml rust-toolchain.toml
  grep '"packageManager"' ui/package.json
} | sha256sum | cut -c1-16
