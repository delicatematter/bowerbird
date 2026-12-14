#!/bin/bash
# Runs before qBittorrent starts, every start. The Web UI skips sign-in for Bowerbird's
# address alone, so no password exists; every other address, the host's included, must
# sign in.
set -euo pipefail
# lsio's init writes qBittorrent.conf before custom-cont-init.d runs; were that to change,
# this still works but qBittorrent starts from a nearly empty config.
conf=/config/qBittorrent/qBittorrent.conf
grep -q '^\[WebUI\]$' "$conf" || printf '\n[WebUI]\n' >>"$conf"
awk -v bowerbird="$BOWERBIRD_ADDRESS" '
  /^(AuthSubnetWhitelist|AuthSubnetWhitelistEnabled|LocalHostAuth|HostHeaderValidation)=/ { next }
  { print }
  $0 == "[WebUI]" {
    print "AuthSubnetWhitelist=" bowerbird "/32"
    print "AuthSubnetWhitelistEnabled=true"
    print "LocalHostAuth=true"
    # The host reaches the Web UI on QBITTORRENT_PORT, and qBittorrent refuses a Host header
    # naming a port other than its own.
    print "HostHeaderValidation=false"
  }
' "$conf" >"$conf.new"
mv "$conf.new" "$conf"
chown abc:abc "$conf"
