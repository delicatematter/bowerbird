PRAGMA foreign_keys=OFF;
BEGIN TRANSACTION;
CREATE TABLE title (
    id TEXT PRIMARY KEY,
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;
INSERT INTO title VALUES('title_0VdgcWOb7XVqO5qJg','{"id":"title_0VdgcWOb7XVqO5qJg","kind":"show","name":"Severance","year":null,"ids":{"tmdb_id":null,"imdb_id":null,"tvdb_id":null},"poster":null,"aliases":[],"show_type":null,"profile_id":null,"never_upgrade":false,"picked_root_id":null,"follow":false,"removed_at":null,"needs_pick":false,"metadata_at":null,"tags":{"show":"classifier"}}');
INSERT INTO title VALUES('title_0VdgcWOkNqfNFYCjs','{"id":"title_0VdgcWOkNqfNFYCjs","kind":"film","name":"Arrival","year":2016,"ids":{"tmdb_id":null,"imdb_id":null,"tvdb_id":null},"poster":null,"aliases":[],"show_type":null,"profile_id":null,"never_upgrade":false,"picked_root_id":null,"follow":false,"removed_at":null,"needs_pick":false,"metadata_at":null,"tags":{"2010s":"classifier","film":"classifier"}}');
INSERT INTO title VALUES('title_0VdgcWOkNqfNFYCjv','{"id":"title_0VdgcWOkNqfNFYCjv","kind":"film","name":"Heat","year":1995,"ids":{"tmdb_id":null,"imdb_id":null,"tvdb_id":null},"poster":null,"aliases":[],"show_type":null,"profile_id":null,"never_upgrade":false,"picked_root_id":null,"follow":false,"removed_at":null,"needs_pick":false,"metadata_at":null,"tags":{"1990s":"classifier","film":"classifier"}}');
INSERT INTO title VALUES('title_0VdgcWOv5hd0DkynC','{"id":"title_0VdgcWOv5hd0DkynC","kind":"film","name":"Dune","year":2021,"ids":{"tmdb_id":null,"imdb_id":null,"tvdb_id":null},"poster":null,"aliases":[],"show_type":null,"profile_id":"4k-preferred","never_upgrade":false,"picked_root_id":null,"follow":false,"removed_at":null,"needs_pick":false,"metadata_at":null,"tags":{"2020s":"classifier","film":"classifier"}}');
CREATE TABLE part (
    id TEXT PRIMARY KEY,
    title_id TEXT NOT NULL REFERENCES title (id),
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;
INSERT INTO part VALUES('part_0VdgcWOb7XVqO5qJh','title_0VdgcWOb7XVqO5qJg','{"id":"part_0VdgcWOb7XVqO5qJh","title_id":"title_0VdgcWOb7XVqO5qJg","state":"available","season":1,"number":1,"name":null,"release_dates":{"cinema":null,"digital":null,"physical":null,"air":null},"absolute":null,"searched_at":null,"running_minutes":null,"download":null,"unlisted_kept":false}');
INSERT INTO part VALUES('part_0VdgcWOb7XVqO5qJj','title_0VdgcWOb7XVqO5qJg','{"id":"part_0VdgcWOb7XVqO5qJj","title_id":"title_0VdgcWOb7XVqO5qJg","state":"available","season":1,"number":2,"name":null,"release_dates":{"cinema":null,"digital":null,"physical":null,"air":null},"absolute":null,"searched_at":null,"running_minutes":null,"download":null,"unlisted_kept":false}');
INSERT INTO part VALUES('part_0VdgcWOkNqfNFYCjt','title_0VdgcWOkNqfNFYCjs','{"id":"part_0VdgcWOkNqfNFYCjt","title_id":"title_0VdgcWOkNqfNFYCjs","state":"available","season":null,"number":null,"name":null,"release_dates":{"cinema":null,"digital":null,"physical":null,"air":null},"absolute":null,"searched_at":null,"running_minutes":null,"download":null,"unlisted_kept":false}');
INSERT INTO part VALUES('part_0VdgcWOkNqfNFYCjw','title_0VdgcWOkNqfNFYCjv','{"id":"part_0VdgcWOkNqfNFYCjw","title_id":"title_0VdgcWOkNqfNFYCjv","state":"available","season":null,"number":null,"name":null,"release_dates":{"cinema":null,"digital":null,"physical":null,"air":null},"absolute":null,"searched_at":null,"running_minutes":null,"download":null,"unlisted_kept":false}');
CREATE TABLE want (
    id TEXT PRIMARY KEY,
    title_id TEXT NOT NULL UNIQUE REFERENCES title (id),
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;
INSERT INTO want VALUES('want_0VdgcWOv5hd0DkynD','title_0VdgcWOv5hd0DkynC','{"id":"want_0VdgcWOv5hd0DkynD","title_id":"title_0VdgcWOv5hd0DkynC","selection":"all","specials":false,"matched_at":null,"kept_at":null,"added_at":"2026-12-13T12:51:10Z"}');
CREATE TABLE warning (
    id TEXT PRIMARY KEY,
    title_id TEXT REFERENCES title (id),
    want_id TEXT REFERENCES want (id) ON DELETE CASCADE,
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;
INSERT INTO warning VALUES('warning_0VdgcWGw1J3i8p729',NULL,NULL,'{"id":"warning_0VdgcWGw1J3i8p729","kind":"client_unavailable","title_id":null,"root_id":null,"metadata_source":null,"indexer_id":null,"want_id":null,"part_ids":[],"paths":[],"reason":"no download client configured","message":"download client: no download client configured","raised_at":"2026-12-13T12:51:10Z","dismissed":null}');
CREATE TABLE event (
    id TEXT PRIMARY KEY,
    seq INTEGER NOT NULL UNIQUE,
    happened_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now')),
    name TEXT NOT NULL,
    payload TEXT NOT NULL
) STRICT;
INSERT INTO event VALUES('event_0VdgcWGw1J3i8p72A',1,'2026-12-13T12:51:10Z','warning_raised','{"name":"warning_raised","warning":{"id":"warning_0VdgcWGw1J3i8p729","kind":"client_unavailable","want_id":null,"parts":[],"paths":[],"reason":"no download client configured","message":"download client: no download client configured","answers":[],"raised_at":"2026-12-13T12:51:10Z"}}');
INSERT INTO event VALUES('event_0VdgcWMo9Vl3XLEzV',2,'2026-12-13T12:51:10Z','config_applied','{"name":"config_applied","by":"user_0VdgcWMdS1U4hYoCE","changes":[{"kind":"library","id":"library","action":"create","item":{"default_root":"movies","roots":{"movies":{"holds":"film","path":"/tmp/bowerbird-kept-state/library/movies"}}}}]}');
INSERT INTO event VALUES('event_0VdgcWNHEImDeuRnM',3,'2026-12-13T12:51:10Z','config_applied','{"name":"config_applied","by":"user_0VdgcWMdS1U4hYoCE","changes":[{"kind":"library","id":"library","action":"update","item":{"default_root":"movies","roots":{"movies":{"holds":"film","path":"/tmp/bowerbird-kept-state/library/movies"},"series":{"holds":"show","path":"/tmp/bowerbird-kept-state/library/series"}}}}]}');
INSERT INTO event VALUES('event_0VdgcWNeKWQjp0L8G',4,'2026-12-13T12:51:10Z','config_applied','{"name":"config_applied","by":"user_0VdgcWMdS1U4hYoCE","changes":[{"kind":"library","id":"library","action":"update","item":{"default_root":"movies","roots":{"movies":{"holds":"film","path":"/tmp/bowerbird-kept-state/library/movies"},"series":{"holds":"show","path":"/tmp/bowerbird-kept-state/library/series"},"standup":{"holds":"standup","path":"/tmp/bowerbird-kept-state/library/standup"}}}}]}');
INSERT INTO event VALUES('event_0VdgcWO1CkEmloZ5I',5,'2026-12-13T12:51:10Z','library_scanned','{"name":"library_scanned","root_id":"standup","titles":0,"adopted":0,"known":0,"unmatched":0,"gone":0,"profiled":0}');
INSERT INTO event VALUES('event_0VdgcWOc9oV5jQZgj',6,'2026-12-13T12:51:10Z','library_scanned','{"name":"library_scanned","root_id":"series","titles":1,"adopted":2,"known":0,"unmatched":0,"gone":0,"profiled":0}');
INSERT INTO event VALUES('event_0VdgcWOkNqfNFYCjy',7,'2026-12-13T12:51:10Z','library_scanned','{"name":"library_scanned","root_id":"movies","titles":2,"adopted":2,"known":0,"unmatched":0,"gone":0,"profiled":0}');
INSERT INTO event VALUES('event_0VdgcWOv5hd0DkynE',8,'2026-12-13T12:51:10Z','want_added','{"name":"want_added","by":"user_0VdgcWMdS1U4hYoCE","want":{"id":"want_0VdgcWOv5hd0DkynD","title":{"id":"title_0VdgcWOv5hd0DkynC","kind":"film","name":"Dune","year":2021,"ids":{"tmdb_id":null,"imdb_id":null,"tvdb_id":null},"profile_id":"4k-preferred","never_upgrade":false,"follow":false,"removed":false,"needs_pick":false,"tags":["2020s","film"]},"scope":{"selection":"all","future":false},"matched":false,"progress":{"parts":0,"available":0,"missing":0,"searching":0,"choosing":0,"downloading":0,"queued":0,"processing":0,"unreleased":0,"needs_help":0},"state":"not_matched","added_at":"2026-12-13T12:51:10Z"}}');
INSERT INTO event VALUES('event_0VdgcWPBTMfhRQGJS',9,'2026-12-13T12:51:10Z','schedule_changed','{"name":"schedule_changed","schedule_id":"schedule_0VdgcWGv5wwaRRyjl","schedule":"library_scan","by":"user_0VdgcWMdS1U4hYoCE","on":true,"when":{"every":7,"unit":"hours"},"next_run_at":"2026-12-13T19:51:10Z"}');
INSERT INTO event VALUES('event_0VdgcWPR5dwB6pBfN',10,'2026-12-13T12:51:10Z','secret_saved','{"name":"secret_saved","by":"user_0VdgcWMdS1U4hYoCE","secret":"indexer.one.access.api_key"}');
INSERT INTO event VALUES('event_0VdgcWPR5dwB6pBfO',11,'2026-12-13T12:51:10Z','config_applied','{"name":"config_applied","by":"user_0VdgcWMdS1U4hYoCE","changes":[{"kind":"indexer","id":"one","action":"create","item":{"access":{"api_key":"indexer.one.access.api_key"},"feed":false,"script":"tracker_one","url":"http://127.0.0.1:9/"}}]}');
INSERT INTO event VALUES('event_0VdgcWPl3qLPdm7ep',12,'2026-12-13T12:51:10Z','settings_saved','{"name":"settings_saved","by":"user_0VdgcWMdS1U4hYoCE","keys":["downloads.give_up_after_minutes"]}');
CREATE TABLE sink_cursor (
    -- The Sink's Config kind and id, e.g. `jellyfin_sink` and `home`.
    kind TEXT NOT NULL,
    id TEXT NOT NULL,
    body TEXT NOT NULL CHECK (json_valid(body)),
    PRIMARY KEY (kind, id)
) STRICT;
CREATE TABLE user (
    id TEXT PRIMARY KEY,
    email TEXT NOT NULL UNIQUE,
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;
INSERT INTO user VALUES('user_0VdgcWMdS1U4hYoCE','kept-state@example.com','{"id":"user_0VdgcWMdS1U4hYoCE","email":"kept-state@example.com","display_name":"kept-state","password_hash":"$argon2id$v=19$m=19456,t=2,p=1$ovon/g08KCxB6Z4AFuTNcg$VtirxRAPaZesKhx/aP1Chf6jIzcmKCrk+6iBUKZP3YI","new_want_profile_id":null,"added_at":"2026-12-13T12:51:10Z"}');
CREATE TABLE credential (
    id TEXT PRIMARY KEY,
    user_id TEXT NOT NULL REFERENCES user (id) ON DELETE CASCADE,
    kind TEXT NOT NULL CHECK (kind IN ('session', 'token')),
    name TEXT CHECK ((kind = 'token') = (name IS NOT NULL)),
    added_at INTEGER NOT NULL,
    expires_at INTEGER NOT NULL,
    revoked INTEGER NOT NULL DEFAULT 0 CHECK (revoked IN (0, 1))
) STRICT;
INSERT INTO credential VALUES('session_0VdgcWMdS1U4hYoCF','user_0VdgcWMdS1U4hYoCE','session',NULL,1797166270,1799758270,0);
CREATE TABLE job (
    id TEXT PRIMARY KEY,
    title_id TEXT NOT NULL REFERENCES title (id),
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;
CREATE TABLE job_part (
    job_id TEXT NOT NULL REFERENCES job (id),
    part_id TEXT NOT NULL REFERENCES part (id),
    PRIMARY KEY (job_id, part_id)
) STRICT;
CREATE TABLE step_result (
    id TEXT PRIMARY KEY,
    job_id TEXT NOT NULL REFERENCES job (id),
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;
CREATE TABLE match_attempt (
    title_id TEXT PRIMARY KEY,
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;
INSERT INTO match_attempt VALUES('title_0VdgcWOb7XVqO5qJg','{"title_id":"title_0VdgcWOb7XVqO5qJg","attempts":1,"reason":"unavailable: no TMDB API key is set","candidates":[],"not_found":false,"attempted_at":"2026-12-13T12:51:10Z","refused_until":null}');
INSERT INTO match_attempt VALUES('title_0VdgcWOkNqfNFYCjs','{"title_id":"title_0VdgcWOkNqfNFYCjs","attempts":1,"reason":"unavailable: no TMDB API key is set","candidates":[],"not_found":false,"attempted_at":"2026-12-13T12:51:10Z","refused_until":null}');
INSERT INTO match_attempt VALUES('title_0VdgcWOv5hd0DkynC','{"title_id":"title_0VdgcWOv5hd0DkynC","attempts":1,"reason":"unavailable: no TMDB API key is set","candidates":[],"not_found":false,"attempted_at":"2026-12-13T12:51:10Z","refused_until":null}');
INSERT INTO match_attempt VALUES('title_0VdgcWOkNqfNFYCjv','{"title_id":"title_0VdgcWOkNqfNFYCjv","attempts":1,"reason":"unavailable: no TMDB API key is set","candidates":[],"not_found":false,"attempted_at":"2026-12-13T12:51:10Z","refused_until":null}');
CREATE TABLE refusal (
    id TEXT PRIMARY KEY,
    part_id TEXT NOT NULL REFERENCES part (id),
    job_id TEXT NOT NULL REFERENCES job (id),
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;
CREATE TABLE feed (
    indexer_id TEXT PRIMARY KEY,
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;
CREATE TABLE release_seen (
    release_id TEXT PRIMARY KEY,
    seen_at TEXT NOT NULL
) STRICT;
CREATE TABLE collected_release (
    part_id TEXT NOT NULL REFERENCES part (id),
    release_id TEXT NOT NULL,
    body TEXT NOT NULL CHECK (json_valid(body)),
    PRIMARY KEY (part_id, release_id)
) STRICT;
CREATE TABLE placing (
    -- Bytes: a path need not be UTF-8.
    path BLOB PRIMARY KEY,
    -- The id in the placing file's name: a Job's, or a fresh one for `place_file`, which has
    -- no Job; hence no foreign key.
    job_id TEXT NOT NULL
) STRICT;
CREATE TABLE media_file (
    id TEXT PRIMARY KEY,
    part_id TEXT NOT NULL REFERENCES part (id),
    root_id TEXT NOT NULL,
    path TEXT NOT NULL,
    body TEXT NOT NULL CHECK (json_valid(body)),
    UNIQUE (root_id, path, part_id)
) STRICT;
INSERT INTO media_file VALUES('media_file_0VdgcWOb7XVqO5qJi','part_0VdgcWOb7XVqO5qJh','series','Severance/Season 01/Severance.S01E01.1080p.WEB-DL.DDP5.1.H.264-GRP.mkv','{"id":"media_file_0VdgcWOb7XVqO5qJi","part_id":"part_0VdgcWOb7XVqO5qJh","root_id":"series","path":"Severance/Season 01/Severance.S01E01.1080p.WEB-DL.DDP5.1.H.264-GRP.mkv","bytes":0,"quality":{"source":"web_dl","resolution":"1080p","modifier":null,"codec":"h264","hdr":null,"audio":"eac3","size":null},"revision":{"version":1,"repack":false},"unchecked":null,"added_at":"2026-12-13T12:51:10Z","piece":null}');
INSERT INTO media_file VALUES('media_file_0VdgcWOc9oV5jQZgi','part_0VdgcWOb7XVqO5qJj','series','Severance/Season 01/Severance.S01E02.1080p.WEB-DL.DDP5.1.H.264-GRP.mkv','{"id":"media_file_0VdgcWOc9oV5jQZgi","part_id":"part_0VdgcWOb7XVqO5qJj","root_id":"series","path":"Severance/Season 01/Severance.S01E02.1080p.WEB-DL.DDP5.1.H.264-GRP.mkv","bytes":0,"quality":{"source":"web_dl","resolution":"1080p","modifier":null,"codec":"h264","hdr":null,"audio":"eac3","size":null},"revision":{"version":1,"repack":false},"unchecked":null,"added_at":"2026-12-13T12:51:10Z","piece":null}');
INSERT INTO media_file VALUES('media_file_0VdgcWOkNqfNFYCju','part_0VdgcWOkNqfNFYCjt','movies','Arrival (2016)/Arrival.2016.2160p.WEB-DL.DDP5.1.HDR.H.265-GRP.mkv','{"id":"media_file_0VdgcWOkNqfNFYCju","part_id":"part_0VdgcWOkNqfNFYCjt","root_id":"movies","path":"Arrival (2016)/Arrival.2016.2160p.WEB-DL.DDP5.1.HDR.H.265-GRP.mkv","bytes":0,"quality":{"source":"web_dl","resolution":"2160p","modifier":null,"codec":"h265","hdr":"hdr10","audio":"eac3","size":null},"revision":{"version":1,"repack":false},"unchecked":null,"added_at":"2026-12-13T12:51:10Z","piece":null}');
INSERT INTO media_file VALUES('media_file_0VdgcWOkNqfNFYCjx','part_0VdgcWOkNqfNFYCjw','movies','Heat (1995)/Heat.1995.1080p.BluRay.x264-GRP.mkv','{"id":"media_file_0VdgcWOkNqfNFYCjx","part_id":"part_0VdgcWOkNqfNFYCjw","root_id":"movies","path":"Heat (1995)/Heat.1995.1080p.BluRay.x264-GRP.mkv","bytes":0,"quality":{"source":"blu_ray","resolution":"1080p","modifier":null,"codec":"h264","hdr":null,"audio":null,"size":null},"revision":{"version":1,"repack":false},"unchecked":null,"added_at":"2026-12-13T12:51:10Z","piece":null}');
CREATE TABLE library_unmatched (
    root_id TEXT NOT NULL,
    path TEXT NOT NULL,
    body TEXT NOT NULL CHECK (json_valid(body)),
    PRIMARY KEY (root_id, path)
) STRICT;
CREATE TABLE library_last_scan (
    root_id TEXT PRIMARY KEY,
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;
INSERT INTO library_last_scan VALUES('standup','{"at":"2026-12-13T12:51:10Z","adopted":0,"known":0,"unmatched":0,"gone":0,"seconds":0.000247542,"path":"/tmp/bowerbird-kept-state/library/standup"}');
INSERT INTO library_last_scan VALUES('series','{"at":"2026-12-13T12:51:10Z","adopted":0,"known":2,"unmatched":0,"gone":0,"seconds":0.000791417,"path":"/tmp/bowerbird-kept-state/library/series"}');
INSERT INTO library_last_scan VALUES('movies','{"at":"2026-12-13T12:51:10Z","adopted":0,"known":2,"unmatched":0,"gone":0,"seconds":0.054034958,"path":"/tmp/bowerbird-kept-state/library/movies"}');
CREATE TABLE library_scan_refusal (
    root_id TEXT PRIMARY KEY,
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;
CREATE TABLE library_ignored (
    root_id TEXT NOT NULL,
    path TEXT NOT NULL,
    ignored_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now')),
    PRIMARY KEY (root_id, path)
) STRICT;
CREATE TABLE root_storage (
    root_id TEXT PRIMARY KEY,
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;
INSERT INTO root_storage VALUES('movies','{"root_id":"movies","path":"/tmp/bowerbird-kept-state/library/movies","found":{"filesystem":"unknown","methods":["hardlink","copy"],"fell_back":[{"method":"block_share","error":"copy_file_range is Linux-only"},{"method":"reflink","error":"FICLONE is Linux-only"}],"read_only":false},"probed_at":"2026-12-13T12:51:10Z"}');
INSERT INTO root_storage VALUES('series','{"root_id":"series","path":"/tmp/bowerbird-kept-state/library/series","found":{"filesystem":"unknown","methods":["hardlink","copy"],"fell_back":[{"method":"block_share","error":"copy_file_range is Linux-only"},{"method":"reflink","error":"FICLONE is Linux-only"}],"read_only":false},"probed_at":"2026-12-13T12:51:10Z"}');
INSERT INTO root_storage VALUES('standup','{"root_id":"standup","path":"/tmp/bowerbird-kept-state/library/standup","found":{"filesystem":"unknown","methods":["hardlink","copy"],"fell_back":[{"method":"block_share","error":"copy_file_range is Linux-only"},{"method":"reflink","error":"FICLONE is Linux-only"}],"read_only":false},"probed_at":"2026-12-13T12:51:10Z"}');
CREATE TABLE schedule (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL UNIQUE,
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;
INSERT INTO schedule VALUES('schedule_0VdgcWGv5wwaRRyjj','feed_poll','{"id":"schedule_0VdgcWGv5wwaRRyjj","name":"feed_poll","on":true,"when":{"every":15,"unit":"minutes"},"next_run_at":"2026-12-13T13:06:10Z"}');
INSERT INTO schedule VALUES('schedule_0VdgcWGv5wwaRRyjk','missing_search','{"id":"schedule_0VdgcWGv5wwaRRyjk","name":"missing_search","on":true,"when":{"every":1,"unit":"days"},"next_run_at":"2026-12-14T12:51:10Z"}');
INSERT INTO schedule VALUES('schedule_0VdgcWGv5wwaRRyjl','library_scan','{"id":"schedule_0VdgcWGv5wwaRRyjl","name":"library_scan","on":true,"when":{"every":7,"unit":"hours"},"next_run_at":"2026-12-13T19:51:10Z"}');
INSERT INTO schedule VALUES('schedule_0VdgcWGv5wwaRRyjm','title_refresh','{"id":"schedule_0VdgcWGv5wwaRRyjm","name":"title_refresh","on":true,"when":{"every":1,"unit":"days"},"next_run_at":"2026-12-14T12:51:10Z"}');
INSERT INTO schedule VALUES('schedule_0VdgcWGv5wwaRRyjn','retention','{"id":"schedule_0VdgcWGv5wwaRRyjn","name":"retention","on":true,"when":{"every":1,"unit":"days"},"next_run_at":"2026-12-14T12:51:10Z"}');
CREATE TABLE schedule_run (
    id TEXT PRIMARY KEY,
    schedule_id TEXT NOT NULL REFERENCES schedule (id),
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;
INSERT INTO schedule_run VALUES('schedule_run_0VdgcWGw1J3i8p72B','schedule_0VdgcWGv5wwaRRyjj','{"id":"schedule_run_0VdgcWGw1J3i8p72B","schedule_id":"schedule_0VdgcWGv5wwaRRyjj","started_at":"2026-12-13T12:51:10Z","finished_at":"2026-12-13T12:51:10Z","failed":false,"outcome":"no Feed","by":null}');
INSERT INTO schedule_run VALUES('schedule_run_0VdgcWGx6QcXRWWcB','schedule_0VdgcWGv5wwaRRyjk','{"id":"schedule_run_0VdgcWGx6QcXRWWcB","schedule_id":"schedule_0VdgcWGv5wwaRRyjk","started_at":"2026-12-13T12:51:10Z","finished_at":"2026-12-13T12:51:10Z","failed":false,"outcome":"no Indexer","by":null}');
INSERT INTO schedule_run VALUES('schedule_run_0VdgcWGx6QcXRWWcC','schedule_0VdgcWGv5wwaRRyjl','{"id":"schedule_run_0VdgcWGx6QcXRWWcC","schedule_id":"schedule_0VdgcWGv5wwaRRyjl","started_at":"2026-12-13T12:51:10Z","finished_at":"2026-12-13T12:51:10Z","failed":false,"outcome":"no Root","by":null}');
INSERT INTO schedule_run VALUES('schedule_run_0VdgcWGx6QcXRWWcD','schedule_0VdgcWGv5wwaRRyjm','{"id":"schedule_run_0VdgcWGx6QcXRWWcD","schedule_id":"schedule_0VdgcWGv5wwaRRyjm","started_at":"2026-12-13T12:51:10Z","finished_at":"2026-12-13T12:51:10Z","failed":false,"outcome":"0 followed shows","by":null}');
INSERT INTO schedule_run VALUES('schedule_run_0VdgcWGy3YGlgICc9','schedule_0VdgcWGv5wwaRRyjn','{"id":"schedule_run_0VdgcWGy3YGlgICc9","schedule_id":"schedule_0VdgcWGv5wwaRRyjn","started_at":"2026-12-13T12:51:10Z","finished_at":"2026-12-13T12:51:10Z","failed":false,"outcome":"0 Events and 0 Jobs pruned","by":null}');
CREATE TABLE onboarding_skipped (
    id INTEGER PRIMARY KEY CHECK (id = 1)
) STRICT;
CREATE TABLE indexer_rate_limit (
    indexer_id TEXT PRIMARY KEY,
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;
CREATE TABLE indexer_sign_in_hold (
    indexer_id TEXT PRIMARY KEY,
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;
CREATE TRIGGER event_no_update BEFORE UPDATE ON event
BEGIN
    SELECT RAISE(ABORT, 'the event log is append-only');
END;
CREATE TRIGGER event_no_delete BEFORE DELETE ON event
WHEN old.happened_at > strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-1 day')
BEGIN
    SELECT RAISE(ABORT, 'the event log is append-only');
END;
CREATE INDEX part_title_state ON part (title_id, json_extract(body, '$.state'));
CREATE INDEX part_state ON part (json_extract(body, '$.state'), title_id);
CREATE INDEX warning_title_id ON warning (title_id);
CREATE INDEX event_name ON event (name);
CREATE INDEX event_happened_at ON event (happened_at);
CREATE INDEX event_title ON event (
    coalesce(json_extract(payload, '$.title.id'), json_extract(payload, '$.want.title.id'),
        json_extract(payload, '$.warning.title.id')),
    seq
);
CREATE INDEX job_title_id ON job (title_id);
CREATE INDEX job_part_part_id ON job_part (part_id);
CREATE INDEX step_result_job_id ON step_result (job_id);
CREATE INDEX refusal_part_id ON refusal (part_id);
CREATE INDEX release_seen_seen_at ON release_seen (seen_at);
CREATE INDEX media_file_live_bytes ON media_file (
    part_id,
    json_extract(body, '$.replaced_by'),
    json_extract(body, '$.gone_at'),
    json_extract(body, '$.quality.resolution'),
    root_id,
    path,
    json_extract(body, '$.bytes')
);
CREATE INDEX media_file_live_root ON media_file (
    json_extract(body, '$.replaced_by'),
    json_extract(body, '$.gone_at'),
    root_id,
    path,
    json_extract(body, '$.bytes')
);
CREATE INDEX media_file_live_root_part ON media_file (
    json_extract(body, '$.replaced_by'),
    json_extract(body, '$.gone_at'),
    root_id,
    part_id
);
CREATE INDEX schedule_run_schedule_id ON schedule_run (schedule_id);
COMMIT;
