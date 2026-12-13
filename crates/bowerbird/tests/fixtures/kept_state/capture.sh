#!/bin/sh
# Captures ./data from a Bowerbird binary: sh capture.sh target/debug/bowerbird
# The fixed /tmp path keeps the Root paths in Config the same on every capture.
set -eu
bin=$(realpath "$1")
here=$(cd "$(dirname "$0")" && pwd)
base=/tmp/bowerbird-kept-state
url=http://127.0.0.1:7988
rm -rf "$base"
mkdir -p "$base/data" "$base/library/standup" "$base/library/movies/Heat (1995)" \
  "$base/library/movies/Arrival (2016)" "$base/library/series/Severance/Season 01"
: > "$base/library/movies/Heat (1995)/Heat.1995.1080p.BluRay.x264-GRP.mkv"
: > "$base/library/movies/Arrival (2016)/Arrival.2016.2160p.WEB-DL.DDP5.1.HDR.H.265-GRP.mkv"
: > "$base/library/series/Severance/Season 01/Severance.S01E01.1080p.WEB-DL.DDP5.1.H.264-GRP.mkv"
: > "$base/library/series/Severance/Season 01/Severance.S01E02.1080p.WEB-DL.DDP5.1.H.264-GRP.mkv"
printf "paths: {data_dir: '%s/data'}\nserve: {listen: '%s'}\n" "$base" "${url#http://}" > "$base/settings.yaml"

BOWERBIRD_KEPT_STATE_API_KEY=not-a-key "$bin" --settings "$base/settings.yaml" 2> "$base/serve.log" &
pid=$!
until curl -s -o /dev/null "$url/metrics"; do sleep 0.2; done

session=$(curl -sf "$url/auth/setup" -H 'content-type: application/json' \
  -d '{"email":"kept-state@example.com","password":"kept across builds"}' | jq -r .session)
call() {
  curl -sS --fail-with-body "$url/api/v1/operations/$1" -H "authorization: Bearer $session" \
    -H 'content-type: application/json' -d "$2"
  echo
}
call root_add "{\"root_id\":\"movies\",\"path\":\"$base/library/movies\",\"holds\":\"film\"}"
call root_add "{\"root_id\":\"series\",\"path\":\"$base/library/series\",\"holds\":\"show\"}"
call root_add "{\"root_id\":\"standup\",\"path\":\"$base/library/standup\",\"holds\":\"standup\"}"
call library_scan '{}'
call want_add '{"kind":"film","name":"Dune","year":2021}'
scan=$(call schedule_list '{}' | jq -r '.schedules[] | select(.name == "library_scan") | .id')
call schedule_set "{\"schedule_id\":\"$scan\",\"when\":{\"every\":7,\"unit\":\"hours\"}}"
# The url keeps every request on this machine; feed off keeps the worker from polling it.
call settings_save '{"config":[{"kind":"indexer","id":"one","item":{"protocol":"script","script":"tracker_one","url":"http://127.0.0.1:9/","feed":false,"access":{"api_key":{"env":"BOWERBIRD_KEPT_STATE_API_KEY"}}}}]}'
call settings_save '{"values":{"downloads.give_up_after_minutes":90}}'
until [ "$(call settings_get '{}' 2>/dev/null | jq -r .restarting)" = false ]; do sleep 0.2; done

kill "$pid"
wait "$pid" || true
test ! -e "$base/data/bowerbird.db-wal"
rm -rf "$here/data"
mkdir -p "$here/data"
cp -R "$base/data/bowerbird.db" "$base/data/settings.saved.yaml" "$base/data/config" "$here/data/"
