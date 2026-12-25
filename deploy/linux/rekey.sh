#!/usr/bin/env bash
# Makes the yearly subkey that signs the packages. Run it once a year, then merge the
# deploy/linux/bowerbird.asc it writes (docs/release.md, The signing key). Needs gpg, and op and gh
# signed in.
#
# Last year's subkey still signs for most of the new one's first year, and GitHub never gives a
# secret back, so a 1Password document keeps the private subkeys.
#
# Secrets go through pipes alone, and what those programs print is dropped.
set -euo pipefail
cd "$(dirname "$0")"
root=03509942658A152152446CDD6FE828CAF7320FA5
subkeys=bowerbird-package-signing-subkeys
fail() { echo "rekey.sh: $*" >&2; exit 1; }

GNUPGHOME=$(mktemp -d)
export GNUPGHOME
trap 'gpgconf --kill all >/dev/null 2>&1; rm -rf "$GNUPGHOME"' EXIT

read_keys() { op document get "$1" --vault automation 2>/dev/null | gpg --batch --import >/dev/null 2>&1; }
read_keys bowerbird-package-signing-key || fail "1Password did not give the root key"
gpg --list-secret-keys "$root" >/dev/null 2>&1 || fail "the root key in 1Password is not $root"
if read_keys "$subkeys"; then
  store=(edit "$subkeys" -)
else
  # Without last year's subkey, the machines that know only that one could not update.
  [ ! -e bowerbird.asc ] || fail "1Password did not give $subkeys"
  store=(create - --title "$subkeys")
fi

gpg --batch --passphrase '' --quick-add-key "$root" rsa4096 sign 2y >/dev/null 2>&1 || fail "gpg made no subkey"

current=(--armor --export-options export-minimal --export-filter 'drop-subkey=expired -t')
private() { gpg "${current[@]}" --export-secret-subkeys "$root" 2>/dev/null; }
private | op document "${store[@]}" --vault automation --file-name "$subkeys.asc" >/dev/null 2>&1 || fail "1Password did not store the subkeys"
private | gh secret set PACKAGE_SIGNING_KEY --env release --repo delicatematter/bowerbird >/dev/null 2>&1 || fail "GitHub did not store the subkeys"
gpg "${current[@]}" --export "$root" >bowerbird.asc
gpg --show-keys bowerbird.asc
