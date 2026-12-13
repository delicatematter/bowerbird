#!/bin/sh
# Writes bowerbird.db beside this script through bfe6efea's own write paths. Run it from
# the root of a checkout of bfe6efea (README).
set -eu

here=$(cd "$(dirname "$0")" && pwd)
out="$here/bowerbird.db"
[ "$(git rev-parse HEAD)" = "bfe6efea1630923ac86ef210f284a452c00d9470" ] || {
    echo "capture.sh runs only in a checkout of bfe6efea" >&2
    exit 1
}
rm -f "$out" "$out-wal" "$out-shm"

# capture/<name>.rs joins its crate as a child of <file>, so it sees that file's private
# write; the order is one the foreign keys allow.
for spec in \
    store:store:lib.rs \
    auth_user:auth:user.rs \
    auth_token:auth:token.rs \
    schedules:schedules:schedules.rs \
    events:events:sink_runner.rs \
    indexers:indexers:lib.rs \
    library_media_file:library:media_file.rs \
    library_unmatched:library:library_scan.rs \
    metadata:metadata:lib.rs \
    engine:engine:job.rs \
    onboarding:onboarding:lib.rs; do
    name=${spec%%:*}
    rest=${spec#*:}
    crate=bowerbird-${rest%%:*}
    file=crates/$crate/src/${rest#*:}
    cp "$here/capture/$name.rs" "crates/$crate/src/kept_state_all_$name.rs"
    printf '\n#[cfg(test)]\n#[path = "kept_state_all_%s.rs"]\nmod kept_state_all_%s;\n' "$name" "$name" >>"$file"
    KEPT_STATE_ALL="$out" cargo test -p "$crate" --lib "kept_state_all_$name::" -- --ignored
done
sqlite3 "$out" 'PRAGMA wal_checkpoint(TRUNCATE); VACUUM;'
rm -f "$out-wal" "$out-shm"
