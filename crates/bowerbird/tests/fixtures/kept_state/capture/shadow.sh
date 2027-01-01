#!/bin/sh
# Adds a Shadow state to store.sql, written by this checkout's engine (README). Run it from
# the root of the checkout; needs sqlite3. Only the new Titles' rows are kept: opening the
# store also runs this build's first-start work on the older rows, which stay as written.
set -eu
here=$(cd "$(dirname "$0")/.." && pwd)
base=/tmp/bowerbird-kept-state
db=$base/config/bowerbird.db
lib=$base/library
rm -rf "$base"
mkdir -p "$base/config" "$lib/movies/The Quiet Orchard (1995)" "$lib/movies/Paper Lanterns (2016)" \
  "$lib/movies/Night Ferry (2003)"
# The fixture's films where a scan finds them, so it adopts only the new file.
: > "$lib/movies/The Quiet Orchard (1995)/The.Quiet.Orchard.1995.1080p.BluRay.x264-GRP.mkv"
: > "$lib/movies/Paper Lanterns (2016)/Paper.Lanterns.2016.2160p.WEB-DL.DDP5.1.HDR.H.265-GRP.mkv"
: > "$lib/movies/Night Ferry (2003)/Night.Ferry.2003.720p.HDTV.x264-GRP.mkv"
: > "$lib/movies/clip.mkv"
: > "$lib/movies/trailer.mkv"
: > "$lib/movies/notes.mkv"
sqlite3 "$db" < "$here/store.sql"
titles=$(sqlite3 "$db" 'SELECT max(rowid) FROM title')
seq=$(sqlite3 "$db" 'SELECT max(seq) FROM event')

test=crates/bowerbird-engine/tests/kept_state_shadow.rs
cp "$here/capture/shadow.rs" "$test"
trap 'rm -f "$test"' EXIT
KEPT_STATE_DB="$db" cargo test -p bowerbird-engine --test kept_state_shadow -- --ignored

rows=$(sqlite3 "$db" <<SQL
CREATE TEMP TABLE new_title AS SELECT id FROM title WHERE rowid > $titles;
CREATE TEMP TABLE new_job AS SELECT id FROM job WHERE title_id IN new_title;
.mode insert title
SELECT * FROM title WHERE id IN new_title ORDER BY rowid;
.mode insert want
SELECT * FROM want WHERE title_id IN new_title ORDER BY rowid;
.mode insert part
SELECT * FROM part WHERE title_id IN new_title ORDER BY rowid;
.mode insert media_file
SELECT * FROM media_file WHERE part_id IN (SELECT id FROM part WHERE title_id IN new_title);
.mode insert job
SELECT * FROM job WHERE id IN new_job ORDER BY rowid;
.mode insert job_part
SELECT * FROM job_part WHERE job_id IN new_job ORDER BY rowid;
.mode insert step_result
SELECT * FROM step_result WHERE job_id IN new_job ORDER BY rowid;
.mode insert event
SELECT * FROM event WHERE seq > $seq
    AND EXISTS (SELECT 1 FROM new_title WHERE instr(event.payload, new_title.id)) ORDER BY seq;
SQL
)
[ -n "$rows" ] || { echo "the capture wrote no Title" >&2; exit 1; }
{ sed '$d' "$here/store.sql"; printf '%s\n' "$rows"; echo 'COMMIT;'; } > "$base/store.sql"
mv "$base/store.sql" "$here/store.sql"
