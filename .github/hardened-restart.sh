#!/usr/bin/env bash
# Usage: hardened-restart.sh <image root filesystem> <image config JSON>
# Run as a user that is not root. docs/architecture/ci.md says what this covers.
set -euo pipefail
root=$1 config=$2

entrypoint=$(jq -er '.config.Entrypoint[0]' "$config")
mapfile -t env < <(jq -r '.config.Env[]?' "$config")
listen=$(printf '%s\n' "${env[@]}" | sed -n 's/^BOWERBIRD_SERVE__LISTEN=//p')
[ -n "$listen" ] || { echo "the image sets no BOWERBIRD_SERVE__LISTEN"; exit 1; }
url="http://127.0.0.1:${listen##*:}"
log=$(mktemp)

chmod a-w "$root" "$root$entrypoint"
if touch "$root/probe" 2>/dev/null; then
  echo "this user can write the image's root"; exit 1
fi

env -i "${env[@]}" "$(command -v setpriv)" --no-new-privs --inh-caps=-all -- "$root$entrypoint" \
  --state-folder "$root/state" --secrets-folder "$root/secrets" \
  --cache-folder "$root/cache" --key-folder "$root/key" 2>"$log" &
pid=$! # setpriv execs, so this is Bowerbird's PID
trap 'kill "$pid" 2>/dev/null || true; echo "--- its log"; cat "$log"' EXIT

running() { [ -d "/proc/$pid" ] && [ "$(awk '{print $3}' "/proc/$pid/stat")" != Z ]; }

# post <path> <session or empty> <JSON body>: prints the answer; on a non-2xx, says which.
post() {
  local out status
  out=$(curl -sS -m 5 -w '\n%{http_code}' -H 'content-type: application/json' \
    ${2:+-H "authorization: Bearer $2"} -d "$3" "$url$1") || return 1
  status=${out##*$'\n'} out=${out%$'\n'*}
  [[ $status == 2* ]] || { echo "$1: HTTP $status: $out" >&2; return 1; }
  printf '%s\n' "$out"
}

mode() { post /api/v1/operations/system_info "$1" '{}' | jq -er .mode; }

for _ in $(seq 40); do
  running || { echo "the process exited"; exit 1; }
  curl -s -m 1 -o /dev/null "$url/" && break
  sleep 0.5
done
session=$(post /auth/setup "" '{"email":"test@example.com","password":"first horse"}' | jq -er .session)
now=$(mode "$session")
[ "$now" = active ] || { echo "$now at the first start"; exit 1; }

saved=$(post /api/v1/operations/settings_save "$session" '{"values":{"serve.mode":"shadow"}}')
jq -e '.errors == [] and .restarting == true' <<<"$saved" >/dev/null || { echo "save: $saved"; exit 1; }

# Fails while it runs itself again; the old process may answer once more first.
for _ in $(seq 40); do
  running || { echo "the process exited"; exit 1; }
  now=$(mode "$session" 2>/dev/null) && [ "$now" = shadow ] && break
  sleep 0.5
done
[ "$now" = shadow ] || { echo "not shadow 20 s after the save: $(mode "$session" 2>&1)"; exit 1; }

# The mode is read only at start, so shadow means a new start. With the first PID still
# running and no child of it, that start was in place. Bowerbird makes itself not dumpable,
# so its /proc/<pid>/fd cannot show who holds the socket.
running || { echo "the process exited"; exit 1; }
if children=$(ps --ppid "$pid" -o pid=,args=); then
  echo "PID $pid has a child: $children"; exit 1
elif [ $? -ne 1 ]; then
  echo "ps failed"; exit 1
fi

trap 'kill "$pid" 2>/dev/null || true' EXIT
echo "PID $pid ran itself again in place and serves shadow to the Session from before"
