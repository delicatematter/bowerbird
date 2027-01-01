#!/usr/bin/env bash
# Usage: hardened-restart.sh <image root filesystem> <image config JSON> <Docker seccomp profile>
# Run as a user that is not root and has a subordinate id range. docs/architecture/ci.md
# says what this covers.
set -euo pipefail
root=$1 config=$2 profile=$3

entrypoint=$(jq -ec '.config.Entrypoint' "$config")
user=$(jq -er '.config.User' "$config")
listen=$(jq -r '.config.Env[]? | select(startswith("BOWERBIRD_SERVER__LISTEN=")) | sub(".*=";"")' "$config")
[ -n "$listen" ] || { echo "the image sets no BOWERBIRD_SERVER__LISTEN"; exit 1; }
url="http://127.0.0.1:${listen##*:}"
subuid=$(awk -F: -v u="$(id -un)" '$1 == u {print $2; exit}' /etc/subuid)
subgid=$(awk -F: -v u="$(id -un)" '$1 == u {print $2; exit}' /etc/subgid)
[ -n "$subuid" ] && [ -n "$subgid" ] || { echo "$(id -un) has no subordinate ids"; exit 1; }
work=$(mktemp -d)

# Docker's profile, resolved as dockerd does for this machine with no capabilities.
case $(uname -m) in
  x86_64) arch=amd64 scmp=SCMP_ARCH_X86_64 ;;
  aarch64) arch=arm64 scmp=SCMP_ARCH_AARCH64 ;;
esac
jq --arg arch "$arch" --arg scmp "$scmp" '{
  defaultAction, defaultErrnoRet,
  architectures: [.archMap[] | select(.architecture == $scmp) | .architecture, .subArchitectures[]],
  syscalls: [.syscalls[]
    | select((.includes.arches // [$arch]) | index($arch))
    | select((.excludes.arches // []) | index($arch) | not)
    | select((.includes.caps // []) == [])
    | {names, action} + (if .errnoRet then {errnoRet} else {} end) + (if .args then {args} else {} end)]
}' "$profile" > "$work/seccomp.json"

# runc wants the container's root to be the caller; newuidmap maps the image's user to a
# subordinate id. The pod's /proc has masked entries, so a new procfs is refused: bind it.
mkdir "$work/served" "$work/hidden"
runc spec --rootless --bundle "$work/served"
jq --arg root "$root" --argjson args "$entrypoint" --slurpfile env <(jq '.config.Env // []' "$config") \
  --argjson uid "$(id -u)" --argjson gid "$(id -g)" --argjson subuid "$subuid" --argjson subgid "$subgid" \
  --argjson cuid "${user%%:*}" --argjson cgid "${user##*:}" --slurpfile seccomp "$work/seccomp.json" '
  .root = {path: $root, readonly: true}
  | .process |= (.terminal = false | .args = $args | .env = $env[0] | .cwd = "/"
      | .user = {uid: $cuid, gid: $cgid} | .noNewPrivileges = true
      | .capabilities = {bounding: [], effective: [], permitted: [], inheritable: [], ambient: []})
  | .linux.uidMappings = [{containerID: 0, hostID: $uid, size: 1}, {containerID: $cuid, hostID: $subuid, size: 1}]
  | .linux.gidMappings = [{containerID: 0, hostID: $gid, size: 1}, {containerID: $cgid, hostID: $subgid, size: 1}]
  | .linux.seccomp = $seccomp[0]
  | .mounts |= map(if .destination == "/proc"
      then {destination: "/proc", type: "bind", source: "/proc", options: ["rbind", "nosuid", "noexec", "nodev"]}
      else . end)
  | .mounts += [("/state", "/secrets", "/cache", "/key") | {destination: ., type: "tmpfs", source: "tmpfs",
      options: ["nosuid", "nodev", "mode=0700", "uid=\($cuid)", "gid=\($cgid)"]}]
' "$work/served/config.json" > "$work/config.json"
mv "$work/config.json" "$work/served/config.json"
jq '.linux.maskedPaths += ["/proc"]' "$work/served/config.json" > "$work/hidden/config.json"

runc() { command runc --root "$work/runc" "$@"; }
cleanup() {
  local status=$? name
  for name in served hidden; do
    runc delete --force "$name" 2>/dev/null || true
    if [ "$status" -ne 0 ] && [ -s "$work/$name.log" ]; then echo "--- $name's log"; cat "$work/$name.log"; fi
  done
  rm -rf "$work"
}
trap cleanup EXIT

# start <bundle>: runs it in the background as $name; $pid is its process, $runner runc's.
start() {
  name=$1
  runc run --bundle "$work/$name" "$name" >"$work/$name.log" 2>&1 &
  runner=$!
  for _ in $(seq 40); do
    kill -0 "$runner" 2>/dev/null || { echo "$name exited"; exit 1; }
    pid=$(runc state "$name" 2>/dev/null | jq -r 'select(.status == "running") | .pid') && [ -n "$pid" ] \
      && curl -s -m 1 -o /dev/null "$url/" && return
    sleep 0.5
  done
  echo "$name does not answer 20 s after the start"; exit 1
}
running() { [ "$(runc state "$name" 2>/dev/null | jq -r '"\(.status) \(.pid)"')" = "running $pid" ]; }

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
setup() { post /auth/setup "" '{"email":"test@example.com","password":"first horse"}' | jq -er .session; }
go_active() {
  local saved
  saved=$(post /api/v1/operations/settings_save "$1" '{"values":{"server.mode":"active"}}')
  jq -e '.errors == [] and .restarting == true' <<<"$saved" >/dev/null || { echo "save: $saved"; exit 1; }
}

start served
# Seccomp_filters counts the pod's filter too, if it has one.
filters=$(awk '/^Seccomp_filters:/ {print $2 + 1}' /proc/self/status)
held="$(awk '/^(Uid|CapBnd|NoNewPrivs|Seccomp_filters):/ {printf "%s %s ", $1, $2}' "/proc/$pid/status")"
held+="root: $(awk '$5 == "/" {r = $6} END {sub(/,.*/, "", r); print r}' "/proc/$pid/mountinfo")"
[ "$held" = "Uid: $subuid CapBnd: 0000000000000000 NoNewPrivs: 1 Seccomp_filters: $filters root: ro" ] \
  || { echo "PID $pid runs with $held"; exit 1; }
session=$(setup)
now=$(mode "$session")
[ "$now" = shadow ] || { echo "$now at the first start, not shadow"; exit 1; }
go_active "$session"

# Fails while it runs itself again; the old process may answer once more first.
for _ in $(seq 40); do
  running || { echo "the process exited"; exit 1; }
  now=$(mode "$session" 2>/dev/null) && [ "$now" = active ] && break
  sleep 0.5
done
[ "$now" = active ] || { echo "not active 20 s after the save: $(mode "$session" 2>&1)"; exit 1; }

# The mode is read only at start, so active means a new start. With the container's first
# process still running and no child of it, that start was in place.
running || { echo "the process exited"; exit 1; }
if children=$(ps --ppid "$pid" -o pid=,args=); then
  echo "PID $pid has a child: $children"; exit 1
elif [ $? -ne 1 ]; then
  echo "ps failed"; exit 1
fi
runc delete --force served
wait "$runner" || true
echo "PID $pid ran itself again in place and serves active to the Session from before"

# With /proc hidden it cannot run itself again: the save stands and the process exits non-zero.
start hidden
go_active "$(setup)"
for _ in $(seq 40); do kill -0 "$runner" 2>/dev/null || break; sleep 0.5; done
running && { echo "with /proc hidden, it still runs 20 s after the save"; exit 1; }
if wait "$runner"; then echo "with /proc hidden, the restart exited 0"; exit 1; fi
grep -q 'restarting /proc/self/exe' "$work/hidden.log" \
  || { echo "with /proc hidden, the log does not name the restart"; exit 1; }
echo "with /proc hidden, the restart exits non-zero and names /proc/self/exe"
