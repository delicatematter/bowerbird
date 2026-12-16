#!/bin/sh
# Starts a proof instance; see README.md.
set -eu
[ $# -eq 2 ] || { echo "usage: local/proof.sh <port> <folder>" >&2; exit 2; }
here=$(cd "$(dirname "$0")" && pwd)
mkdir -p "$2/state" "$2/secrets" "$2/cache" "$2/key"
# Written at every start, so no saved metadata setting outlives a restart.
cp "$here/proof.yaml" "$2/state/settings.yaml"
# A caller's BOWERBIRD_ variable would win over proof.yaml.
for name in $(env | cut -d= -f1 | grep '^BOWERBIRD_' || true); do unset "$name"; done
BOWERBIRD_SERVE__LISTEN="127.0.0.1:$1" nohup "$here/../target/debug/bowerbird" \
  --state-folder "$2/state" --secrets-folder "$2/secrets" --cache-folder "$2/cache" \
  --key-folder "$2/key" > "$2/serve.log" 2>&1 &
echo $!
