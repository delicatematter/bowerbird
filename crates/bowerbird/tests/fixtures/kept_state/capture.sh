#!/bin/sh
# Captures ./store.sql, ./state, ./secrets and ./key from a Bowerbird binary: sh capture.sh target/debug/bowerbird
# The fixed /tmp path keeps the Media paths in Config the same on every capture.
set -eu
bin=$(realpath "$1")
here=$(cd "$(dirname "$0")" && pwd)
base=/tmp/bowerbird-kept-state
url=http://127.0.0.1:7988
rm -rf "$base"
mkdir -p "$base/state" "$base/secrets" "$base/cache" "$base/key" "$base/library/standup" "$base/library/movies/Heat (1995)" \
  "$base/library/movies/Arrival (2016)" "$base/library/series/Severance/Season 01"
: > "$base/library/movies/Heat (1995)/Heat.1995.1080p.BluRay.x264-GRP.mkv"
: > "$base/library/movies/Arrival (2016)/Arrival.2016.2160p.WEB-DL.DDP5.1.HDR.H.265-GRP.mkv"
: > "$base/library/series/Severance/Season 01/Severance.S01E01.1080p.WEB-DL.DDP5.1.H.264-GRP.mkv"
: > "$base/library/series/Severance/Season 01/Severance.S01E02.1080p.WEB-DL.DDP5.1.H.264-GRP.mkv"

BOWERBIRD_SERVE__LISTEN="${url#http://}" "$bin" --state-folder "$base/state" --secrets-folder "$base/secrets" --cache-folder "$base/cache" \
  --key-folder "$base/key" 2> "$base/serve.log" &
pid=$!
until curl -s -o /dev/null "$url/metrics"; do sleep 0.2; done

session=$(curl -sf "$url/auth/setup" -H 'content-type: application/json' \
  -d '{"email":"kept-state@example.com","password":"kept across builds"}' | jq -r .session)
call() {
  curl -sS --fail-with-body "$url/api/v1/operations/$1" -H "authorization: Bearer $session" \
    -H 'content-type: application/json' -d "$2"
  echo
}
media_path() { printf '{"id":"%s","path":"%s/library/%s","placement":%s}' "$1" "$base" "$1" "$2"; }
standup='[{"kind":"film","tags":["standup"]},{"kind":"show","tags":["standup"]}]'
call settings_save "{\"config\":[{\"kind\":\"library\",\"id\":\"library\",\"item\":{\"media_paths\":[$(media_path standup "$standup"),$(media_path series '[{"kind":"show"}]'),$(media_path movies '[{"kind":"film"}]')]}}]}"
call library_scan '{}'
call want_add '{"kind":"film","name":"Dune","year":2021}'
scan=$(call schedule_list '{}' | jq -r '.schedules[] | select(.name == "library_scan") | .id')
call schedule_set "{\"schedule_id\":\"$scan\",\"when\":{\"every\":7,\"unit\":\"hours\"}}"
# The url keeps every request on this machine; feed off keeps the worker from polling it.
call settings_save '{"config":[{"kind":"indexer","id":"one","item":{"script":"tracker_one","url":"http://127.0.0.1:9/","feed":false,"access":{"api_key":"indexer.one.access.api_key"}}}],"secrets":{"indexer.one.access.api_key":"not-a-key"}}'
call settings_save '{"values":{"downloads.give_up_after_minutes":90}}'
until [ "$(call settings_get '{}' 2>/dev/null | jq -r .restarting)" = false ]; do sleep 0.2; done

kill "$pid"
wait "$pid" || true
test ! -e "$base/state/bowerbird.db-wal"
rm -rf "$here/state" "$here/secrets" "$here/key"
mkdir -p "$here/state" "$here/secrets" "$here/key"
# Text, not the database file: a re-capture's diff is readable and small.
sqlite3 "$base/state/bowerbird.db" .dump > "$here/store.sql"
cp -R "$base/state/settings.yaml" "$base/state/config" "$here/state/"
cp "$base/secrets/indexer.one.access.api_key.age" "$here/secrets/"
cp "$base/key/key.txt" "$here/key/"
