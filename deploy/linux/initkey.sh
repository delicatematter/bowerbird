#!/usr/bin/env bash
# How the root key behind the packages was made. Kept as a record: machines trust that key, so
# never run it again. rekey.sh makes the yearly subkeys.
set -euo pipefail

GNUPGHOME=$(mktemp -d)
export GNUPGHOME
trap 'gpgconf --kill gpg-agent; rm -rf "$GNUPGHOME"' EXIT

gpg --batch --passphrase '' --quick-generate-key 'Bowerbird (https://bowerbird.sh)' rsa4096 cert never
gpg --armor --export-secret-keys |
  op document create - --vault automation --title bowerbird-package-signing-key --file-name bowerbird-root.asc
gpg --list-keys
