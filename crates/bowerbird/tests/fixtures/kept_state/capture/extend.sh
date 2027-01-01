#!/bin/sh
# Adds rows of a kind made after 9e687df6, written by the build that adds it (README):
#   sh extend.sh <bowerbird binary> <kind> <operation> '<input JSON>' [<operation> '<input JSON>' ...]
# <kind> is an Event's name or a new table. Only that kind's new rows are kept: starting a
# build also runs Schedules and may rewrite older rows, which stay as the older build wrote them.
set -eu
bin=$(realpath "$1")
kind=$2
shift 2
here=$(cd "$(dirname "$0")/.." && pwd)
base=/tmp/bowerbird-kept-state
db=$base/state/bowerbird.db
url=http://127.0.0.1:7988
rm -rf "$base"
mkdir -p "$base/cache" "$base/key"
cp -R "$here/state" "$here/secrets" "$base/"
# Today's builds refuse to start on the retired keys in these, and cannot read the Trackers' Secrets.
rm -r "$base/state/settings.yaml" "$base/state/config/indexers"
sqlite3 "$db" < "$here/store.sql"
seq=$(sqlite3 "$db" 'SELECT max(seq) FROM event')

# TMDB with no key refuses before calling, so no real metadata service is asked.
BOWERBIRD_SERVE__LISTEN="${url#http://}" BOWERBIRD_METADATA__FILMS=tmdb BOWERBIRD_METADATA__SHOWS=tmdb \
  "$bin" --state-folder "$base/state" --secrets-folder "$base/secrets" \
  --cache-folder "$base/cache" --key-folder "$base/key" 2> "$base/serve.log" &
pid=$!
trap 'kill $pid 2>/dev/null || true' EXIT
until curl -s -o /dev/null "$url/metrics"; do
  kill -0 "$pid" 2>/dev/null || { tail -n 1 "$base/serve.log" >&2; exit 1; }
  sleep 0.2
done
session=$(curl -sf "$url/auth/sign-in" -H 'content-type: application/json' \
  -d '{"email":"kept-state@example.com","password":"kept across builds"}' | jq -r .session)
while [ $# -gt 0 ]; do
  curl -sS --fail-with-body "$url/api/v1/operations/$1" -H "authorization: Bearer $session" \
    -H 'content-type: application/json' -d "$2"
  echo
  shift 2
done
kill "$pid"
wait "$pid" || true

if grep -q "^CREATE TABLE $kind " "$here/store.sql"; then
  echo "$kind is a table 9e687df6 has: its rows are that build's" >&2
  exit 1
elif [ "$(sqlite3 "$db" "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = '$kind'")" = 1 ]; then
  rows=$(sqlite3 "$db" ".schema $kind" ".mode insert $kind" "SELECT * FROM $kind")
else
  rows=$(sqlite3 "$db" ".mode insert event" "SELECT * FROM event WHERE name = '$kind' AND seq > $seq")
fi
[ -n "$rows" ] || { echo "the calls wrote no $kind" >&2; exit 1; }
{ sed '$d' "$here/store.sql"; printf '%s\n' "$rows"; echo 'COMMIT;'; } > "$base/store.sql"
mv "$base/store.sql" "$here/store.sql"
