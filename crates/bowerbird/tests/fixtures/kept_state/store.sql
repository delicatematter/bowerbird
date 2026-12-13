PRAGMA foreign_keys=OFF;
BEGIN TRANSACTION;
CREATE TABLE title (
    id TEXT PRIMARY KEY,
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;
INSERT INTO title VALUES('title_0VdgfSrMDgklTw7p5','{"id":"title_0VdgfSrMDgklTw7p5","kind":"show","name":"Severance","year":null,"ids":{"tmdb_id":null,"imdb_id":null,"tvdb_id":null},"poster":null,"aliases":[],"show_type":null,"profile_id":null,"never_upgrade":false,"picked_media_path_id":null,"follow":false,"removed_at":null,"needs_pick":false,"metadata_at":null,"tags":{"show":"classifier"}}');
INSERT INTO title VALUES('title_0VdgfSrU22QMn1iPT','{"id":"title_0VdgfSrU22QMn1iPT","kind":"film","name":"Arrival","year":2016,"ids":{"tmdb_id":null,"imdb_id":null,"tvdb_id":null},"poster":null,"aliases":[],"show_type":null,"profile_id":null,"never_upgrade":false,"picked_media_path_id":null,"follow":false,"removed_at":null,"needs_pick":false,"metadata_at":null,"tags":{"2010s":"classifier","film":"classifier"}}');
INSERT INTO title VALUES('title_0VdgfSrVHRw9BWNQY','{"id":"title_0VdgfSrVHRw9BWNQY","kind":"film","name":"Heat","year":1995,"ids":{"tmdb_id":null,"imdb_id":null,"tvdb_id":null},"poster":null,"aliases":[],"show_type":null,"profile_id":null,"never_upgrade":false,"picked_media_path_id":null,"follow":false,"removed_at":null,"needs_pick":false,"metadata_at":null,"tags":{"1990s":"classifier","film":"classifier"}}');
INSERT INTO title VALUES('title_0VdgfSrgCHCdiAiIO','{"id":"title_0VdgfSrgCHCdiAiIO","kind":"film","name":"Dune","year":2021,"ids":{"tmdb_id":null,"imdb_id":null,"tvdb_id":null},"poster":null,"aliases":[],"show_type":null,"profile_id":"4k-preferred","never_upgrade":false,"picked_media_path_id":null,"follow":false,"removed_at":null,"needs_pick":false,"metadata_at":null,"tags":{"2020s":"classifier","film":"classifier"}}');
CREATE TABLE part (
    id TEXT PRIMARY KEY,
    title_id TEXT NOT NULL REFERENCES title (id),
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;
INSERT INTO part VALUES('part_0VdgfSrMDgklTw7p6','title_0VdgfSrMDgklTw7p5','{"id":"part_0VdgfSrMDgklTw7p6","title_id":"title_0VdgfSrMDgklTw7p5","state":"available","season":1,"number":1,"name":null,"release_dates":{"cinema":null,"digital":null,"physical":null,"air":null},"absolute":null,"searched_at":null,"running_minutes":null,"download":null,"unlisted_kept":false}');
INSERT INTO part VALUES('part_0VdgfSrMDgklTw7p8','title_0VdgfSrMDgklTw7p5','{"id":"part_0VdgfSrMDgklTw7p8","title_id":"title_0VdgfSrMDgklTw7p5","state":"available","season":1,"number":2,"name":null,"release_dates":{"cinema":null,"digital":null,"physical":null,"air":null},"absolute":null,"searched_at":null,"running_minutes":null,"download":null,"unlisted_kept":false}');
INSERT INTO part VALUES('part_0VdgfSrU22QMn1iPU','title_0VdgfSrU22QMn1iPT','{"id":"part_0VdgfSrU22QMn1iPU","title_id":"title_0VdgfSrU22QMn1iPT","state":"available","season":null,"number":null,"name":null,"release_dates":{"cinema":null,"digital":null,"physical":null,"air":null},"absolute":null,"searched_at":null,"running_minutes":null,"download":null,"unlisted_kept":false}');
INSERT INTO part VALUES('part_0VdgfSrVHRw9BWNQZ','title_0VdgfSrVHRw9BWNQY','{"id":"part_0VdgfSrVHRw9BWNQZ","title_id":"title_0VdgfSrVHRw9BWNQY","state":"available","season":null,"number":null,"name":null,"release_dates":{"cinema":null,"digital":null,"physical":null,"air":null},"absolute":null,"searched_at":null,"running_minutes":null,"download":null,"unlisted_kept":false}');
CREATE TABLE want (
    id TEXT PRIMARY KEY,
    title_id TEXT NOT NULL UNIQUE REFERENCES title (id),
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;
INSERT INTO want VALUES('want_0VdgfSrhIzqxXJEmD','title_0VdgfSrgCHCdiAiIO','{"id":"want_0VdgfSrhIzqxXJEmD","title_id":"title_0VdgfSrgCHCdiAiIO","selection":"all","specials":false,"matched_at":null,"kept_at":null,"added_at":"2026-12-13T13:02:52Z"}');
CREATE TABLE warning (
    id TEXT PRIMARY KEY,
    title_id TEXT REFERENCES title (id),
    want_id TEXT REFERENCES want (id) ON DELETE CASCADE,
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;
INSERT INTO warning VALUES('warning_0VdgfSjHJyTqV4SeH',NULL,NULL,'{"id":"warning_0VdgfSjHJyTqV4SeH","kind":"client_unavailable","title_id":null,"media_path_id":null,"metadata_source":null,"indexer_id":null,"want_id":null,"part_ids":[],"paths":[],"reason":"no download client configured","message":"download client: no download client configured","raised_at":"2026-12-13T13:02:51Z","dismissed":null}');
CREATE TABLE event (
    id TEXT PRIMARY KEY,
    seq INTEGER NOT NULL UNIQUE,
    happened_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now')),
    name TEXT NOT NULL,
    payload TEXT NOT NULL
) STRICT;
INSERT INTO event VALUES('event_0VdgfSjHJyTqV4SeI',1,'2026-12-13T13:02:51Z','warning_raised','{"name":"warning_raised","warning":{"id":"warning_0VdgfSjHJyTqV4SeH","kind":"client_unavailable","want_id":null,"parts":[],"paths":[],"reason":"no download client configured","message":"download client: no download client configured","answers":[],"raised_at":"2026-12-13T13:02:51Z"}}');
INSERT INTO event VALUES('event_0VdgfSq24PHzUcr3M',2,'2026-12-13T13:02:51Z','config_applied','{"name":"config_applied","by":"user_0VdgfSps67mmnlYiP","changes":[{"kind":"library","id":"library","action":"create","item":{"default_media_path":"movies","media_paths":{"movies":{"holds":"film","path":"/tmp/bowerbird-kept-state/library/movies"}}}}]}');
INSERT INTO event VALUES('event_0VdgfSqJ804hu6Kbf',3,'2026-12-13T13:02:51Z','config_applied','{"name":"config_applied","by":"user_0VdgfSps67mmnlYiP","changes":[{"kind":"library","id":"library","action":"update","item":{"default_media_path":"movies","media_paths":{"movies":{"holds":"film","path":"/tmp/bowerbird-kept-state/library/movies"},"series":{"holds":"show","path":"/tmp/bowerbird-kept-state/library/series"}}}}]}');
INSERT INTO event VALUES('event_0VdgfSqYJ0xMWTssM',4,'2026-12-13T13:02:52Z','config_applied','{"name":"config_applied","by":"user_0VdgfSps67mmnlYiP","changes":[{"kind":"library","id":"library","action":"update","item":{"default_media_path":"movies","media_paths":{"movies":{"holds":"film","path":"/tmp/bowerbird-kept-state/library/movies"},"series":{"holds":"show","path":"/tmp/bowerbird-kept-state/library/series"},"standup":{"holds":"standup","path":"/tmp/bowerbird-kept-state/library/standup"}}}}]}');
INSERT INTO event VALUES('event_0VdgfSqx9GZ8hACEK',5,'2026-12-13T13:02:52Z','library_scanned','{"name":"library_scanned","media_path_id":"standup","titles":0,"adopted":0,"known":0,"unmatched":0,"gone":0,"profiled":0}');
INSERT INTO event VALUES('event_0VdgfSrMDgklTw7pA',6,'2026-12-13T13:02:52Z','library_scanned','{"name":"library_scanned","media_path_id":"series","titles":1,"adopted":2,"known":0,"unmatched":0,"gone":0,"profiled":0}');
INSERT INTO event VALUES('event_0VdgfSrVHRw9BWNQb',7,'2026-12-13T13:02:52Z','library_scanned','{"name":"library_scanned","media_path_id":"movies","titles":2,"adopted":2,"known":0,"unmatched":0,"gone":0,"profiled":0}');
INSERT INTO event VALUES('event_0VdgfSrhIzqxXJEmE',8,'2026-12-13T13:02:52Z','want_added','{"name":"want_added","by":"user_0VdgfSps67mmnlYiP","want":{"id":"want_0VdgfSrhIzqxXJEmD","title":{"id":"title_0VdgfSrgCHCdiAiIO","kind":"film","name":"Dune","year":2021,"ids":{"tmdb_id":null,"imdb_id":null,"tvdb_id":null},"profile_id":"4k-preferred","never_upgrade":false,"follow":false,"removed":false,"needs_pick":false,"tags":["2020s","film"]},"scope":{"selection":"all","future":false},"matched":false,"progress":{"parts":0,"available":0,"missing":0,"searching":0,"choosing":0,"downloading":0,"queued":0,"processing":0,"unreleased":0,"needs_help":0},"state":"not_matched","added_at":"2026-12-13T13:02:52Z"}}');
INSERT INTO event VALUES('event_0VdgfSryNkH9u14PE',9,'2026-12-13T13:02:52Z','schedule_changed','{"name":"schedule_changed","schedule_id":"schedule_0VdgfSjG9mn1sjOhM","schedule":"library_scan","by":"user_0VdgfSps67mmnlYiP","on":true,"when":{"every":7,"unit":"hours"},"next_run_at":"2026-12-13T20:02:52Z"}');
INSERT INTO event VALUES('event_0VdgfSsFEvKq2THoI',10,'2026-12-13T13:02:52Z','secret_saved','{"name":"secret_saved","by":"user_0VdgfSps67mmnlYiP","secret":"indexer.one.access.api_key"}');
INSERT INTO event VALUES('event_0VdgfSsFEvKq2THoJ',11,'2026-12-13T13:02:52Z','config_applied','{"name":"config_applied","by":"user_0VdgfSps67mmnlYiP","changes":[{"kind":"indexer","id":"one","action":"create","item":{"access":{"api_key":"indexer.one.access.api_key"},"feed":false,"script":"tracker_one","url":"http://127.0.0.1:9/"}}]}');
INSERT INTO event VALUES('event_0VdgfSsb98BXIemUc',12,'2026-12-13T13:02:52Z','settings_saved','{"name":"settings_saved","by":"user_0VdgfSps67mmnlYiP","keys":["downloads.give_up_after_minutes"]}');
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
INSERT INTO user VALUES('user_0VdgfSps67mmnlYiP','kept-state@example.com','{"id":"user_0VdgfSps67mmnlYiP","email":"kept-state@example.com","display_name":"kept-state","password_hash":"$argon2id$v=19$m=19456,t=2,p=1$cNjlfZ0LkbkoUWJs7LGkaA$2515mWB6TPfKslqgtahuu21kGZ9pWOtsMaIakFg20f0","new_want_profile_id":null,"added_at":"2026-12-13T13:02:51Z"}');
CREATE TABLE credential (
    id TEXT PRIMARY KEY,
    user_id TEXT NOT NULL REFERENCES user (id) ON DELETE CASCADE,
    kind TEXT NOT NULL CHECK (kind IN ('session', 'token')),
    name TEXT CHECK ((kind = 'token') = (name IS NOT NULL)),
    added_at INTEGER NOT NULL,
    expires_at INTEGER NOT NULL,
    revoked INTEGER NOT NULL DEFAULT 0 CHECK (revoked IN (0, 1))
) STRICT;
INSERT INTO credential VALUES('session_0VdgfSps67mmnlYiQ','user_0VdgfSps67mmnlYiP','session',NULL,1797166971,1799758971,0);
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
INSERT INTO match_attempt VALUES('title_0VdgfSrMDgklTw7p5','{"title_id":"title_0VdgfSrMDgklTw7p5","attempts":1,"reason":"unavailable: no TMDB API key is set","candidates":[],"not_found":false,"attempted_at":"2026-12-13T13:02:52Z","refused_until":null}');
INSERT INTO match_attempt VALUES('title_0VdgfSrU22QMn1iPT','{"title_id":"title_0VdgfSrU22QMn1iPT","attempts":1,"reason":"unavailable: no TMDB API key is set","candidates":[],"not_found":false,"attempted_at":"2026-12-13T13:02:52Z","refused_until":null}');
INSERT INTO match_attempt VALUES('title_0VdgfSrgCHCdiAiIO','{"title_id":"title_0VdgfSrgCHCdiAiIO","attempts":1,"reason":"unavailable: no TMDB API key is set","candidates":[],"not_found":false,"attempted_at":"2026-12-13T13:02:52Z","refused_until":null}');
INSERT INTO match_attempt VALUES('title_0VdgfSrVHRw9BWNQY','{"title_id":"title_0VdgfSrVHRw9BWNQY","attempts":1,"reason":"unavailable: no TMDB API key is set","candidates":[],"not_found":false,"attempted_at":"2026-12-13T13:02:52Z","refused_until":null}');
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
    media_path_id TEXT NOT NULL,
    path TEXT NOT NULL,
    body TEXT NOT NULL CHECK (json_valid(body)),
    UNIQUE (media_path_id, path, part_id)
) STRICT;
INSERT INTO media_file VALUES('media_file_0VdgfSrMDgklTw7p7','part_0VdgfSrMDgklTw7p6','series','Severance/Season 01/Severance.S01E01.1080p.WEB-DL.DDP5.1.H.264-GRP.mkv','{"id":"media_file_0VdgfSrMDgklTw7p7","part_id":"part_0VdgfSrMDgklTw7p6","media_path_id":"series","path":"Severance/Season 01/Severance.S01E01.1080p.WEB-DL.DDP5.1.H.264-GRP.mkv","bytes":0,"quality":{"source":"web_dl","resolution":"1080p","modifier":null,"codec":"h264","hdr":null,"audio":"eac3","size":null},"revision":{"version":1,"repack":false},"unchecked":null,"added_at":"2026-12-13T13:02:52Z","piece":null}');
INSERT INTO media_file VALUES('media_file_0VdgfSrMDgklTw7p9','part_0VdgfSrMDgklTw7p8','series','Severance/Season 01/Severance.S01E02.1080p.WEB-DL.DDP5.1.H.264-GRP.mkv','{"id":"media_file_0VdgfSrMDgklTw7p9","part_id":"part_0VdgfSrMDgklTw7p8","media_path_id":"series","path":"Severance/Season 01/Severance.S01E02.1080p.WEB-DL.DDP5.1.H.264-GRP.mkv","bytes":0,"quality":{"source":"web_dl","resolution":"1080p","modifier":null,"codec":"h264","hdr":null,"audio":"eac3","size":null},"revision":{"version":1,"repack":false},"unchecked":null,"added_at":"2026-12-13T13:02:52Z","piece":null}');
INSERT INTO media_file VALUES('media_file_0VdgfSrVHRw9BWNQX','part_0VdgfSrU22QMn1iPU','movies','Arrival (2016)/Arrival.2016.2160p.WEB-DL.DDP5.1.HDR.H.265-GRP.mkv','{"id":"media_file_0VdgfSrVHRw9BWNQX","part_id":"part_0VdgfSrU22QMn1iPU","media_path_id":"movies","path":"Arrival (2016)/Arrival.2016.2160p.WEB-DL.DDP5.1.HDR.H.265-GRP.mkv","bytes":0,"quality":{"source":"web_dl","resolution":"2160p","modifier":null,"codec":"h265","hdr":"hdr10","audio":"eac3","size":null},"revision":{"version":1,"repack":false},"unchecked":null,"added_at":"2026-12-13T13:02:52Z","piece":null}');
INSERT INTO media_file VALUES('media_file_0VdgfSrVHRw9BWNQa','part_0VdgfSrVHRw9BWNQZ','movies','Heat (1995)/Heat.1995.1080p.BluRay.x264-GRP.mkv','{"id":"media_file_0VdgfSrVHRw9BWNQa","part_id":"part_0VdgfSrVHRw9BWNQZ","media_path_id":"movies","path":"Heat (1995)/Heat.1995.1080p.BluRay.x264-GRP.mkv","bytes":0,"quality":{"source":"blu_ray","resolution":"1080p","modifier":null,"codec":"h264","hdr":null,"audio":null,"size":null},"revision":{"version":1,"repack":false},"unchecked":null,"added_at":"2026-12-13T13:02:52Z","piece":null}');
CREATE TABLE library_unmatched (
    media_path_id TEXT NOT NULL,
    path TEXT NOT NULL,
    body TEXT NOT NULL CHECK (json_valid(body)),
    PRIMARY KEY (media_path_id, path)
) STRICT;
CREATE TABLE library_last_scan (
    media_path_id TEXT PRIMARY KEY,
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;
INSERT INTO library_last_scan VALUES('standup','{"at":"2026-12-13T13:02:52Z","adopted":0,"known":0,"unmatched":0,"gone":0,"seconds":0.000205541,"path":"/tmp/bowerbird-kept-state/library/standup"}');
INSERT INTO library_last_scan VALUES('series','{"at":"2026-12-13T13:02:52Z","adopted":0,"known":2,"unmatched":0,"gone":0,"seconds":0.001492458,"path":"/tmp/bowerbird-kept-state/library/series"}');
INSERT INTO library_last_scan VALUES('movies','{"at":"2026-12-13T13:02:52Z","adopted":0,"known":2,"unmatched":0,"gone":0,"seconds":0.045773166,"path":"/tmp/bowerbird-kept-state/library/movies"}');
CREATE TABLE library_scan_refusal (
    media_path_id TEXT PRIMARY KEY,
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;
CREATE TABLE library_ignored (
    media_path_id TEXT NOT NULL,
    path TEXT NOT NULL,
    ignored_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now')),
    PRIMARY KEY (media_path_id, path)
) STRICT;
CREATE TABLE media_path_storage (
    media_path_id TEXT PRIMARY KEY,
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;
INSERT INTO media_path_storage VALUES('movies','{"media_path_id":"movies","path":"/tmp/bowerbird-kept-state/library/movies","found":{"filesystem":"unknown","methods":["hardlink","copy"],"fell_back":[{"method":"block_share","error":"copy_file_range is Linux-only"},{"method":"reflink","error":"FICLONE is Linux-only"}],"read_only":false},"probed_at":"2026-12-13T13:02:52Z"}');
INSERT INTO media_path_storage VALUES('series','{"media_path_id":"series","path":"/tmp/bowerbird-kept-state/library/series","found":{"filesystem":"unknown","methods":["hardlink","copy"],"fell_back":[{"method":"block_share","error":"copy_file_range is Linux-only"},{"method":"reflink","error":"FICLONE is Linux-only"}],"read_only":false},"probed_at":"2026-12-13T13:02:52Z"}');
INSERT INTO media_path_storage VALUES('standup','{"media_path_id":"standup","path":"/tmp/bowerbird-kept-state/library/standup","found":{"filesystem":"unknown","methods":["hardlink","copy"],"fell_back":[{"method":"block_share","error":"copy_file_range is Linux-only"},{"method":"reflink","error":"FICLONE is Linux-only"}],"read_only":false},"probed_at":"2026-12-13T13:02:52Z"}');
CREATE TABLE schedule (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL UNIQUE,
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;
INSERT INTO schedule VALUES('schedule_0VdgfSjG9mn1sjOhK','feed_poll','{"id":"schedule_0VdgfSjG9mn1sjOhK","name":"feed_poll","on":true,"when":{"every":15,"unit":"minutes"},"next_run_at":"2026-12-13T13:17:51Z"}');
INSERT INTO schedule VALUES('schedule_0VdgfSjG9mn1sjOhL','missing_search','{"id":"schedule_0VdgfSjG9mn1sjOhL","name":"missing_search","on":true,"when":{"every":1,"unit":"days"},"next_run_at":"2026-12-14T13:02:51Z"}');
INSERT INTO schedule VALUES('schedule_0VdgfSjG9mn1sjOhM','library_scan','{"id":"schedule_0VdgfSjG9mn1sjOhM","name":"library_scan","on":true,"when":{"every":7,"unit":"hours"},"next_run_at":"2026-12-13T20:02:52Z"}');
INSERT INTO schedule VALUES('schedule_0VdgfSjG9mn1sjOhN','title_refresh','{"id":"schedule_0VdgfSjG9mn1sjOhN","name":"title_refresh","on":true,"when":{"every":1,"unit":"days"},"next_run_at":"2026-12-14T13:02:51Z"}');
INSERT INTO schedule VALUES('schedule_0VdgfSjG9mn1sjOhO','retention','{"id":"schedule_0VdgfSjG9mn1sjOhO","name":"retention","on":true,"when":{"every":1,"unit":"days"},"next_run_at":"2026-12-14T13:02:51Z"}');
CREATE TABLE schedule_run (
    id TEXT PRIMARY KEY,
    schedule_id TEXT NOT NULL REFERENCES schedule (id),
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;
INSERT INTO schedule_run VALUES('schedule_run_0VdgfSjI3AhmtQTc6','schedule_0VdgfSjG9mn1sjOhK','{"id":"schedule_run_0VdgfSjI3AhmtQTc6","schedule_id":"schedule_0VdgfSjG9mn1sjOhK","started_at":"2026-12-13T13:02:51Z","finished_at":"2026-12-13T13:02:51Z","failed":false,"outcome":"no Feed","by":null}');
INSERT INTO schedule_run VALUES('schedule_run_0VdgfSjI3AhmtQTc7','schedule_0VdgfSjG9mn1sjOhL','{"id":"schedule_run_0VdgfSjI3AhmtQTc7","schedule_id":"schedule_0VdgfSjG9mn1sjOhL","started_at":"2026-12-13T13:02:51Z","finished_at":"2026-12-13T13:02:51Z","failed":false,"outcome":"no Indexer","by":null}');
INSERT INTO schedule_run VALUES('schedule_run_0VdgfSjI3AhmtQTc8','schedule_0VdgfSjG9mn1sjOhM','{"id":"schedule_run_0VdgfSjI3AhmtQTc8","schedule_id":"schedule_0VdgfSjG9mn1sjOhM","started_at":"2026-12-13T13:02:51Z","finished_at":"2026-12-13T13:02:51Z","failed":false,"outcome":"no Media path","by":null}');
INSERT INTO schedule_run VALUES('schedule_run_0VdgfSjI3AhmtQTc9','schedule_0VdgfSjG9mn1sjOhN','{"id":"schedule_run_0VdgfSjI3AhmtQTc9","schedule_id":"schedule_0VdgfSjG9mn1sjOhN","started_at":"2026-12-13T13:02:51Z","finished_at":"2026-12-13T13:02:51Z","failed":false,"outcome":"0 followed shows","by":null}');
INSERT INTO schedule_run VALUES('schedule_run_0VdgfSjLPR7KB02yX','schedule_0VdgfSjG9mn1sjOhO','{"id":"schedule_run_0VdgfSjLPR7KB02yX","schedule_id":"schedule_0VdgfSjG9mn1sjOhO","started_at":"2026-12-13T13:02:51Z","finished_at":"2026-12-13T13:02:51Z","failed":false,"outcome":"0 Events and 0 Jobs pruned","by":null}');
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
    media_path_id,
    path,
    json_extract(body, '$.bytes')
);
CREATE INDEX media_file_live_media_path ON media_file (
    json_extract(body, '$.replaced_by'),
    json_extract(body, '$.gone_at'),
    media_path_id,
    path,
    json_extract(body, '$.bytes')
);
CREATE INDEX media_file_live_media_path_part ON media_file (
    json_extract(body, '$.replaced_by'),
    json_extract(body, '$.gone_at'),
    media_path_id,
    part_id
);
CREATE INDEX schedule_run_schedule_id ON schedule_run (schedule_id);
COMMIT;
