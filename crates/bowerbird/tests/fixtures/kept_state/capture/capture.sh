#!/bin/sh
# Writes store.sql, state/, secrets/ and key/ beside this script as 4ae39ba5 writes them. Run
# it from the root of a checkout of 4ae39ba5 (README). Needs curl, jq and sqlite3.
# The fixed /tmp path keeps the Media paths in Config the same on every capture.
set -eu
here=$(cd "$(dirname "$0")/.." && pwd)
[ "$(git rev-parse HEAD)" = 4ae39ba562f2eb79a3a00be1af19d5116ab4096e ] || {
  echo "capture.sh runs only in a checkout of 4ae39ba5" >&2
  exit 1
}
cargo build -p bowerbird
bin=$(pwd)/target/debug/bowerbird
base=/tmp/bowerbird-kept-state
lib=$base/library
url=http://127.0.0.1:7988
rm -rf "$base"
mkdir -p "$base/state" "$base/secrets" "$base/cache" "$base/key" \
  "$lib/movies/The Quiet Orchard (1995)" "$lib/movies/Paper Lanterns (2016)" "$lib/movies/Night Ferry (2003)" \
  "$lib/series/Glass Harbour/Season 01"
: > "$lib/movies/The Quiet Orchard (1995)/The.Quiet.Orchard.1995.1080p.BluRay.x264-GRP.mkv"
: > "$lib/movies/Paper Lanterns (2016)/Paper.Lanterns.2016.2160p.WEB-DL.DDP5.1.HDR.H.265-GRP.mkv"
: > "$lib/movies/Night Ferry (2003)/Night.Ferry.2003.720p.HDTV.x264-GRP.mkv"
: > "$lib/series/Glass Harbour/Season 01/Glass.Harbour.S01E01.1080p.WEB-DL.DDP5.1.H.264-GRP.mkv"
: > "$lib/series/Glass Harbour/Season 01/Glass.Harbour.S01E02.1080p.WEB-DL.DDP5.1.H.264-GRP.mkv"
# No year, so the scan leaves them unmatched.
: > "$lib/movies/clip.mkv"
: > "$lib/movies/trailer.mkv"
: > "$lib/movies/notes.mkv"

BOWERBIRD_SERVE__LISTEN="${url#http://}" "$bin" --state-folder "$base/state" --secrets-folder "$base/secrets" \
  --cache-folder "$base/cache" --key-folder "$base/key" 2> "$base/serve.log" &
pid=$!
trap 'kill $pid 2>/dev/null || true' EXIT
until curl -s -o /dev/null "$url/metrics"; do sleep 0.2; done

session=$(curl -sf "$url/auth/setup" -H 'content-type: application/json' \
  -d '{"email":"kept-state@example.com","password":"kept across builds"}' | jq -r .session)
call() {
  curl -sS --fail-with-body "$url/api/v1/operations/$1" -H "authorization: Bearer $session" \
    -H 'content-type: application/json' -d "$2"
  echo
}
title() { call title_list '{"held":null}' | jq -r --arg name "$1" '.items[] | select(.title.name == $name) | .title.id'; }
schedule() { call schedule_list '{}' | jq -r --arg name "$1" '.schedules[] | select(.name == $name) | .id'; }
media_path() { printf '"%s":{"path":"%s/%s","holds":"%s"}' "$1" "$lib" "$1" "$2"; }
# `standup` is never made: its refused scan is written by capture/library.rs.
call settings_save "{\"config\":[{\"kind\":\"library\",\"id\":\"library\",\"item\":{\"default_media_path\":\"movies\",\"media_paths\":{$(media_path movies film),$(media_path series show),$(media_path standup standup)}}}]}"
call library_scan '{}'
call library_ignore '{"media_path_id":"movies","path":"trailer.mkv"}'
call library_adopt '{"media_path_id":"movies","path":"clip.mkv","kind":"film","name":"Harbour Lights","year":2020}'
salt=$(call want_add '{"kind":"film","name":"Salt Meridian","year":2021}' | jq -r .id)
copper=$(call want_add '{"kind":"film","name":"Copper Fields","year":2019}' | jq -r .id)
call want_set "{\"want_id\":\"$salt\",\"profile_id\":\"1080p\"}"
call want_cancel "{\"want_id\":\"$copper\"}"
orchard=$(title 'The Quiet Orchard')
call tag_add "{\"title_id\":\"$orchard\",\"tag\":\"favourite\"}"
call tag_add "{\"title_id\":\"$orchard\",\"tag\":\"shelved\"}"
call tag_remove "{\"title_id\":\"$orchard\",\"tag\":\"shelved\"}"
call title_set "{\"title_id\":\"$(title 'Glass Harbour')\",\"follow\":true,\"profile_id\":\"1080p\"}"
call title_remove "{\"title_id\":\"$(title 'Night Ferry')\"}"
call user_add '{"email":"second@example.com","display_name":"Second","password":"second user password"}'
call user_add '{"email":"third@example.com","password":"third user password"}'
call user_remove '{"email":"third@example.com"}'
call user_set '{"display_name":"Keeper"}'
call schedule_set "{\"schedule_id\":\"$(schedule library_scan)\",\"when\":{\"every\":7,\"unit\":\"hours\"}}"
# Every url is on this machine, where nothing answers.
call settings_save '{"config":[{"kind":"indexer","id":"one","item":{"script":"tracker_one","url":"http://127.0.0.1:9/","feed":false,"access":{"api_key":"indexer.one.access.api_key"}}}],"secrets":{"indexer.one.access.api_key":"not-a-key"}}'
call settings_save "$(jq -n --rawfile source "$here/capture/example.rhai" '{"config":[{"kind":"indexer_script","id":"example","item":{"name":"Example","url":"http://127.0.0.1:9/","search":["film","show"],"sign_in":["form"],"categories":{"reel":"film","serial":"show"},"source":$source}}]}')"
call settings_save '{"config":[{"kind":"indexer","id":"example","item":{"script":"example","url":"http://127.0.0.1:9/","access":{"username":"indexer.example.access.username","password":"indexer.example.access.password"}}}],"secrets":{"indexer.example.access.username":"not-a-user","indexer.example.access.password":"not-a-password"}}'
call settings_save '{"config":[{"kind":"jellyfin_sink","id":"home","item":{"url":"http://127.0.0.1:9/","api_key":"jellyfin_sink.home.api_key"}},{"kind":"webhook_sink","id":"hook","item":{"url":"http://127.0.0.1:9/hook","secret":"webhook_sink.hook.secret"}}],"secrets":{"jellyfin_sink.home.api_key":"not-a-key","webhook_sink.hook.secret":"not-a-secret"}}'
call settings_save '{"config":[{"kind":"profile","id":"kept-hd","item":{"description":"1080p near 5 GB/h.","levels":[{"resolution":"1080p","min_gb_per_hour":2.5,"max_gb_per_hour":10,"target_gb_per_hour":5}]}}]}'
call settings_save '{"secrets":{"unused.secret":"not-a-secret"}}'
call secret_remove '{"name":"unused.secret"}'
call onboarding_skip '{}'
call schedule_run "{\"schedule_id\":\"$(schedule missing_search)\"}"
call schedule_run "{\"schedule_id\":\"$(schedule feed_poll)\"}"
# Time for the Sinks to fail and the worker to raise `client_unavailable`.
sleep 5
call warning_dismiss "{\"warning_id\":\"$(call warning_list '{}' | jq -r '.items[0].id')\"}"
call settings_save '{"values":{"downloads.give_up_after_minutes":90}}'
until [ "$(call settings_get '{}' 2>/dev/null | jq -r .restarting)" = false ]; do sleep 0.2; done
kill "$pid"
wait "$pid" || true
test ! -e "$base/state/bowerbird.db-wal"

# What no operation writes without a download client or a site that answers: each
# capture/<name>.rs joins its crate as a child of <file>, so it calls that file's own writes.
for spec in library:library:scan_refusal.rs indexers:indexers:sign_in_hold.rs auth:auth:token.rs \
  engine:engine:job.rs; do
  name=${spec%%:*}
  rest=${spec#*:}
  crate=bowerbird-${rest%%:*}
  file=crates/$crate/src/${rest#*:}
  cp "$here/capture/$name.rs" "crates/$crate/src/kept_state_$name.rs"
  cp "$here/capture/areas.rs" "crates/$crate/src/kept_state_areas.rs"
  grep -q "mod kept_state_$name;" "$file" || printf '\n#[cfg(test)]\n#[path = "kept_state_%s.rs"]\nmod kept_state_%s;\n' "$name" "$name" >> "$file"
  KEPT_STATE_DB="$base/state/bowerbird.db" cargo test -p "$crate" --lib "kept_state_$name::" -- --ignored
done
sqlite3 "$base/state/bowerbird.db" 'PRAGMA wal_checkpoint(TRUNCATE);'
rm -f "$base/state/bowerbird.db-wal" "$base/state/bowerbird.db-shm"

rm -rf "$here/state" "$here/secrets" "$here/key"
mkdir -p "$here/state" "$here/secrets" "$here/key"
# Text, not the database file: a re-capture's diff is readable and small.
sqlite3 "$base/state/bowerbird.db" .dump > "$here/store.sql"
cp -R "$base/state/settings.yaml" "$base/state/config" "$here/state/"
# No session signing key: `serve` makes a new one and the user signs in again.
for secret in "$base"/secrets/*.age; do
  [ "${secret##*/}" = session-signing-key.age ] || cp "$secret" "$here/secrets/"
done
cp "$base/key/key.txt" "$here/key/"
