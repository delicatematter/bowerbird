#!/bin/sh
# dpkg says `remove` and rpm says 0; an upgrade is `upgrade` or 1. The data, the drop-in and the
# user stay.
set -e
case "$1" in
  remove | 0) [ ! -d /run/systemd/system ] || systemctl disable --now bowerbird.service ;;
esac
