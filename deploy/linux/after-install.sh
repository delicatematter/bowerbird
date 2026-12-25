#!/bin/sh
# Runs after an install and after an upgrade, from the deb and the rpm. A first install starts
# nothing: the media folder comes first.
set -e
# dnf keeps its own copy of the public key and never reads the file again, so a renewed key goes there too.
for stored in /var/cache/dnf/bowerbird-*/pubring/*.pub /var/cache/libdnf5/bowerbird-*/pubring/*.pub; do
  [ ! -e "$stored" ] || cp /etc/pki/rpm-gpg/RPM-GPG-KEY-bowerbird "$stored"
done
systemd-sysusers bowerbird.conf
if [ -d /run/systemd/system ]; then
  systemctl daemon-reload
  systemctl try-restart bowerbird.service || true
fi
