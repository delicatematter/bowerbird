#!/usr/bin/env bash
# Usage: sign-packages.sh <tag> <folder with the packages>
# Signs the rpm files, then writes beside them what apt and dnf read to find them (docs/release.md, Packages):
#   InRelease, Packages    apt reads them at releases/latest/download/, and they name the deb files at releases/download/<tag>/
#   rpm-repodata.tar.gz    pages.yml serves it, and it names the rpm files at releases/download/<tag>/
#   bowerbird.asc          the public key
set -euo pipefail
tag=$1
public=$(cd "$(dirname "$0")/.." && pwd)/deploy/linux/bowerbird.asc
cd "$2"
# Out of the environment, so that no program below gets it there.
key=$PACKAGE_SIGNING_KEY
unset PACKAGE_SIGNING_KEY

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
export GNUPGHOME=$work/gnupg
mkdir -m 700 "$GNUPGHOME"
gpg --batch --quiet --import <<<"$key"
gpg --batch --quiet --import "$public"

# The oldest subkey in bowerbird.asc with 30 days left: a machine gets a new subkey with a package
# update, so that update must still be signed with the one before.
private=$(gpg --batch --list-secret-keys --with-colons | awk -F: '$1 == "ssb" && $15 == "+" {ours = 1; next} $1 == "fpr" && ours {print $10} {ours = 0}')
signer=$(gpg --batch --show-keys --with-colons "$public" |
  awk -F: -v now="$(date +%s)" '$1 == "sub" {expires = $7} $1 == "fpr" && expires > now {print (expires < now + 30 * 86400), expires, $10}' |
  { grep -F "$private" || true; } | sort -k1,1n -k2,2n |
  awk '$1 == 0 {print $3; found = 1; exit} {last = $3} END {if (!found) print last}')
[ -n "$signer" ] || { echo "::error::No subkey in deploy/linux/bowerbird.asc can sign: run deploy/linux/rekey.sh and merge what it writes"; exit 1; }
echo "Signing with the subkey $signer"

# Ubuntu's rpm looks for gpg2.
rpmsign --define "__gpg $(command -v gpg)" --define "_gpg_name $signer!" --addsign -- *.rpm
rpmkeys --define "_dbpath $work/rpmdb" --import "$public"
rpmkeys --define "_dbpath $work/rpmdb" --checksig -- *.rpm

for file in *.deb; do
  dpkg-deb --field "$file"
  printf 'Filename: download/%s/%s\nSize: %s\nSHA256: %s\n\n' "$tag" "$file" "$(stat -c %s "$file")" "$(sha256sum "$file" | cut -d' ' -f1)"
done >Packages
{
  printf 'Origin: Bowerbird\nLabel: Bowerbird\nSuite: latest/download/\nArchitectures: amd64 arm64\nDate: %s\nSHA256:\n' "$(LC_ALL=C date -u '+%a, %d %b %Y %H:%M:%S UTC')"
  printf ' %s %s Packages\n' "$(sha256sum Packages | cut -d' ' -f1)" "$(stat -c %s Packages)"
} >"$work/Release"
gpg --batch --local-user "$signer!" --clearsign --output InRelease "$work/Release"
gpg --batch --quiet --verify InRelease

mkdir "$work/rpm"
cp -- *.rpm "$work/rpm/"
createrepo_c --quiet \
  --baseurl "https://github.com/delicatematter/bowerbird/releases/download/$tag/" "$work/rpm"
list=$work/rpm/repodata/repomd.xml
gpg --batch --local-user "$signer!" --armor --detach-sign "$list"
gpg --batch --quiet --verify "$list.asc" "$list"
tar --owner=0 --group=0 --numeric-owner -czf rpm-repodata.tar.gz -C "$work/rpm" repodata

cp "$public" bowerbird.asc
