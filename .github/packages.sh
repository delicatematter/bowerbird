#!/usr/bin/env bash
# Usage: packages.sh <version> <amd64|arm64> <folder with the binary and its notices> <output folder>
# Builds the archive, and the deb and the rpm (deploy/linux/nfpm.yaml). No version is in a file's name:
# releases/latest/download/<name> is then always the newest.
set -euo pipefail
version=$1 arch=$2
built=$(cd "$3" && pwd)
output=$(cd "$4" && pwd)
cd "$(dirname "$0")/.."
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
# The archive's steps put the binary where no package does.
sed 's#^ExecStart=/usr/bin/#ExecStart=/usr/local/bin/#' deploy/linux/bowerbird.service >"$work/bowerbird.service"
tar --owner=0 --group=0 --numeric-owner -czf "$output/bowerbird-linux-$arch.tgz" \
  -C "$built" bowerbird THIRD-PARTY-NOTICES -C "$work" bowerbird.service

# The public key, where the README's apt and dnf steps put it: an update brings the renewed one.
mkdir "$work/deb" "$work/rpm"
install -D -m 644 deploy/linux/bowerbird.asc "$work/deb/usr/share/keyrings/bowerbird.asc"
install -D -m 644 deploy/linux/bowerbird.asc "$work/rpm/etc/pki/rpm-gpg/RPM-GPG-KEY-bowerbird"
for format in deb rpm; do
  VERSION=$version ARCH=$arch BUILT=$built PUBLIC_KEY=$work/$format \
    nfpm package --config deploy/linux/nfpm.yaml --packager "$format" --target "$output/bowerbird-linux-$arch.$format"
done
