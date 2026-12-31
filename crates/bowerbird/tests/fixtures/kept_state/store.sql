PRAGMA foreign_keys=OFF;
BEGIN TRANSACTION;
CREATE TABLE title (
    id TEXT PRIMARY KEY,
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;
INSERT INTO title VALUES('title_0VdiXxKH7oSf2u4qx','{"id":"title_0VdiXxKH7oSf2u4qx","kind":"film","name":"Night Ferry","year":2003,"ids":{"tmdb_id":null,"imdb_id":null,"tvdb_id":null},"poster":null,"aliases":[],"show_type":null,"status":null,"profile_id":null,"never_upgrade":false,"picked_media_path_id":null,"follow":false,"removed_at":"2026-12-13T20:45:38Z","needs_pick":false,"metadata_at":null,"tags":{"2000s":"classifier","film":"classifier"}}');
INSERT INTO title VALUES('title_0VdiXxKILCbPcajs5','{"id":"title_0VdiXxKILCbPcajs5","kind":"film","name":"Paper Lanterns","year":2016,"ids":{"tmdb_id":null,"imdb_id":null,"tvdb_id":null},"poster":null,"aliases":[],"show_type":null,"status":null,"profile_id":null,"never_upgrade":false,"picked_media_path_id":null,"follow":false,"removed_at":null,"needs_pick":false,"metadata_at":null,"tags":{"2010s":"classifier","film":"classifier"}}');
INSERT INTO title VALUES('title_0VdiXxKILCbPcajs8','{"id":"title_0VdiXxKILCbPcajs8","kind":"film","name":"The Quiet Orchard","year":1995,"ids":{"tmdb_id":null,"imdb_id":null,"tvdb_id":null},"poster":null,"aliases":[],"show_type":null,"status":null,"profile_id":null,"never_upgrade":false,"picked_media_path_id":null,"follow":false,"removed_at":null,"needs_pick":false,"metadata_at":null,"tags":{"1990s":"classifier","favourite":"added","film":"classifier","shelved":"removed"}}');
INSERT INTO title VALUES('title_0VdiXxLs7yxtqtXi1','{"id":"title_0VdiXxLs7yxtqtXi1","kind":"show","name":"Glass Harbour","year":null,"ids":{"tmdb_id":null,"imdb_id":null,"tvdb_id":null},"poster":null,"aliases":[],"show_type":null,"status":null,"profile_id":"1080p","never_upgrade":false,"picked_media_path_id":null,"follow":true,"removed_at":null,"needs_pick":false,"metadata_at":null,"tags":{"show":"classifier"}}');
INSERT INTO title VALUES('title_0VdiXxULMGLGwXyL0','{"id":"title_0VdiXxULMGLGwXyL0","kind":"film","name":"Harbour Lights","year":2020,"ids":{"tmdb_id":null,"imdb_id":null,"tvdb_id":null},"poster":null,"aliases":[],"show_type":null,"status":null,"profile_id":null,"never_upgrade":false,"picked_media_path_id":null,"follow":false,"removed_at":null,"needs_pick":false,"metadata_at":null,"tags":{"2020s":"classifier","film":"classifier"}}');
INSERT INTO title VALUES('title_0VdiXxYJJoSKKTmfK','{"id":"title_0VdiXxYJJoSKKTmfK","kind":"film","name":"Salt Meridian","year":2021,"ids":{"tmdb_id":900001,"imdb_id":"tt9000001","tvdb_id":null},"poster":null,"aliases":[],"show_type":null,"status":null,"profile_id":"1080p","never_upgrade":false,"picked_media_path_id":null,"follow":false,"removed_at":null,"needs_pick":false,"metadata_at":"2026-12-13T20:46:54Z","tags":{"2020s":"classifier","film":"classifier"}}');
INSERT INTO title VALUES('title_0VdiXxbiA3Hzcx5uR','{"id":"title_0VdiXxbiA3Hzcx5uR","kind":"film","name":"Copper Fields","year":2019,"ids":{"tmdb_id":null,"imdb_id":null,"tvdb_id":null},"poster":null,"aliases":[],"show_type":null,"status":null,"profile_id":"4k-preferred","never_upgrade":false,"picked_media_path_id":null,"follow":false,"removed_at":null,"needs_pick":false,"metadata_at":null,"tags":{"2010s":"classifier","film":"classifier"}}');
CREATE TABLE part (
    id TEXT PRIMARY KEY,
    title_id TEXT NOT NULL REFERENCES title (id),
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;
INSERT INTO part VALUES('part_0VdiXxKH7oSf2u4qy','title_0VdiXxKH7oSf2u4qx','{"id":"part_0VdiXxKH7oSf2u4qy","title_id":"title_0VdiXxKH7oSf2u4qx","state":"available","season":null,"number":null,"name":null,"release_dates":{"cinema":null,"digital":null,"physical":null,"air":null},"absolute":null,"searched_at":null,"running_minutes":null,"download":null,"unlisted_kept":false}');
INSERT INTO part VALUES('part_0VdiXxKILCbPcajs6','title_0VdiXxKILCbPcajs5','{"id":"part_0VdiXxKILCbPcajs6","title_id":"title_0VdiXxKILCbPcajs5","state":"available","season":null,"number":null,"name":null,"release_dates":{"cinema":null,"digital":null,"physical":null,"air":null},"absolute":null,"searched_at":null,"running_minutes":null,"download":null,"unlisted_kept":false}');
INSERT INTO part VALUES('part_0VdiXxKILCbPcajs9','title_0VdiXxKILCbPcajs8','{"id":"part_0VdiXxKILCbPcajs9","title_id":"title_0VdiXxKILCbPcajs8","state":"available","season":null,"number":null,"name":null,"release_dates":{"cinema":null,"digital":null,"physical":null,"air":null},"absolute":null,"searched_at":null,"running_minutes":null,"download":null,"unlisted_kept":false}');
INSERT INTO part VALUES('part_0VdiXxLs7yxtqtXi2','title_0VdiXxLs7yxtqtXi1','{"id":"part_0VdiXxLs7yxtqtXi2","title_id":"title_0VdiXxLs7yxtqtXi1","state":"available","season":1,"number":1,"name":null,"release_dates":{"cinema":null,"digital":null,"physical":null,"air":null},"absolute":null,"searched_at":null,"running_minutes":null,"download":null,"unlisted_kept":false}');
INSERT INTO part VALUES('part_0VdiXxLtHSS3VGN3m','title_0VdiXxLs7yxtqtXi1','{"id":"part_0VdiXxLtHSS3VGN3m","title_id":"title_0VdiXxLs7yxtqtXi1","state":"available","season":1,"number":2,"name":null,"release_dates":{"cinema":null,"digital":null,"physical":null,"air":null},"absolute":null,"searched_at":null,"running_minutes":null,"download":null,"unlisted_kept":false}');
INSERT INTO part VALUES('part_0VdiXxUMGd5SbM9KS','title_0VdiXxULMGLGwXyL0','{"id":"part_0VdiXxUMGd5SbM9KS","title_id":"title_0VdiXxULMGLGwXyL0","state":"available","season":null,"number":null,"name":null,"release_dates":{"cinema":null,"digital":null,"physical":null,"air":null},"absolute":null,"searched_at":null,"running_minutes":null,"download":null,"unlisted_kept":false}');
INSERT INTO part VALUES('part_0VdiYHxNEmZX8k20o','title_0VdiXxYJJoSKKTmfK','{"id":"part_0VdiYHxNEmZX8k20o","title_id":"title_0VdiXxYJJoSKKTmfK","state":"missing","season":null,"number":null,"name":null,"release_dates":{"cinema":"2021-10-01","digital":"2021-12-01","physical":null,"air":null},"absolute":null,"searched_at":null,"running_minutes":120,"download":null,"unlisted_kept":false}');
CREATE TABLE want (
    id TEXT PRIMARY KEY,
    title_id TEXT NOT NULL UNIQUE REFERENCES title (id),
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;
INSERT INTO want VALUES('want_0VdiXxYJJoSKKTmfL','title_0VdiXxYJJoSKKTmfK','{"id":"want_0VdiXxYJJoSKKTmfL","title_id":"title_0VdiXxYJJoSKKTmfK","selection":"all","specials":false,"matched_at":"2026-12-13T20:46:54Z","kept_at":null,"added_at":"2026-12-13T20:45:36Z"}');
CREATE TABLE warning (
    id TEXT PRIMARY KEY,
    title_id TEXT REFERENCES title (id),
    want_id TEXT REFERENCES want (id) ON DELETE CASCADE,
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;
INSERT INTO warning VALUES('warning_0VdiXwsSBSxprRjSC',NULL,NULL,'{"id":"warning_0VdiXwsSBSxprRjSC","kind":"client_unavailable","title_id":null,"media_path_id":null,"metadata_source":null,"indexer_id":null,"want_id":null,"part_ids":[],"paths":[],"reason":"no download client configured","message":"download client: no download client configured","raised_at":"2026-12-13T20:45:33Z","dismissed":{"by":"user_0VdiXxBmOlyfS6ISf","at":"2026-12-13T20:45:49Z"}}');
INSERT INTO warning VALUES('warning_0VdiY5ZK77fsbCQLH',NULL,NULL,'{"id":"warning_0VdiY5ZK77fsbCQLH","kind":"scan_refused","title_id":null,"media_path_id":"standup","metadata_source":null,"indexer_id":null,"want_id":null,"part_ids":[],"paths":[],"reason":"the folder is not there","message":"standup: the folder is not there; mount it, or change the Media path","raised_at":"2026-12-13T20:46:06Z","dismissed":null}');
CREATE TABLE event (
    id TEXT PRIMARY KEY,
    seq INTEGER NOT NULL UNIQUE,
    happened_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now')),
    name TEXT NOT NULL,
    payload TEXT NOT NULL
) STRICT;
INSERT INTO event VALUES('event_0VdiXwsSBSxprRjSE',1,'2026-12-13T20:45:33Z','warning_raised','{"name":"warning_raised","warning":{"id":"warning_0VdiXwsSBSxprRjSC","kind":"client_unavailable","want_id":null,"parts":[],"paths":[],"reason":"no download client configured","message":"download client: no download client configured","answers":[],"raised_at":"2026-12-13T20:45:33Z"}}');
INSERT INTO event VALUES('event_0VdiXxFG3qJN6UpWi',2,'2026-12-13T20:45:34Z','config_applied','{"name":"config_applied","by":"user_0VdiXxBmOlyfS6ISf","changes":[{"kind":"library","id":"library","action":"create","item":{"default_media_path":"movies","media_paths":{"movies":{"holds":"film","path":"/tmp/bowerbird-kept-state/library/movies"},"series":{"holds":"show","path":"/tmp/bowerbird-kept-state/library/series"},"standup":{"holds":"standup","path":"/tmp/bowerbird-kept-state/library/standup"}}}}]}');
INSERT INTO event VALUES('event_0VdiXxKJTIhglGyMR',3,'2026-12-13T20:45:35Z','library_scanned','{"name":"library_scanned","media_path_id":"movies","titles":3,"adopted":3,"known":0,"unmatched":3,"gone":0,"profiled":0}');
INSERT INTO event VALUES('event_0VdiXxLtHSS3VGN3o',4,'2026-12-13T20:45:35Z','library_scanned','{"name":"library_scanned","media_path_id":"series","titles":1,"adopted":2,"known":0,"unmatched":0,"gone":0,"profiled":0}');
INSERT INTO event VALUES('event_0VdiXxLvCP3Hw4s2P',5,'2026-12-13T20:45:35Z','library_scanned','{"name":"library_scanned","media_path_id":"standup","titles":0,"adopted":0,"known":0,"unmatched":0,"gone":0,"profiled":0}');
INSERT INTO event VALUES('event_0VdiXxPhQziv6PSEY',6,'2026-12-13T20:45:35Z','library_ignored','{"name":"library_ignored","by":"user_0VdiXxBmOlyfS6ISf","media_path_id":"movies","path":"trailer.mkv"}');
INSERT INTO event VALUES('event_0VdiXxUMGd5SbM9KU',7,'2026-12-13T20:45:35Z','library_adopted','{"name":"library_adopted","by":"user_0VdiXxBmOlyfS6ISf","media_path_id":"movies","path":"clip.mkv","title":{"id":"title_0VdiXxULMGLGwXyL0","kind":"film","name":"Harbour Lights","year":2020,"ids":{"tmdb_id":null,"imdb_id":null,"tvdb_id":null},"profile_id":null,"never_upgrade":false,"follow":false,"removed":false,"needs_pick":false,"tags":["2020s","film"]}}');
INSERT INTO event VALUES('event_0VdiXxYJJoSKKTmfM',8,'2026-12-13T20:45:36Z','want_added','{"name":"want_added","by":"user_0VdiXxBmOlyfS6ISf","want":{"id":"want_0VdiXxYJJoSKKTmfL","title":{"id":"title_0VdiXxYJJoSKKTmfK","kind":"film","name":"Salt Meridian","year":2021,"ids":{"tmdb_id":null,"imdb_id":null,"tvdb_id":null},"profile_id":"4k-preferred","never_upgrade":false,"follow":false,"removed":false,"needs_pick":false,"tags":["2020s","film"]},"scope":{"selection":"all","future":false},"matched":false,"progress":{"parts":0,"available":0,"missing":0,"searching":0,"choosing":0,"downloading":0,"queued":0,"processing":0,"unreleased":0,"needs_help":0},"state":"not_matched","added_at":"2026-12-13T20:45:36Z"}}');
INSERT INTO event VALUES('event_0VdiXxbj6qrRG9bcH',9,'2026-12-13T20:45:36Z','want_added','{"name":"want_added","by":"user_0VdiXxBmOlyfS6ISf","want":{"id":"want_0VdiXxbiA3Hzcx5uS","title":{"id":"title_0VdiXxbiA3Hzcx5uR","kind":"film","name":"Copper Fields","year":2019,"ids":{"tmdb_id":null,"imdb_id":null,"tvdb_id":null},"profile_id":"4k-preferred","never_upgrade":false,"follow":false,"removed":false,"needs_pick":false,"tags":["2010s","film"]},"scope":{"selection":"all","future":false},"matched":false,"progress":{"parts":0,"available":0,"missing":0,"searching":0,"choosing":0,"downloading":0,"queued":0,"processing":0,"unreleased":0,"needs_help":0},"state":"not_matched","added_at":"2026-12-13T20:45:36Z"}}');
INSERT INTO event VALUES('event_0VdiXxgpRnwkTFOrt',10,'2026-12-13T20:45:36Z','want_changed','{"name":"want_changed","by":"user_0VdiXxBmOlyfS6ISf","want":{"id":"want_0VdiXxYJJoSKKTmfL","title":{"id":"title_0VdiXxYJJoSKKTmfK","kind":"film","name":"Salt Meridian","year":2021,"ids":{"tmdb_id":null,"imdb_id":null,"tvdb_id":null},"profile_id":"1080p","never_upgrade":false,"follow":false,"removed":false,"needs_pick":false,"tags":["2020s","film"]},"scope":{"selection":"all","future":false},"matched":false,"progress":{"parts":0,"available":0,"missing":0,"searching":0,"choosing":0,"downloading":0,"queued":0,"processing":0,"unreleased":0,"needs_help":0},"state":"not_matched","added_at":"2026-12-13T20:45:36Z"},"change":"profile 4k-preferred → 1080p · not searched: no Indexer","choose_at":null}');
INSERT INTO event VALUES('event_0VdiXxkkI4ubSLFgX',11,'2026-12-13T20:45:36Z','want_cancelled','{"name":"want_cancelled","by":"user_0VdiXxBmOlyfS6ISf","want":{"id":"want_0VdiXxbiA3Hzcx5uS","title":{"id":"title_0VdiXxbiA3Hzcx5uR","kind":"film","name":"Copper Fields","year":2019,"ids":{"tmdb_id":null,"imdb_id":null,"tvdb_id":null},"profile_id":"4k-preferred","never_upgrade":false,"follow":false,"removed":false,"needs_pick":false,"tags":["2010s","film"]},"scope":{"selection":"all","future":false},"matched":false,"progress":{"parts":0,"available":0,"missing":0,"searching":0,"choosing":0,"downloading":0,"queued":0,"processing":0,"unreleased":0,"needs_help":0},"state":"not_matched","added_at":"2026-12-13T20:45:36Z"}}');
INSERT INTO event VALUES('event_0VdiXxo78axF8yC9t',12,'2026-12-13T20:45:37Z','tag_added','{"name":"tag_added","by":"user_0VdiXxBmOlyfS6ISf","title":{"id":"title_0VdiXxKILCbPcajs8","kind":"film","name":"The Quiet Orchard","year":1995,"ids":{"tmdb_id":null,"imdb_id":null,"tvdb_id":null},"profile_id":null,"never_upgrade":false,"follow":false,"removed":false,"needs_pick":false,"tags":["1990s","favourite","film"]},"tag":"favourite"}');
INSERT INTO event VALUES('event_0VdiXxpBGoNmfYQg8',13,'2026-12-13T20:45:37Z','tag_added','{"name":"tag_added","by":"user_0VdiXxBmOlyfS6ISf","title":{"id":"title_0VdiXxKILCbPcajs8","kind":"film","name":"The Quiet Orchard","year":1995,"ids":{"tmdb_id":null,"imdb_id":null,"tvdb_id":null},"profile_id":null,"never_upgrade":false,"follow":false,"removed":false,"needs_pick":false,"tags":["1990s","favourite","film","shelved"]},"tag":"shelved"}');
INSERT INTO event VALUES('event_0VdiXxqn9kCU4o0ei',14,'2026-12-13T20:45:37Z','tag_removed','{"name":"tag_removed","by":"user_0VdiXxBmOlyfS6ISf","title":{"id":"title_0VdiXxKILCbPcajs8","kind":"film","name":"The Quiet Orchard","year":1995,"ids":{"tmdb_id":null,"imdb_id":null,"tvdb_id":null},"profile_id":null,"never_upgrade":false,"follow":false,"removed":false,"needs_pick":false,"tags":["1990s","favourite","film"]},"tag":"shelved"}');
INSERT INTO event VALUES('event_0VdiXxyQRmJhy14k1',15,'2026-12-13T20:45:37Z','title_changed','{"name":"title_changed","by":"user_0VdiXxBmOlyfS6ISf","title":{"id":"title_0VdiXxLs7yxtqtXi1","kind":"show","name":"Glass Harbour","year":null,"ids":{"tmdb_id":null,"imdb_id":null,"tvdb_id":null},"profile_id":"1080p","never_upgrade":false,"follow":true,"removed":false,"needs_pick":false,"tags":["show"]},"change":"profile none → 1080p · not searched: no Indexer · follow on","choose_at":null}');
INSERT INTO event VALUES('event_0VdiXy3SO4NIClRf0',16,'2026-12-13T20:45:38Z','title_removed','{"name":"title_removed","by":"user_0VdiXxBmOlyfS6ISf","title":{"id":"title_0VdiXxKH7oSf2u4qx","kind":"film","name":"Night Ferry","year":2003,"ids":{"tmdb_id":null,"imdb_id":null,"tvdb_id":null},"profile_id":null,"never_upgrade":false,"follow":false,"removed":true,"needs_pick":false,"tags":["2000s","film"]},"files_deleted":false,"files":[],"kept":[]}');
INSERT INTO event VALUES('event_0VdiXyadPMbsnpaOA',17,'2026-12-13T20:45:40Z','schedule_changed','{"name":"schedule_changed","schedule_id":"schedule_0VdiXwsR4M03zYMwH","schedule":"library_scan","by":"user_0VdiXxBmOlyfS6ISf","on":true,"when":{"every":7,"unit":"hours"},"next_run_at":"2026-12-14T03:45:40Z"}');
INSERT INTO event VALUES('event_0VdiXyh1JDV5tSvGB',18,'2026-12-13T20:45:40Z','secret_saved','{"name":"secret_saved","by":"user_0VdiXxBmOlyfS6ISf","secret":"indexer.alpha.access.api_key"}');
INSERT INTO event VALUES('event_0VdiXyhtKt8YwquYG',19,'2026-12-13T20:45:40Z','config_applied','{"name":"config_applied","by":"user_0VdiXxBmOlyfS6ISf","changes":[{"kind":"indexer","id":"alpha","action":"create","item":{"access":{"api_key":"indexer.alpha.access.api_key"},"feed":false,"script":"keyed","url":"http://127.0.0.1:9/"}}]}');
INSERT INTO event VALUES('event_0VdiXyoKEhtvaiAyM',20,'2026-12-13T20:45:40Z','config_applied','{"name":"config_applied","by":"user_0VdiXxBmOlyfS6ISf","changes":[{"kind":"indexer_script","id":"example","action":"create","item":{"categories":{"reel":"film","serial":"show"},"name":"Example","search":["film","show"],"sign_in":["form"],"source":"// The Lamp Room, a made-up lending library of reels: `/door` lets a member in, `/lobby` greets\n// them, and `/shelf` lists the reels.\nfn login(sign_in) {\n    let seen = sign_in.response;\n    if seen == () {\n        let slip = #{ member: access(\"username\"), phrase: access(\"password\"), stay: \"yes\" };\n        return #{ method: \"POST\", url: url(sign_in.url, \"door\"), form: slip, state: \"knocked\" };\n    }\n    if seen.state != \"knocked\" {\n        if greeted(seen) {\n            return ();\n        }\n        throw signed_out(\"the lobby greets nobody\");\n    }\n    // The door answers 200 only to turn somebody away.\n    if seen.status == 200 {\n        throw signed_out(seen.html().text(\"p.door-note\") ?? \"the door stayed shut\");\n    }\n    if seen.status < 300 || seen.status >= 400 {\n        throw site_said(\"the door answered HTTP \" + seen.status);\n    }\n    #{ url: url(sign_in.url, \"lobby\"), state: \"looking\" }\n}\n\nfn greeted(page) {\n    page.status == 200 && page.html().first(\"nav .member-name\") != ()\n}\n\nfn feed_request(feed) {\n    shelf(feed.url, feed.categories, #{ sort: \"newest\" }, feed.next)\n}\n\nfn search_request(query) {\n    let ask = #{ sort: \"title\" };\n    if query.kind == \"film\" && query.ids.imdb_id != () {\n        ask.imdb = query.ids.imdb_id;\n    } else {\n        ask.title = query.name;\n        let tag = episode_tag(query);\n        if tag != () {\n            ask.title += \" \" + tag;\n        }\n    }\n    shelf(query.url, query.categories, ask, query.next)\n}\n\n// `room` is sent once for each category, and a map holds a key once.\nfn shelf(base, rooms, ask, after) {\n    if after != () {\n        ask.after = after;\n    }\n    #{ url: url(base, rooms.reduce(|path, room| path + \"room=\" + room + \"&\", \"shelf?\"), ask) }\n}\n\nfn parse(response) {\n    let status = response.status;\n    if status >= 300 && status < 400 {\n        throw signed_out(\"sent away to \" + (response.headers.location ?? \"no address\"));\n    }\n    if status != 200 {\n        throw site_said(\"the shelf answered HTTP \" + status);\n    }\n    if !greeted(response) {\n        throw signed_out(\"the shelf greets nobody\");\n    }\n    let page = response.html();\n    let site = response.url.split(\"shelf\")[0];\n    let listings = [];\n    for reel in page.select(\"table.shelf tr.reel\") {\n        let card = reel.attr(\"td.title a\", \"href\") ?? \"\";\n        let reel_number = regex_captures(card, \"reel/(\\\\d+)$\");\n        if reel_number == () {\n            continue;\n        }\n        // The day and the hour are two cells.\n        let shelved = (reel.text(\"td.day\") ?? \"\") + \" \" + (reel.text(\"td.hour\") ?? \"\");\n        shelved.replace(\" h\", \"\");\n        listings.push(#{\n            name: reel.text(\"td.title a\"),\n            link: url(site, \"take\", #{ reel: reel_number[1], key: access(\"key\") }),\n            info_url: url(site, card),\n            site_id: reel_number[1],\n            bytes: size(reel.text(\"td.weight\") ?? \"\"),\n            seeders: parse_int(reel.text(\"td.lending\") ?? \"\"),\n            leechers: number(reel.text(\"td.waiting\")),\n            published_at: date(shelved, \"%d.%m.%Y %H:%M\", \"Europe/Lisbon\"),\n            ids: #{ imdb_id: reel.attr(\"td.title\", \"data-imdb\") },\n        });\n    }\n    let older = regex_captures(page.attr(\"a.older\", \"href\") ?? \"\", \"after=(\\\\d+)\");\n    #{ listings: listings, next: if older == () { () } else { parse_int(older[1]) } }\n}\n","url":"http://127.0.0.1:9/"}}]}');
INSERT INTO event VALUES('event_0VdiXysd7RYFF9N4H',21,'2026-12-13T20:45:41Z','secret_saved','{"name":"secret_saved","by":"user_0VdiXxBmOlyfS6ISf","secret":"indexer.example.access.password"}');
INSERT INTO event VALUES('event_0VdiXytCQNyLh9at8',22,'2026-12-13T20:45:41Z','secret_saved','{"name":"secret_saved","by":"user_0VdiXxBmOlyfS6ISf","secret":"indexer.example.access.username"}');
INSERT INTO event VALUES('event_0VdiXytNDA6JYPdkQ',23,'2026-12-13T20:45:41Z','config_applied','{"name":"config_applied","by":"user_0VdiXxBmOlyfS6ISf","changes":[{"kind":"indexer","id":"example","action":"create","item":{"access":{"password":"indexer.example.access.password","username":"indexer.example.access.username"},"script":"example","url":"http://127.0.0.1:9/"}}]}');
INSERT INTO event VALUES('event_0VdiXz0xRGVjsWVPU',24,'2026-12-13T20:45:41Z','secret_saved','{"name":"secret_saved","by":"user_0VdiXxBmOlyfS6ISf","secret":"jellyfin_sink.home.api_key"}');
INSERT INTO event VALUES('event_0VdiXz1SElvcwroYL',25,'2026-12-13T20:45:41Z','secret_saved','{"name":"secret_saved","by":"user_0VdiXxBmOlyfS6ISf","secret":"webhook_sink.hook.secret"}');
INSERT INTO event VALUES('event_0VdiXz1ZRV5T6hBpj',26,'2026-12-13T20:45:41Z','config_applied','{"name":"config_applied","by":"user_0VdiXxBmOlyfS6ISf","changes":[{"kind":"jellyfin_sink","id":"home","action":"create","item":{"api_key":"jellyfin_sink.home.api_key","url":"http://127.0.0.1:9/"}},{"kind":"webhook_sink","id":"hook","action":"create","item":{"secret":"webhook_sink.hook.secret","url":"http://127.0.0.1:9/hook"}}]}');
INSERT INTO event VALUES('event_0VdiXz6ZRm89RE8lH',27,'2026-12-13T20:45:42Z','config_applied','{"name":"config_applied","by":"user_0VdiXxBmOlyfS6ISf","changes":[{"kind":"profile","id":"kept-hd","action":"create","item":{"description":"1080p near 5 GB/h.","levels":[{"max_gb_per_hour":10,"min_gb_per_hour":2.5,"resolution":"1080p","target_gb_per_hour":5}]}}]}');
INSERT INTO event VALUES('event_0VdiXzAYFv8nvX09l',28,'2026-12-13T20:45:42Z','secret_saved','{"name":"secret_saved","by":"user_0VdiXxBmOlyfS6ISf","secret":"unused.secret"}');
INSERT INTO event VALUES('event_0VdiXzDKNIiCXKzrR',29,'2026-12-13T20:45:42Z','secret_removed','{"name":"secret_removed","by":"user_0VdiXxBmOlyfS6ISf","secret":"unused.secret"}');
INSERT INTO event VALUES('event_0VdiXzFDUGjPevOi1',30,'2026-12-13T20:45:42Z','onboarding_skipped','{"name":"onboarding_skipped","by":"user_0VdiXxBmOlyfS6ISf"}');
INSERT INTO event VALUES('event_0VdiXzVf7h2G8fZsw',31,'2026-12-13T20:45:43Z','schedule_ran','{"name":"schedule_ran","schedule_id":"schedule_0VdiXwsR4M03zYMwF","schedule":"feed_poll","run_id":"schedule_run_0VdiXzSvFlgMIGnst","by":"user_0VdiXxBmOlyfS6ISf","started_at":"2026-12-13T20:45:43Z","failed":true,"outcome":"1 Feed failed"}');
INSERT INTO event VALUES('event_0VdiY15LQzWPfW8IW',32,'2026-12-13T20:45:49Z','warning_dismissed','{"name":"warning_dismissed","by":"user_0VdiXxBmOlyfS6ISf","warning":{"id":"warning_0VdiXwsSBSxprRjSC","kind":"client_unavailable","want_id":null,"parts":[],"paths":[],"reason":"no download client configured","message":"download client: no download client configured","answers":[],"raised_at":"2026-12-13T20:45:33Z","dismissed":{"by":"user_0VdiXxBmOlyfS6ISf","at":"2026-12-13T20:45:49Z"}}}');
INSERT INTO event VALUES('event_0VdiY1C41oVBeh5bc',33,'2026-12-13T20:45:50Z','settings_saved','{"name":"settings_saved","by":"user_0VdiXxBmOlyfS6ISf","keys":["downloads.give_up_after_minutes"]}');
INSERT INTO event VALUES('event_0VdiY5ZK77fsbCQLI',34,'2026-12-13T20:46:06Z','warning_raised','{"name":"warning_raised","warning":{"id":"warning_0VdiY5ZK77fsbCQLH","kind":"scan_refused","media_path_id":"standup","want_id":null,"parts":[],"paths":[],"reason":"the folder is not there","message":"standup: the folder is not there; mount it, or change the Media path","answers":[],"raised_at":"2026-12-13T20:46:06Z"}}');
INSERT INTO event VALUES('event_0VdiYDx42M0USFY4g',35,'2026-12-13T20:46:39Z','token_added','{"name":"token_added","by":"user_0VdiXxBmOlyfS6ISf","token_id":"token_0VdiYDx42M0USFY4f","token":"Example agent","user":"kept-state@example.com"}');
INSERT INTO event VALUES('event_0VdiYDx5AXSGR9AVS',36,'2026-12-13T20:46:39Z','token_added','{"name":"token_added","by":"user_0VdiXxBmOlyfS6ISf","token_id":"token_0VdiYDx5AXSGR9AVR","token":"Old agent","user":"kept-state@example.com"}');
INSERT INTO event VALUES('event_0VdiYDx5AXSGR9AVT',37,'2026-12-13T20:46:39Z','token_revoked','{"name":"token_revoked","by":"user_0VdiXxBmOlyfS6ISf","token_id":"token_0VdiYDx5AXSGR9AVR","token":"Old agent","user":"kept-state@example.com"}');
INSERT INTO event VALUES('event_0VdiYHxOD6i0nxBzr',38,'2026-12-13T20:46:54Z','want_matched','{"name":"want_matched","by":null,"want":{"id":"want_0VdiXxYJJoSKKTmfL","title":{"id":"title_0VdiXxYJJoSKKTmfK","kind":"film","name":"Salt Meridian","year":2021,"ids":{"tmdb_id":900001,"imdb_id":"tt9000001","tvdb_id":null},"profile_id":"1080p","never_upgrade":false,"follow":false,"removed":false,"needs_pick":false,"tags":["2020s","film"]},"scope":{"selection":"all","future":false},"matched":true,"progress":{"parts":1,"available":0,"missing":1,"searching":0,"choosing":0,"downloading":0,"queued":0,"processing":0,"unreleased":0,"needs_help":0},"state":"missing","added_at":"2026-12-13T20:45:36Z"}}');
INSERT INTO event VALUES('event_0VdiYHym1UK6NLZwC',39,'2026-12-13T20:46:54Z','want_rescoped','{"name":"want_rescoped","by":"user_0VdiXxBmOlyfS6ISf","want":{"id":"want_0VdiXxYJJoSKKTmfL","title":{"id":"title_0VdiXxYJJoSKKTmfK","kind":"film","name":"Salt Meridian","year":2021,"ids":{"tmdb_id":900001,"imdb_id":"tt9000001","tvdb_id":null},"profile_id":"1080p","never_upgrade":false,"follow":false,"removed":false,"needs_pick":false,"tags":["2020s","film"]},"scope":{"selection":"all","future":false},"matched":true,"progress":{"parts":1,"available":0,"missing":1,"searching":0,"choosing":0,"downloading":0,"queued":0,"processing":0,"unreleased":0,"needs_help":0},"state":"missing","added_at":"2026-12-13T20:45:36Z"},"unskipped":[],"skipped":[{"part":{"id":"part_0VdiYHxNEmZX8k20o","title_id":"title_0VdiXxYJJoSKKTmfK","state":"missing","season":null,"number":null,"name":null,"release_dates":{"cinema":"2021-10-01","digital":"2021-12-01","physical":null,"air":null},"absolute":null},"to":"skipped"}]}');
INSERT INTO event VALUES('event_0VdiYHyn5eHkEGkQb',40,'2026-12-13T20:46:54Z','want_fulfilled','{"name":"want_fulfilled","want":{"id":"want_0VdiXxYJJoSKKTmfL","title":{"id":"title_0VdiXxYJJoSKKTmfK","kind":"film","name":"Salt Meridian","year":2021,"ids":{"tmdb_id":900001,"imdb_id":"tt9000001","tvdb_id":null},"profile_id":"1080p","never_upgrade":false,"follow":false,"removed":false,"needs_pick":false,"tags":["2020s","film"]},"scope":{"selection":"all","future":false},"matched":true,"progress":{"parts":1,"available":0,"missing":1,"searching":0,"choosing":0,"downloading":0,"queued":0,"processing":0,"unreleased":0,"needs_help":0},"state":"missing","added_at":"2026-12-13T20:45:36Z"},"parts":[{"id":"part_0VdiYHxNEmZX8k20o","title_id":"title_0VdiXxYJJoSKKTmfK","state":"missing","season":null,"number":null,"name":null,"release_dates":{"cinema":"2021-10-01","digital":"2021-12-01","physical":null,"air":null},"absolute":null}]}');
INSERT INTO event VALUES('event_0VdiYHyn5eHkEGkQc',41,'2026-12-13T20:46:54Z','warning_answered','{"name":"warning_answered","by":"user_0VdiXxBmOlyfS6ISf","warning":{"id":"warning_0VdiXwsSBSxprRjSC","kind":"client_unavailable","want_id":null,"parts":[],"paths":[],"reason":"no download client configured","message":"download client: no download client configured","answers":[],"raised_at":"2026-12-13T20:45:33Z","dismissed":{"by":"user_0VdiXxBmOlyfS6ISf","at":"2026-12-13T20:45:49Z"}},"answer":"keep"}');
INSERT INTO event VALUES('event_0VdiYHyn5eHkEGkQd',42,'2026-12-13T20:46:54Z','warning_closed','{"name":"warning_closed","warning":{"id":"warning_0VdiXwsSBSxprRjSC","kind":"client_unavailable","want_id":null,"parts":[],"paths":[],"reason":"no download client configured","message":"download client: no download client configured","answers":[],"raised_at":"2026-12-13T20:45:33Z","dismissed":{"by":"user_0VdiXxBmOlyfS6ISf","at":"2026-12-13T20:45:49Z"}}}');
INSERT INTO event VALUES('event_0VdiYHyn5eHkEGkQe',43,'2026-12-13T20:46:54Z','release_chosen','{"name":"release_chosen","job_id":"job_0VdiYHxQU2XywSZjz","title":{"id":"title_0VdiXxYJJoSKKTmfK","kind":"film","name":"Salt Meridian","year":2021,"ids":{"tmdb_id":900001,"imdb_id":"tt9000001","tvdb_id":null},"profile_id":"1080p","never_upgrade":false,"follow":false,"removed":false,"needs_pick":false,"tags":["2020s","film"]},"want_id":"want_0VdiXxYJJoSKKTmfL","parts":[{"id":"part_0VdiYHxNEmZX8k20o","title_id":"title_0VdiXxYJJoSKKTmfK","state":"missing","season":null,"number":null,"name":null,"release_dates":{"cinema":"2021-10-01","digital":"2021-12-01","physical":null,"air":null},"absolute":null}],"release_id":"release_kGSUDO0QiTpoja3P0","release_name":"Salt.Meridian.2021.1080p.WEB-DL-GRP"}');
INSERT INTO event VALUES('event_0VdiYHyn5eHkEGkQf',44,'2026-12-13T20:46:54Z','release_grabbed','{"name":"release_grabbed","job_id":"job_0VdiYHxQU2XywSZjz","title":{"id":"title_0VdiXxYJJoSKKTmfK","kind":"film","name":"Salt Meridian","year":2021,"ids":{"tmdb_id":900001,"imdb_id":"tt9000001","tvdb_id":null},"profile_id":"1080p","never_upgrade":false,"follow":false,"removed":false,"needs_pick":false,"tags":["2020s","film"]},"want_id":"want_0VdiXxYJJoSKKTmfL","parts":[{"id":"part_0VdiYHxNEmZX8k20o","title_id":"title_0VdiXxYJJoSKKTmfK","state":"missing","season":null,"number":null,"name":null,"release_dates":{"cinema":"2021-10-01","digital":"2021-12-01","physical":null,"air":null},"absolute":null}],"release_id":"release_kGSUDO0QiTpoja3P0","release_name":"Salt.Meridian.2021.1080p.WEB-DL-GRP","client_download_id":"0123456789abcdef0123456789abcdef01234567"}');
INSERT INTO event VALUES('event_0VdiYHyn5eHkEGkQg',45,'2026-12-13T20:46:54Z','release_placed','{"name":"release_placed","job_id":"job_0VdiYHxQU2XywSZjz","title":{"id":"title_0VdiXxYJJoSKKTmfK","kind":"film","name":"Salt Meridian","year":2021,"ids":{"tmdb_id":900001,"imdb_id":"tt9000001","tvdb_id":null},"profile_id":"1080p","never_upgrade":false,"follow":false,"removed":false,"needs_pick":false,"tags":["2020s","film"]},"want_id":"want_0VdiXxYJJoSKKTmfL","parts":[{"id":"part_0VdiYHxNEmZX8k20o","title_id":"title_0VdiXxYJJoSKKTmfK","state":"missing","season":null,"number":null,"name":null,"release_dates":{"cinema":"2021-10-01","digital":"2021-12-01","physical":null,"air":null},"absolute":null}],"release_id":"release_kGSUDO0QiTpoja3P0","release_name":"Salt.Meridian.2021.1080p.WEB-DL-GRP","files":["/tmp/bowerbird-kept-state/library/movies/Salt Meridian (2021)/Salt.Meridian.2021.1080p.WEB-DL-GRP.mkv"]}');
INSERT INTO event VALUES('event_0VdiYHyn5eHkEGkQh',46,'2026-12-13T20:46:54Z','release_refused','{"name":"release_refused","job_id":"job_0VdiYHxQU2XywSZjz","title":{"id":"title_0VdiXxLs7yxtqtXi1","kind":"show","name":"Glass Harbour","year":null,"ids":{"tmdb_id":null,"imdb_id":null,"tvdb_id":null},"profile_id":"1080p","never_upgrade":false,"follow":true,"removed":false,"needs_pick":false,"tags":["show"]},"want_id":null,"parts":[{"id":"part_0VdiXxLs7yxtqtXi2","title_id":"title_0VdiXxLs7yxtqtXi1","state":"available","season":1,"number":1,"name":null,"release_dates":{"cinema":null,"digital":null,"physical":null,"air":null},"absolute":null},{"id":"part_0VdiXxLtHSS3VGN3m","title_id":"title_0VdiXxLs7yxtqtXi1","state":"available","season":1,"number":2,"name":null,"release_dates":{"cinema":null,"digital":null,"physical":null,"air":null},"absolute":null}],"release_id":"release_kGSUDO0QiTpoja3P0","release_name":"Glass.Harbour.S01.1080p.WEB-DL-GRP","reason":"the download stalled","cause":"stalled"}');
INSERT INTO event VALUES('event_0VdiYHyn5eHkEGkQi',47,'2026-12-13T20:46:54Z','part_needs_help','{"name":"part_needs_help","job_id":"job_0VdiYHxQU2XywSZjz","title":{"id":"title_0VdiXxYJJoSKKTmfK","kind":"film","name":"Salt Meridian","year":2021,"ids":{"tmdb_id":900001,"imdb_id":"tt9000001","tvdb_id":null},"profile_id":"1080p","never_upgrade":false,"follow":false,"removed":false,"needs_pick":false,"tags":["2020s","film"]},"want_id":"want_0VdiXxYJJoSKKTmfL","part":{"id":"part_0VdiYHxNEmZX8k20o","title_id":"title_0VdiXxYJJoSKKTmfK","state":"missing","season":null,"number":null,"name":null,"release_dates":{"cinema":"2021-10-01","digital":"2021-12-01","physical":null,"air":null},"absolute":null},"reason":"3 Releases in a row stalled","release_names":["Salt.Meridian.2021.2160p-GRP"]}');
INSERT INTO event VALUES('event_0VdiYHyn5eHkEGkQj',48,'2026-12-13T20:46:54Z','refusal_cleared','{"name":"refusal_cleared","by":"user_0VdiXxBmOlyfS6ISf","title":{"id":"title_0VdiXxYJJoSKKTmfK","kind":"film","name":"Salt Meridian","year":2021,"ids":{"tmdb_id":900001,"imdb_id":"tt9000001","tvdb_id":null},"profile_id":"1080p","never_upgrade":false,"follow":false,"removed":false,"needs_pick":false,"tags":["2020s","film"]},"part":{"id":"part_0VdiYHxNEmZX8k20o","title_id":"title_0VdiXxYJJoSKKTmfK","state":"missing","season":null,"number":null,"name":null,"release_dates":{"cinema":"2021-10-01","digital":"2021-12-01","physical":null,"air":null},"absolute":null},"cleared":1}');
INSERT INTO event VALUES('event_0VdiYHyn5eHkEGkQk',49,'2026-12-13T20:46:54Z','part_available','{"name":"part_available","title":{"id":"title_0VdiXxYJJoSKKTmfK","kind":"film","name":"Salt Meridian","year":2021,"ids":{"tmdb_id":900001,"imdb_id":"tt9000001","tvdb_id":null},"profile_id":"1080p","never_upgrade":false,"follow":false,"removed":false,"needs_pick":false,"tags":["2020s","film"]},"part":{"id":"part_0VdiYHxNEmZX8k20o","title_id":"title_0VdiXxYJJoSKKTmfK","state":"missing","season":null,"number":null,"name":null,"release_dates":{"cinema":"2021-10-01","digital":"2021-12-01","physical":null,"air":null},"absolute":null}}');
INSERT INTO event VALUES('event_0VdiYHyn5eHkEGkQl',50,'2026-12-13T20:46:54Z','feed_gap','{"name":"feed_gap","indexer_id":"example","since":"2026-12-13T05:00:00Z","pages":5}');
INSERT INTO event VALUES('event_0VdiYHyo8slRGY0tp',51,'2026-12-13T20:46:54Z','sign_in_hold_cleared','{"name":"sign_in_hold_cleared","by":"user_0VdiXxBmOlyfS6ISf","indexer_id":"example"}');
INSERT INTO event VALUES('event_0VdiYHyo8slRGY0tq',52,'2026-12-13T20:46:54Z','sink_failing','{"name":"sink_failing","kind":"jellyfin_sink","id":"home","reason":"connection refused"}');
INSERT INTO event VALUES('event_0VdiYHyo8slRGY0tr',53,'2026-12-13T20:46:54Z','history_pruned','{"name":"history_pruned","events":3,"jobs":1}');
INSERT INTO event VALUES('event_0VdiYHyo8slRGY0ts',54,'2026-12-13T20:46:54Z','import_finished','{"name":"import_finished","by":"user_0VdiXxBmOlyfS6ISf","films":1,"shows":1,"titles_added":2,"wants_added":1,"titles_set":1,"files_adopted":2,"files_outside":0,"tags_added":1}');
CREATE TABLE sink_cursor (
    -- The Sink's Config kind and id, e.g. `jellyfin_sink` and `home`.
    kind TEXT NOT NULL,
    id TEXT NOT NULL,
    body TEXT NOT NULL CHECK (json_valid(body)),
    PRIMARY KEY (kind, id)
) STRICT;
INSERT INTO sink_cursor VALUES('jellyfin_sink','home','{"kind":"jellyfin_sink","id":"home","cursor":"event_0VdiY1C41oVBeh5bc","failing":null,"failed_at":null,"sent_at":null}');
INSERT INTO sink_cursor VALUES('webhook_sink','hook','{"kind":"webhook_sink","id":"hook","cursor":"event_0VdiXz1ZRV5T6hBpj","failing":null,"failed_at":null,"sent_at":null}');
CREATE TABLE user (
    id TEXT PRIMARY KEY,
    email TEXT NOT NULL UNIQUE,
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;
INSERT INTO user VALUES('user_0VdiXxBmOlyfS6ISf','kept-state@example.com','{"id":"user_0VdiXxBmOlyfS6ISf","email":"kept-state@example.com","display_name":"Keeper","password_hash":"$argon2id$v=19$m=19456,t=2,p=1$imDq5yUut6JfDhKFU0Bx1Q$C21WE+5TUyIA9VoXPu3l7QVn226SsZ4/Ku5AG9jYy7A","new_want_profile_id":null,"added_at":"2026-12-13T20:45:34Z"}');
INSERT INTO user VALUES('user_0VdiXyEmOWSlxx2l0','second@example.com','{"id":"user_0VdiXyEmOWSlxx2l0","email":"second@example.com","display_name":"Second","password_hash":"$argon2id$v=19$m=19456,t=2,p=1$EKrJKyu8J2TNUTlLkxL2Lg$lddDeMLqv4v5EHvHyYwAr+tM1Khfvycy91+A3wTmsNg","new_want_profile_id":null,"added_at":"2026-12-13T20:45:38Z"}');
CREATE TABLE credential (
    id TEXT PRIMARY KEY,
    user_id TEXT NOT NULL REFERENCES user (id) ON DELETE CASCADE,
    kind TEXT NOT NULL CHECK (kind IN ('session', 'token')),
    name TEXT CHECK ((kind = 'token') = (name IS NOT NULL)),
    added_at INTEGER NOT NULL,
    expires_at INTEGER NOT NULL,
    revoked INTEGER NOT NULL DEFAULT 0 CHECK (revoked IN (0, 1))
) STRICT;
INSERT INTO credential VALUES('session_0VdiXxBmOlyfS6ISg','user_0VdiXxBmOlyfS6ISf','session',NULL,1797194734,1799786734,0);
INSERT INTO credential VALUES('token_0VdiYDx42M0USFY4f','user_0VdiXxBmOlyfS6ISf','token','Example agent',1797194799,1828730799,0);
INSERT INTO credential VALUES('token_0VdiYDx5AXSGR9AVR','user_0VdiXxBmOlyfS6ISf','token','Old agent',1797194799,1828730799,1);
INSERT INTO credential VALUES('token_0VeZQ4nLk8sVdRb2T','user_0VdiXxBmOlyfS6ISf','token','Example scraper',1797194799,253402300799,0);
INSERT INTO credential VALUES('token_0VeZQ4nLk8sVdRb2U','user_0VdiXxBmOlyfS6ISf','token','Example scraper with an end',1797194799,4102444800,0);
CREATE TABLE metrics_token (
    id TEXT PRIMARY KEY REFERENCES credential (id) ON DELETE CASCADE
) STRICT;
INSERT INTO metrics_token VALUES('token_0VeZQ4nLk8sVdRb2U');
INSERT INTO credential VALUES('token_0VeZQ4nLk8sVdRb2V','user_0VdiXxBmOlyfS6ISf','token','Example script',1797194799,4102444800,0);
CREATE TABLE token_scope (
    id TEXT NOT NULL REFERENCES credential (id) ON DELETE CASCADE,
    scope TEXT NOT NULL,
    PRIMARY KEY (id, scope)
) STRICT, WITHOUT ROWID;
INSERT INTO token_scope VALUES('token_0VeZQ4nLk8sVdRb2V','read');
INSERT INTO token_scope VALUES('token_0VeZQ4nLk8sVdRb2V','request');
CREATE TABLE job (
    id TEXT PRIMARY KEY,
    title_id TEXT NOT NULL REFERENCES title (id),
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;
INSERT INTO job VALUES('job_0VdiYHxQU2XywSZjz','title_0VdiXxYJJoSKKTmfK','{"id":"job_0VdiYHxQU2XywSZjz","title_id":"title_0VdiXxYJJoSKKTmfK","want_id":"want_0VdiXxYJJoSKKTmfL","stage":"fetch","state":"running","release":{"id":"release_kGSUDO0QiTpoja3P0","indexer_id":"example","name":"Salt.Meridian.2021.1080p.WEB-DL-GRP","link":"http://127.0.0.1:9/download/1?key=⟦access:key⟧","bytes":8000000000,"seeders":40,"peers":3,"published_at":"2026-12-13T05:00:00Z","ids":{"tmdb_id":900001,"imdb_id":"tt9000001","tvdb_id":null},"info_url":"http://127.0.0.1:9/torrents/1","info_hash":"0123456789abcdef0123456789abcdef01234567"},"offered":[{"id":"release_eSOJxyId1tA75oqEt","indexer_id":"example","name":"Salt.Meridian.2021.720p.WEB-DL-GRP","link":"magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567","bytes":null,"seeders":null,"peers":null,"published_at":null,"ids":{"tmdb_id":null,"imdb_id":null,"tvdb_id":null},"info_url":null,"info_hash":null}],"take":"Salt.Meridian.2021.1080p.WEB-DL-GRP","client_download_id":"0123456789abcdef0123456789abcdef01234567","seeding_since":"2026-12-13T05:00:00Z","searches":2,"started_at":"2026-12-13T05:00:00Z","updated_at":"2026-12-13T05:00:00Z","choose_at":"2026-12-13T05:00:00Z","replaced":["media_file_0VdiXxLs7yxtqtXi3"]}');
INSERT INTO job VALUES('job_0VdiYHxQU2XywSZk0','title_0VdiXxLs7yxtqtXi1','{"id":"job_0VdiYHxQU2XywSZk0","title_id":"title_0VdiXxLs7yxtqtXi1","want_id":null,"stage":"search","state":"failed","release":null,"offered":[],"take":null,"client_download_id":null,"seeding_since":null,"searches":1,"started_at":"2026-12-13T05:00:00Z","updated_at":"2026-12-13T05:00:00Z","choose_at":null,"replaced":[]}');
CREATE TABLE job_part (
    job_id TEXT NOT NULL REFERENCES job (id),
    part_id TEXT NOT NULL REFERENCES part (id),
    PRIMARY KEY (job_id, part_id)
) STRICT;
INSERT INTO job_part VALUES('job_0VdiYHxQU2XywSZjz','part_0VdiYHxNEmZX8k20o');
INSERT INTO job_part VALUES('job_0VdiYHxQU2XywSZk0','part_0VdiXxLs7yxtqtXi2');
INSERT INTO job_part VALUES('job_0VdiYHxQU2XywSZk0','part_0VdiXxLtHSS3VGN3m');
CREATE TABLE step_result (
    id TEXT PRIMARY KEY,
    job_id TEXT NOT NULL REFERENCES job (id),
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;
INSERT INTO step_result VALUES('step_result_0VdiYHxRNZ87wngKC','job_0VdiYHxQU2XywSZjz','{"id":"step_result_0VdiYHxRNZ87wngKC","job_id":"job_0VdiYHxQU2XywSZjz","stage":"decide","step":"rule chain","outcome":"accepted","reason":"made up","error_kind":"unavailable","release_name":"Salt.Meridian.2021.1080p.WEB-DL-GRP","detail":{"name":"searched","indexer_ids":["example"],"releases":3,"feed":false},"happened_at":"2026-12-13T20:46:54Z"}');
INSERT INTO step_result VALUES('step_result_0VdiYHxRNZ87wngKD','job_0VdiYHxQU2XywSZjz','{"id":"step_result_0VdiYHxRNZ87wngKD","job_id":"job_0VdiYHxQU2XywSZjz","stage":"decide","step":"rule chain","outcome":"accepted","reason":"made up","error_kind":"unavailable","release_name":"Salt.Meridian.2021.1080p.WEB-DL-GRP","detail":{"name":"judged","indexer_id":"example","level":1,"level_name":"level 1, 1080p","on_target":true,"per_hour":"2.0 GB/h","running_assumed":true,"parts":1,"revision":2,"seeders":40,"size":4000000000,"ruled_out":"rules","rules":[{"rule":"not_refused","verdict":"reject","reason":"refused before"}]},"happened_at":"2026-12-13T20:46:54Z"}');
INSERT INTO step_result VALUES('step_result_0VdiYHxRNZ87wngKE','job_0VdiYHxQU2XywSZjz','{"id":"step_result_0VdiYHxRNZ87wngKE","job_id":"job_0VdiYHxQU2XywSZjz","stage":"decide","step":"rule chain","outcome":"accepted","reason":"made up","error_kind":"unavailable","release_name":"Salt.Meridian.2021.1080p.WEB-DL-GRP","detail":{"name":"chosen","found":3,"distinct":2,"acceptable":1,"level":1,"level_name":"level 1, 1080p","levels":2,"on_target":true,"largest":false,"decided_by":"level"},"happened_at":"2026-12-13T20:46:54Z"}');
INSERT INTO step_result VALUES('step_result_0VdiYHxRNZ87wngKF','job_0VdiYHxQU2XywSZjz','{"id":"step_result_0VdiYHxRNZ87wngKF","job_id":"job_0VdiYHxQU2XywSZjz","stage":"decide","step":"rule chain","outcome":"accepted","reason":"made up","error_kind":"unavailable","release_name":"Salt.Meridian.2021.1080p.WEB-DL-GRP","detail":{"name":"collecting","choose_at":"2026-12-13T05:00:00Z","releases":2,"best":"Salt.Meridian.2021.1080p.BluRay-GRP","level_name":"level 1, 1080p"},"happened_at":"2026-12-13T20:46:54Z"}');
INSERT INTO step_result VALUES('step_result_0VdiYHxRNZ87wngKG','job_0VdiYHxQU2XywSZjz','{"id":"step_result_0VdiYHxRNZ87wngKG","job_id":"job_0VdiYHxQU2XywSZjz","stage":"decide","step":"rule chain","outcome":"accepted","reason":"made up","error_kind":"unavailable","release_name":"Salt.Meridian.2021.1080p.WEB-DL-GRP","detail":{"name":"missed","missed":{"job_id":"job_0VdiYHxQU2XywSZjz","part_ids":["part_0VdiYHxNEmZX8k20o"],"profile_id":"1080p","releases":3,"asked":1,"causes":[{"ruled_out":"rules","rule":"not_refused","releases":1}],"best":{"release_name":"Salt.Meridian.2021.480p-GRP","quality":{"source":"web_dl","resolution":"1080p","modifier":null,"codec":null,"hdr":null,"audio":null,"size":4000000000},"ruled_out":"no_level","rule":"level","reason":"meets no Level","lacked":"1080p"},"unsearched":["alpha"]}},"happened_at":"2026-12-13T20:46:54Z"}');
INSERT INTO step_result VALUES('step_result_0VdiYHxRNZ87wngKH','job_0VdiYHxQU2XywSZjz','{"id":"step_result_0VdiYHxRNZ87wngKH","job_id":"job_0VdiYHxQU2XywSZjz","stage":"decide","step":"rule chain","outcome":"accepted","reason":"made up","error_kind":"unavailable","release_name":"Salt.Meridian.2021.1080p.WEB-DL-GRP","detail":{"name":"needs_help","release_names":["Salt.Meridian.2021.2160p-GRP"]},"happened_at":"2026-12-13T20:46:54Z"}');
INSERT INTO step_result VALUES('step_result_0VdiYHxRNZ87wngKI','job_0VdiYHxQU2XywSZk0','{"id":"step_result_0VdiYHxRNZ87wngKI","job_id":"job_0VdiYHxQU2XywSZk0","stage":"search","step":"indexer example","outcome":"ok","reason":"0 found","happened_at":"2026-12-13T20:46:54Z"}');
CREATE TABLE match_attempt (
    title_id TEXT PRIMARY KEY,
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;
INSERT INTO match_attempt VALUES('title_0VdiXxKILCbPcajs5','{"title_id":"title_0VdiXxKILCbPcajs5","attempts":1,"reason":"unavailable: no TMDB API key is set","candidates":[],"not_found":false,"attempted_at":"2026-12-13T20:45:35Z","refused_until":null}');
INSERT INTO match_attempt VALUES('title_0VdiXxKILCbPcajs8','{"title_id":"title_0VdiXxKILCbPcajs8","attempts":1,"reason":"unavailable: no TMDB API key is set","candidates":[],"not_found":false,"attempted_at":"2026-12-13T20:45:35Z","refused_until":null}');
INSERT INTO match_attempt VALUES('title_0VdiXxLs7yxtqtXi1','{"title_id":"title_0VdiXxLs7yxtqtXi1","attempts":1,"reason":"unavailable: no TMDB API key is set","candidates":[],"not_found":false,"attempted_at":"2026-12-13T20:45:35Z","refused_until":null}');
INSERT INTO match_attempt VALUES('title_0VdiXxULMGLGwXyL0','{"title_id":"title_0VdiXxULMGLGwXyL0","attempts":1,"reason":"unavailable: no TMDB API key is set","candidates":[],"not_found":false,"attempted_at":"2026-12-13T20:45:36Z","refused_until":null}');
INSERT INTO match_attempt VALUES('title_0VdiXxYJJoSKKTmfK','{"title_id":"title_0VdiXxYJJoSKKTmfK","attempts":1,"reason":"unavailable: no TMDB API key is set","candidates":[],"not_found":false,"attempted_at":"2026-12-13T20:45:50Z","refused_until":null}');
CREATE TABLE refusal (
    id TEXT PRIMARY KEY,
    part_id TEXT NOT NULL REFERENCES part (id),
    job_id TEXT NOT NULL REFERENCES job (id),
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;
INSERT INTO refusal VALUES('refusal_0VdiYHxRNZ87wngKJ','part_0VdiYHxNEmZX8k20o','job_0VdiYHxQU2XywSZjz','{"id":"refusal_0VdiYHxRNZ87wngKJ","part_id":"part_0VdiYHxNEmZX8k20o","job_id":"job_0VdiYHxQU2XywSZjz","release_id":"release_5a72Vf5lWH4qVdZvs","release_name":"Salt.Meridian.2021.2160p-GRP","client_download_id":"0123456789abcdef0123456789abcdef01234567","reason":"the download stalled","refused_at":"2026-12-13T20:46:54Z"}');
CREATE TABLE feed (
    indexer_id TEXT PRIMARY KEY,
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;
INSERT INTO feed VALUES('example','{"indexer_id":"example","row":{"cursor":null,"polled_at":"2026-12-13T20:45:43Z","error":"127.0.0.1:9: error sending request: client error (Connect): tcp connect error: Connection refused (os error 61)","succeeded_at":null,"seen":0,"matched":0,"dropped":{},"gap_opened_at":null},"failing":null,"failed_at":null,"failing_cause":null}');
CREATE TABLE release_seen (
    release_id TEXT PRIMARY KEY,
    seen_at TEXT NOT NULL
) STRICT;
INSERT INTO release_seen VALUES('release_kGSUDO0QiTpoja3P0','2026-12-13T05:00:00Z');
CREATE TABLE feed_release (
    release_id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    seen_at TEXT NOT NULL,
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;
INSERT INTO feed_release VALUES('release_oOsWKWA5bP0KS12tc','saltmeridian20211080pbluraygrp','2026-12-13T05:00:00Z','{"id":"release_oOsWKWA5bP0KS12tc","indexer_id":"example","name":"Salt.Meridian.2021.1080p.BluRay-GRP","link":"http://127.0.0.1:9/download/1?key=⟦access:key⟧","bytes":8000000000,"seeders":40,"peers":3,"published_at":"2026-12-13T05:00:00Z","ids":{"tmdb_id":900001,"imdb_id":"tt9000001","tvdb_id":null},"info_url":"http://127.0.0.1:9/torrents/1","info_hash":"0123456789abcdef0123456789abcdef01234567"}');
CREATE TABLE collected_release (
    part_id TEXT NOT NULL REFERENCES part (id),
    release_id TEXT NOT NULL,
    body TEXT NOT NULL CHECK (json_valid(body)),
    PRIMARY KEY (part_id, release_id)
) STRICT;
INSERT INTO collected_release VALUES('part_0VdiYHxNEmZX8k20o','release_oOsWKWA5bP0KS12tc','{"part_id":"part_0VdiYHxNEmZX8k20o","release":{"id":"release_oOsWKWA5bP0KS12tc","indexer_id":"example","name":"Salt.Meridian.2021.1080p.BluRay-GRP","link":"http://127.0.0.1:9/download/1?key=⟦access:key⟧","bytes":8000000000,"seeders":40,"peers":3,"published_at":"2026-12-13T05:00:00Z","ids":{"tmdb_id":900001,"imdb_id":"tt9000001","tvdb_id":null},"info_url":"http://127.0.0.1:9/torrents/1","info_hash":"0123456789abcdef0123456789abcdef01234567"},"published_at":"2026-12-13T05:00:00Z","level":0,"on_target":true,"distance":1000000,"bytes_per_hour":4000000000,"quality":{"source":"web_dl","resolution":"1080p","modifier":null,"codec":null,"hdr":null,"audio":null,"size":4000000000}}');
INSERT INTO collected_release VALUES('part_0VdiYHxNEmZX8k20o','release_9aAVeFixxequuLj23','{"part_id":"part_0VdiYHxNEmZX8k20o","release":{"id":"release_9aAVeFixxequuLj23","indexer_id":"example","name":"Salt.Meridian.2021.720p.HDTV-GRP","link":"magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567","bytes":null,"seeders":null,"peers":null,"published_at":null,"ids":{"tmdb_id":null,"imdb_id":null,"tvdb_id":null},"info_url":null,"info_hash":null},"published_at":"2026-12-13T05:00:00Z","level":1,"on_target":false,"distance":null,"bytes_per_hour":null,"quality":{"source":null,"resolution":null,"modifier":null,"codec":null,"hdr":null,"audio":null,"size":null}}');
CREATE TABLE placing (
    -- Bytes: a path need not be UTF-8.
    path BLOB PRIMARY KEY,
    -- The id in the placing file's name: a Job's, or a fresh one for `place_file`, which has
    -- no Job; hence no foreign key.
    job_id TEXT NOT NULL
) STRICT;
INSERT INTO placing VALUES(x'2f746d702f626f776572626972642d6b6570742d73746174652f6c6962726172792f6d6f766965732f53616c74204d6572696469616e202832303231292f2e53616c742e4d6572696469616e2e323032312e31303830702e5745422d444c2d4752502e6d6b762e626f776572626972642d6a6f625f30566469594878515532587977535a6a7a','job_0VdiYHxQU2XywSZjz');
CREATE TABLE media_file (
    id TEXT PRIMARY KEY,
    part_id TEXT NOT NULL REFERENCES part (id),
    media_path_id TEXT NOT NULL,
    path TEXT NOT NULL,
    body TEXT NOT NULL CHECK (json_valid(body)),
    UNIQUE (media_path_id, path, part_id)
) STRICT;
INSERT INTO media_file VALUES('media_file_0VdiXxKILCbPcajs4','part_0VdiXxKH7oSf2u4qy','movies','Night Ferry (2003)/Night.Ferry.2003.720p.HDTV.x264-GRP.mkv','{"id":"media_file_0VdiXxKILCbPcajs4","part_id":"part_0VdiXxKH7oSf2u4qy","media_path_id":"movies","path":"Night Ferry (2003)/Night.Ferry.2003.720p.HDTV.x264-GRP.mkv","bytes":0,"quality":{"source":"tv","resolution":"720p","modifier":null,"codec":"h264","hdr":null,"audio":null,"size":null},"revision":{"version":1,"repack":false},"unchecked":null,"added_at":"2026-12-13T20:45:35Z","piece":null}');
INSERT INTO media_file VALUES('media_file_0VdiXxKILCbPcajs7','part_0VdiXxKILCbPcajs6','movies','Paper Lanterns (2016)/Paper.Lanterns.2016.2160p.WEB-DL.DDP5.1.HDR.H.265-GRP.mkv','{"id":"media_file_0VdiXxKILCbPcajs7","part_id":"part_0VdiXxKILCbPcajs6","media_path_id":"movies","path":"Paper Lanterns (2016)/Paper.Lanterns.2016.2160p.WEB-DL.DDP5.1.HDR.H.265-GRP.mkv","bytes":0,"quality":{"source":"web_dl","resolution":"2160p","modifier":null,"codec":"h265","hdr":"hdr10","audio":"eac3","size":null},"revision":{"version":1,"repack":false},"unchecked":null,"added_at":"2026-12-13T20:45:35Z","piece":null}');
INSERT INTO media_file VALUES('media_file_0VdiXxKILCbPcajsA','part_0VdiXxKILCbPcajs9','movies','The Quiet Orchard (1995)/The.Quiet.Orchard.1995.1080p.BluRay.x264-GRP.mkv','{"id":"media_file_0VdiXxKILCbPcajsA","part_id":"part_0VdiXxKILCbPcajs9","media_path_id":"movies","path":"The Quiet Orchard (1995)/The.Quiet.Orchard.1995.1080p.BluRay.x264-GRP.mkv","bytes":0,"quality":{"source":"blu_ray","resolution":"1080p","modifier":null,"codec":"h264","hdr":null,"audio":null,"size":null},"revision":{"version":1,"repack":false},"unchecked":null,"added_at":"2026-12-13T20:45:35Z","piece":null}');
INSERT INTO media_file VALUES('media_file_0VdiXxLs7yxtqtXi3','part_0VdiXxLs7yxtqtXi2','series','Glass Harbour/Season 01/Glass.Harbour.S01E01.1080p.WEB-DL.DDP5.1.H.264-GRP.mkv','{"id":"media_file_0VdiXxLs7yxtqtXi3","part_id":"part_0VdiXxLs7yxtqtXi2","media_path_id":"series","path":"Glass Harbour/Season 01/Glass.Harbour.S01E01.1080p.WEB-DL.DDP5.1.H.264-GRP.mkv","bytes":0,"quality":{"source":"web_dl","resolution":"1080p","modifier":null,"codec":"h264","hdr":null,"audio":"eac3","size":null},"revision":{"version":1,"repack":false},"unchecked":null,"added_at":"2026-12-13T20:45:35Z","piece":null}');
INSERT INTO media_file VALUES('media_file_0VdiXxLtHSS3VGN3n','part_0VdiXxLtHSS3VGN3m','series','Glass Harbour/Season 01/Glass.Harbour.S01E02.1080p.WEB-DL.DDP5.1.H.264-GRP.mkv','{"id":"media_file_0VdiXxLtHSS3VGN3n","part_id":"part_0VdiXxLtHSS3VGN3m","media_path_id":"series","path":"Glass Harbour/Season 01/Glass.Harbour.S01E02.1080p.WEB-DL.DDP5.1.H.264-GRP.mkv","bytes":0,"quality":{"source":"web_dl","resolution":"1080p","modifier":null,"codec":"h264","hdr":null,"audio":"eac3","size":null},"revision":{"version":1,"repack":false},"unchecked":null,"added_at":"2026-12-13T20:45:35Z","piece":null}');
INSERT INTO media_file VALUES('media_file_0VdiXxUMGd5SbM9KT','part_0VdiXxUMGd5SbM9KS','movies','clip.mkv','{"id":"media_file_0VdiXxUMGd5SbM9KT","part_id":"part_0VdiXxUMGd5SbM9KS","media_path_id":"movies","path":"clip.mkv","bytes":0,"quality":{"source":null,"resolution":null,"modifier":null,"codec":null,"hdr":null,"audio":null,"size":null},"revision":{"version":1,"repack":false},"unchecked":null,"added_at":"2026-12-13T20:45:35Z","piece":null}');
CREATE TABLE library_unmatched (
    media_path_id TEXT NOT NULL,
    path TEXT NOT NULL,
    body TEXT NOT NULL CHECK (json_valid(body)),
    PRIMARY KEY (media_path_id, path)
) STRICT;
INSERT INTO library_unmatched VALUES('movies','notes.mkv','{"media_path_id":"movies","path":"notes.mkv","reason":"no_year"}');
CREATE TABLE library_last_scan (
    media_path_id TEXT PRIMARY KEY,
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;
INSERT INTO library_last_scan VALUES('movies','{"at":"2026-12-13T20:45:35Z","adopted":0,"known":3,"unmatched":3,"gone":0,"seconds":0.089745458,"path":"/tmp/bowerbird-kept-state/library/movies"}');
INSERT INTO library_last_scan VALUES('series','{"at":"2026-12-13T20:45:35Z","adopted":0,"known":2,"unmatched":0,"gone":0,"seconds":0.029556917,"path":"/tmp/bowerbird-kept-state/library/series"}');
INSERT INTO library_last_scan VALUES('standup','{"at":"2026-12-13T20:45:35Z","adopted":0,"known":0,"unmatched":0,"gone":0,"seconds":0.001325667,"path":"/tmp/bowerbird-kept-state/library/standup"}');
CREATE TABLE library_scan_refusal (
    media_path_id TEXT PRIMARY KEY,
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;
INSERT INTO library_scan_refusal VALUES('standup','{"path":"/tmp/bowerbird-kept-state/library/standup","at":"2026-12-13T20:46:06Z","cause":"missing","reason":"the folder is not there","hint":"mount it, or change the Media path","gone":0,"recorded":0,"max_gone_percent":0}');
CREATE TABLE library_ignored (
    media_path_id TEXT NOT NULL,
    path TEXT NOT NULL,
    ignored_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now')),
    PRIMARY KEY (media_path_id, path)
) STRICT;
INSERT INTO library_ignored VALUES('movies','trailer.mkv','2026-12-13T20:45:35Z');
CREATE TABLE in_flight (
    media_path_id TEXT NOT NULL,
    path TEXT NOT NULL,
    job_id TEXT NOT NULL,
    PRIMARY KEY (media_path_id, path)
) STRICT;
INSERT INTO in_flight VALUES('movies','Salt Meridian (2021)/Salt.Meridian.2021.1080p.WEB-DL-GRP.mkv','job_0VdiYHxQU2XywSZjz');
CREATE TABLE media_path_storage (
    media_path_id TEXT PRIMARY KEY,
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;
INSERT INTO media_path_storage VALUES('movies','{"media_path_id":"movies","path":"/tmp/bowerbird-kept-state/library/movies","found":{"filesystem":"unknown","methods":["hardlink","copy"],"fell_back":[{"method":"block_share","error":"copy_file_range is Linux-only"},{"method":"reflink","error":"FICLONE is Linux-only"}],"read_only":false},"probed_at":"2026-12-13T20:45:50Z"}');
INSERT INTO media_path_storage VALUES('series','{"media_path_id":"series","path":"/tmp/bowerbird-kept-state/library/series","found":{"filesystem":"unknown","methods":["hardlink","copy"],"fell_back":[{"method":"block_share","error":"copy_file_range is Linux-only"},{"method":"reflink","error":"FICLONE is Linux-only"}],"read_only":false},"probed_at":"2026-12-13T20:45:50Z"}');
INSERT INTO media_path_storage VALUES('standup','{"media_path_id":"standup","path":"/tmp/bowerbird-kept-state/library/standup","found":{"filesystem":"unknown","methods":["hardlink","copy"],"fell_back":[{"method":"block_share","error":"copy_file_range is Linux-only"},{"method":"reflink","error":"FICLONE is Linux-only"}],"read_only":false},"probed_at":"2026-12-13T20:45:50Z"}');
CREATE TABLE schedule (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL UNIQUE,
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;
INSERT INTO schedule VALUES('schedule_0VdiXwsR4M03zYMwF','feed_poll','{"id":"schedule_0VdiXwsR4M03zYMwF","name":"feed_poll","on":true,"when":{"every":15,"unit":"minutes"},"next_run_at":"2026-12-13T21:00:33Z"}');
INSERT INTO schedule VALUES('schedule_0VdiXwsR4M03zYMwG','missing_search','{"id":"schedule_0VdiXwsR4M03zYMwG","name":"missing_search","on":true,"when":{"every":1,"unit":"days"},"next_run_at":"2026-12-14T20:45:33Z"}');
INSERT INTO schedule VALUES('schedule_0VdiXwsR4M03zYMwH','library_scan','{"id":"schedule_0VdiXwsR4M03zYMwH","name":"library_scan","on":true,"when":{"every":7,"unit":"hours"},"next_run_at":"2026-12-14T03:45:40Z"}');
INSERT INTO schedule VALUES('schedule_0VdiXwsR4M03zYMwI','title_refresh','{"id":"schedule_0VdiXwsR4M03zYMwI","name":"title_refresh","on":true,"when":{"every":1,"unit":"days"},"next_run_at":"2026-12-14T20:45:33Z"}');
INSERT INTO schedule VALUES('schedule_0VdiXwsR4M03zYMwJ','retention','{"id":"schedule_0VdiXwsR4M03zYMwJ","name":"retention","on":true,"when":{"every":1,"unit":"days"},"next_run_at":"2026-12-14T20:45:33Z"}');
CREATE TABLE schedule_run (
    id TEXT PRIMARY KEY,
    schedule_id TEXT NOT NULL REFERENCES schedule (id),
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;
INSERT INTO schedule_run VALUES('schedule_run_0VdiXwsSBSxprRjSD','schedule_0VdiXwsR4M03zYMwF','{"id":"schedule_run_0VdiXwsSBSxprRjSD","schedule_id":"schedule_0VdiXwsR4M03zYMwF","started_at":"2026-12-13T20:45:33Z","finished_at":"2026-12-13T20:45:33Z","failed":false,"outcome":"no Feed","by":null}');
INSERT INTO schedule_run VALUES('schedule_run_0VdiXwsSBSxprRjSF','schedule_0VdiXwsR4M03zYMwG','{"id":"schedule_run_0VdiXwsSBSxprRjSF","schedule_id":"schedule_0VdiXwsR4M03zYMwG","started_at":"2026-12-13T20:45:33Z","finished_at":"2026-12-13T20:45:33Z","failed":false,"outcome":"no Indexer","by":null}');
INSERT INTO schedule_run VALUES('schedule_run_0VdiXwsT6KxwwWJEU','schedule_0VdiXwsR4M03zYMwH','{"id":"schedule_run_0VdiXwsT6KxwwWJEU","schedule_id":"schedule_0VdiXwsR4M03zYMwH","started_at":"2026-12-13T20:45:33Z","finished_at":"2026-12-13T20:45:33Z","failed":false,"outcome":"no Media path","by":null}');
INSERT INTO schedule_run VALUES('schedule_run_0VdiXwsT6KxwwWJEV','schedule_0VdiXwsR4M03zYMwI','{"id":"schedule_run_0VdiXwsT6KxwwWJEV","schedule_id":"schedule_0VdiXwsR4M03zYMwI","started_at":"2026-12-13T20:45:33Z","finished_at":"2026-12-13T20:45:33Z","failed":false,"outcome":"0 followed shows","by":null}');
INSERT INTO schedule_run VALUES('schedule_run_0VdiXwsT6KxwwWJEW','schedule_0VdiXwsR4M03zYMwJ','{"id":"schedule_run_0VdiXwsT6KxwwWJEW","schedule_id":"schedule_0VdiXwsR4M03zYMwJ","started_at":"2026-12-13T20:45:33Z","finished_at":"2026-12-13T20:45:33Z","failed":false,"outcome":"0 Events and 0 Jobs pruned","by":null}');
INSERT INTO schedule_run VALUES('schedule_run_0VdiXzJfHGylnT6tf','schedule_0VdiXwsR4M03zYMwG','{"id":"schedule_run_0VdiXzJfHGylnT6tf","schedule_id":"schedule_0VdiXwsR4M03zYMwG","started_at":"2026-12-13T20:45:42Z","finished_at":"2026-12-13T20:45:42Z","failed":false,"outcome":"0 missing Parts","by":"user_0VdiXxBmOlyfS6ISf"}');
INSERT INTO schedule_run VALUES('schedule_run_0VdiXzSvFlgMIGnst','schedule_0VdiXwsR4M03zYMwF','{"id":"schedule_run_0VdiXzSvFlgMIGnst","schedule_id":"schedule_0VdiXwsR4M03zYMwF","started_at":"2026-12-13T20:45:43Z","finished_at":"2026-12-13T20:45:43Z","failed":true,"outcome":"1 Feed failed","by":"user_0VdiXxBmOlyfS6ISf"}');
CREATE TABLE onboarding_skipped (
    id INTEGER PRIMARY KEY CHECK (id = 1)
) STRICT;
INSERT INTO onboarding_skipped VALUES(1);
CREATE TABLE onboarding_begun (
    id INTEGER PRIMARY KEY CHECK (id = 1)
) STRICT;
INSERT INTO onboarding_begun VALUES(1);
CREATE TABLE onboarding_profiles_answered (
    id INTEGER PRIMARY KEY CHECK (id = 1)
) STRICT;
INSERT INTO onboarding_profiles_answered VALUES(1);
CREATE TABLE indexer_rate_limit (
    indexer_id TEXT PRIMARY KEY,
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;
INSERT INTO indexer_rate_limit VALUES('example','{"indexer_id":"example","state":{"due_at":"2026-12-13T20:46:20Z","paused_until":null,"quota_day":"2026-12-13","quota_used":6}}');
CREATE TABLE indexer_sign_in_hold (
    indexer_id TEXT PRIMARY KEY,
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;
INSERT INTO indexer_sign_in_hold VALUES('example','{"indexer_id":"example","since":"2026-12-13T05:00:00Z","why":"refused","challenge":false,"kind":"unauthenticated","message":"wrong user name or password","hint":"check the Indexer''s username and password","failing":null,"access":"$argon2id$v=19$m=19456,t=2,p=1$9c/tHeZH/QbUyKXfW1PLFA$Zi2pcMVPZIXerBxJ+c2AtxKLtmnLsemtnLkxO6R91XU"}');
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
CREATE INDEX feed_release_name ON feed_release (name);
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
INSERT INTO event VALUES('event_0VdiYLLOHGi3c6o9b',56,'2026-12-13T20:47:07Z','user_added','{"name":"user_added","by":"user_0VdiXxBmOlyfS6ISf","user_id":"user_0VdiYLLOHGi3c6o9a","user":"fourth@example.com"}');
INSERT INTO event VALUES('event_0VdiYMF6G3bU36WMS',58,'2026-12-13T20:47:10Z','user_changed','{"name":"user_changed","by":"user_0VdiXxBmOlyfS6ISf","user_id":"user_0VdiXxBmOlyfS6ISf","user":"kept-state@example.com","display_name":"Keeper of rows","password":false}');
INSERT INTO event VALUES('event_0VdiYN1MK0NKRcAb6',61,'2026-12-13T20:47:13Z','user_removed','{"name":"user_removed","by":"user_0VdiXxBmOlyfS6ISf","user_id":"user_0VdiYN0rTx8tTTf1e","user_name":"Fifth"}');
INSERT INTO event VALUES('event_0VdiYNfO4V70DjeOE',63,'2026-12-13T20:47:16Z','library_unignored','{"name":"library_unignored","by":"user_0VdiXxBmOlyfS6ISf","media_path_id":"movies","path":"trailer.mkv"}');
INSERT INTO event VALUES('event_0VdjGh5W7mKFEOCXY',64,'2026-12-13T20:47:16Z','download_replaced','{"name":"download_replaced","job_id":"job_0VdiYHxQU2XywSZjz","title":{"id":"title_0VdiXxLs7yxtqtXi1","kind":"show","name":"Glass Harbour","year":null,"ids":{"tmdb_id":null,"imdb_id":null,"tvdb_id":null},"profile_id":"1080p","never_upgrade":false,"follow":true,"removed":false,"needs_pick":false,"tags":["show"]},"want_id":null,"parts":[{"id":"part_0VdiXxLs7yxtqtXi2","title_id":"title_0VdiXxLs7yxtqtXi1","state":"available","season":1,"number":1,"name":null,"release_dates":{"cinema":null,"digital":null,"physical":null,"air":null},"absolute":null},{"id":"part_0VdiXxLtHSS3VGN3m","title_id":"title_0VdiXxLs7yxtqtXi1","state":"available","season":1,"number":2,"name":null,"release_dates":{"cinema":null,"digital":null,"physical":null,"air":null},"absolute":null}],"release_id":"release_kGSUDO0QiTpoja3P0","release_name":"Glass.Harbour.S01.1080p.WEB-DL-GRP","reason":"did not start in 25 hours","cause":"not_started","replacement":"Glass.Harbour.S01.720p.WEB-DL-GRP"}');
INSERT INTO event VALUES('event_0VdmV2s9Qk3RtYbZa',65,'2026-12-14T10:00:00Z','release_shadowed','{"name":"release_shadowed","job_id":"job_0VdiYHxQU2XywSZjz","title":{"id":"title_0VdiXxYJJoSKKTmfK","kind":"film","name":"Salt Meridian","year":2021,"ids":{"tmdb_id":900001,"imdb_id":"tt9000001","tvdb_id":null},"profile_id":"1080p","never_upgrade":false,"follow":false,"removed":false,"needs_pick":false,"tags":["2020s","film"]},"want_id":"want_0VdiXxYJJoSKKTmfL","parts":[{"id":"part_0VdiYHxNEmZX8k20o","title_id":"title_0VdiXxYJJoSKKTmfK","state":"missing","season":null,"number":null,"name":null,"release_dates":{"cinema":"2021-10-01","digital":"2021-12-01","physical":null,"air":null},"absolute":null}],"release_id":"release_kGSUDO0QiTpoja3P0","release_name":"Salt.Meridian.2021.1080p.WEB-DL-GRP","indexer_id":"example","level_name":"level 1, 1080p","quality":{"source":"web_dl","resolution":"1080p","modifier":null,"codec":null,"hdr":null,"audio":null,"size":8000000000},"size":8000000000,"replaces":null}');
CREATE TABLE compare_record (
    source TEXT NOT NULL,
    id INTEGER NOT NULL,
    body TEXT NOT NULL CHECK (json_valid(body)),
    PRIMARY KEY (source, id)
) STRICT;
INSERT INTO compare_record VALUES('sonarr',101,'{"kind":"grabbed","at":"2026-12-10T08:00:00Z","release_name":"Quiet.Harbour.S02E01.1080p.WEB-DL.DDP5.1.H.264-GRP","quality":"WEBDL-1080p","part":{"kind":"episode","tvdb_id":70001,"season":2,"number":1},"indexer":"Example Tracker (Prowlarr)","guid":"https://tracker.example/torrents.php?id=5001&torrentid=60001","download_url":"http://prowlarr.example:9696/1/download?apikey=REDACTED&link=bWFkZS11cA&file=Quiet.Harbour.S02E01","info_url":"https://tracker.example/torrents.php?id=5001","download_id":"DOWNLOAD000000000000000000000000000000A1"}');
INSERT INTO compare_record VALUES('radarr',201,'{"kind":"grabbed","at":"2026-12-12T10:40:00Z","release_name":"Paper.Lanterns.2025.2160p.WEB-DL.DDP5.1.HDR.H.265-GRP","quality":"WEBDL-2160p","part":{"kind":"film","tmdb_id":910101},"indexer":"Other Tracker","guid":"https://other.example/details.php?id=777","download_url":"https://other.example/download.php?id=777&passkey=REDACTED","info_url":"https://other.example/details.php?id=777","download_id":"DOWNLOAD000000000000000000000000000000B1"}');
CREATE TABLE compare_read (
    source TEXT PRIMARY KEY,
    read_to TEXT NOT NULL
) STRICT;
INSERT INTO compare_read VALUES('sonarr','2026-12-10T08:30:00Z');
INSERT INTO compare_read VALUES('radarr','2026-12-12T11:05:00Z');
CREATE TABLE compare_last_read (
    source TEXT PRIMARY KEY,
    read_at TEXT NOT NULL
) STRICT;
INSERT INTO compare_last_read VALUES('sonarr','2026-12-12T11:15:00Z');
INSERT INTO compare_last_read VALUES('radarr','2026-12-12T11:15:00Z');
CREATE TABLE compare_cutoff (
    source TEXT NOT NULL,
    part TEXT NOT NULL,
    met INTEGER NOT NULL,
    PRIMARY KEY (source, part)
) STRICT;
INSERT INTO compare_cutoff VALUES('radarr','{"kind":"film","tmdb_id":910001}',1);
CREATE TABLE compare_cutoff_read (
    source TEXT PRIMARY KEY,
    read_at TEXT NOT NULL
) STRICT;
INSERT INTO compare_cutoff_read VALUES('radarr','2026-12-12T11:00:00Z');
CREATE TABLE compare_began (
    source TEXT PRIMARY KEY,
    began_at TEXT NOT NULL
) STRICT;
INSERT INTO compare_began VALUES('sonarr','2026-12-10T07:00:00Z');
INSERT INTO compare_began VALUES('radarr','2026-12-12T10:00:00Z');
CREATE TABLE compare_from (
    source TEXT PRIMARY KEY,
    compared_from TEXT NOT NULL
) STRICT;
INSERT INTO compare_from VALUES('sonarr','2026-12-10T07:00:00Z');
INSERT INTO compare_from VALUES('radarr','2026-12-12T10:00:00Z');
CREATE TABLE import_profile (
    source TEXT NOT NULL,
    name TEXT NOT NULL,
    profile_id TEXT NOT NULL,
    PRIMARY KEY (source, name)
) STRICT;
INSERT INTO import_profile VALUES('radarr','Kept As It Is','kept-hd');
CREATE TABLE import_root_folder (
    source TEXT NOT NULL,
    folder TEXT NOT NULL,
    media_path_id TEXT NOT NULL,
    PRIMARY KEY (source, folder)
) STRICT;
INSERT INTO import_root_folder VALUES('radarr','/data/movies','standup');
CREATE TABLE import_unseen_folder (
    source TEXT NOT NULL,
    folder TEXT NOT NULL,
    inside TEXT,
    PRIMARY KEY (source, folder)
) STRICT;
INSERT INTO import_unseen_folder VALUES('radarr','/data/movies','specials');
CREATE TABLE import_found (
    source TEXT PRIMARY KEY,
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;
INSERT INTO import_found VALUES('radarr','{"titles":2,"files":2,"wanted":2,"locked":0,"root_folders":[{"path":"/data/old","titles":2,"media_path_id":null}],"profiles":[{"name":"Kept As It Is","titles":2,"profile_id":"any"}]}');
CREATE TABLE import_offered (
    source TEXT PRIMARY KEY,
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;
INSERT INTO import_offered VALUES('radarr','{"client":{"url":"http://127.0.0.1:9","username":"kept"},"trackers":[{"name":"Tin Harbour","url":"http://127.0.0.1:9/torznab","path":"api","has_key":true}]}');
CREATE TABLE import_waiting (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;
INSERT INTO import_waiting VALUES(1,'{"sources":[{"source":"radarr","profiles":{"4":{"name":"Kept As It Is","titles":2,"profile_id":"kept-hd"}}},{"source":"sonarr","profiles":{}}],"profile_id":"kept-hd","by":"user_0VdiXxBmOlyfS6ISf","typed":[{"source":"radarr","folder":"/data/old","path":"/films/old"}]}');
CREATE TABLE import_waiting_item (
    source TEXT NOT NULL,
    position INTEGER NOT NULL,
    body TEXT NOT NULL CHECK (json_valid(body)),
    PRIMARY KEY (source, position)
) STRICT;
INSERT INTO import_waiting_item VALUES('radarr',0,'{"kind":"film","name":"Tin Lanterns","year":2001,"ids":{"tmdb_id":901,"imdb_id":null,"tvdb_id":null},"monitored":true,"show":null,"files":[{"path":"/data/old/Tin Lanterns (2001)/film.mkv","bytes":7,"episodes":[],"cutoff_met":null}],"tags":[],"root_folder":"/data/old","folder":"/data/old/Tin Lanterns (2001)","media_path_id":null,"quality_profile":4}');
INSERT INTO import_waiting_item VALUES('radarr',1,'{"kind":"film","name":"Amber Quay","year":2004,"ids":{"tmdb_id":902,"imdb_id":null,"tvdb_id":null},"monitored":true,"show":null,"files":[{"path":"/data/old/Amber Quay (2004)/film.mkv","bytes":7,"episodes":[],"cutoff_met":null}],"tags":[],"root_folder":"/data/old","folder":"/data/old/Amber Quay (2004)","media_path_id":null,"quality_profile":4}');
INSERT INTO import_waiting_item VALUES('sonarr',0,'{"kind":"show","name":"Glass Harbour","year":2020,"ids":{"tmdb_id":null,"imdb_id":null,"tvdb_id":903},"monitored":true,"show":{"seasons":[{"number":1,"monitored":true,"episodes":[{"number":1,"monitored":true,"has_file":true}]}],"follow":true,"ended":false},"files":[{"path":"/data/tv/Glass Harbour/S01E01.mkv","bytes":7,"episodes":[{"season":1,"number":1}],"cutoff_met":true}],"tags":["kids"],"root_folder":"/data/tv","folder":"/data/tv/Glass Harbour","media_path_id":null,"quality_profile":null}');
CREATE TABLE import_title (
    source TEXT NOT NULL,
    external_id INTEGER NOT NULL,
    path TEXT,
    PRIMARY KEY (source, external_id)
) STRICT;
INSERT INTO import_title VALUES('radarr',603,'/data/movies/Paper Lanterns (2019)');
CREATE TABLE compare_search (
    source TEXT NOT NULL,
    id INTEGER NOT NULL,
    body TEXT NOT NULL CHECK (json_valid(body)),
    PRIMARY KEY (source, id)
) STRICT;
INSERT INTO compare_search VALUES('radarr',201,'{"at":"2026-12-12T10:45:00Z","took":"Paper.Lanterns.2025.2160p.BluRay.REMUX.HEVC-OURS","seen":false,"their_ruled_out":null}');
INSERT INTO title VALUES('title_0VdnWzY06GbcxVzqz','{"id":"title_0VdnWzY06GbcxVzqz","kind":"film","name":"Lantern Harbor","year":2022,"ids":{"tmdb_id":null,"imdb_id":null,"tvdb_id":null},"poster":null,"aliases":[],"show_type":null,"status":null,"profile_id":"4k-preferred","never_upgrade":false,"picked_media_path_id":null,"removed_at":null,"needs_pick":false,"metadata_at":null,"tags":{"2020s":"classifier","film":"classifier"}}');
INSERT INTO title VALUES('title_0VdnWzY1RwjrvOwBl','{"id":"title_0VdnWzY1RwjrvOwBl","kind":"film","name":"Quiet Meadow","year":2019,"ids":{"tmdb_id":null,"imdb_id":null,"tvdb_id":null},"poster":null,"aliases":[],"show_type":null,"status":null,"profile_id":"1080p","never_upgrade":false,"picked_media_path_id":null,"removed_at":null,"needs_pick":false,"metadata_at":null,"tags":{"2010s":"classifier","film":"classifier"}}');
INSERT INTO title VALUES('title_0VdnWzY462NJ9aJgq','{"id":"title_0VdnWzY462NJ9aJgq","kind":"film","name":"Ember Road","year":2018,"ids":{"tmdb_id":null,"imdb_id":null,"tvdb_id":null},"poster":null,"aliases":[],"show_type":null,"status":null,"profile_id":"1080p","never_upgrade":false,"picked_media_path_id":null,"removed_at":null,"needs_pick":false,"metadata_at":null,"tags":{"2010s":"classifier","film":"classifier"}}');
INSERT INTO want VALUES('want_0VdnWzY06GbcxVzr0','title_0VdnWzY06GbcxVzqz','{"id":"want_0VdnWzY06GbcxVzr0","title_id":"title_0VdnWzY06GbcxVzqz","selection":"all","specials":false,"future":false,"matched_at":"2026-12-11T00:00:00Z","kept_at":null,"added_at":"2026-12-14T17:13:07Z","done_at":null}');
INSERT INTO want VALUES('want_0VdnWzY2NvH6HdxjX','title_0VdnWzY1RwjrvOwBl','{"id":"want_0VdnWzY2NvH6HdxjX","title_id":"title_0VdnWzY1RwjrvOwBl","selection":"all","specials":false,"future":false,"matched_at":"2026-12-11T00:00:00Z","kept_at":null,"added_at":"2026-12-14T17:13:07Z","done_at":"2026-12-14T17:13:07Z"}');
INSERT INTO want VALUES('want_0VdnWzY462NJ9aJgr','title_0VdnWzY462NJ9aJgq','{"id":"want_0VdnWzY462NJ9aJgr","title_id":"title_0VdnWzY462NJ9aJgq","selection":"all","specials":false,"future":false,"matched_at":"2026-12-11T00:00:00Z","kept_at":null,"added_at":"2026-12-14T17:13:07Z","done_at":"2026-12-14T17:13:07Z"}');
INSERT INTO part VALUES('part_0VdnWzY1RwjrvOwBk','title_0VdnWzY06GbcxVzqz','{"id":"part_0VdnWzY1RwjrvOwBk","title_id":"title_0VdnWzY06GbcxVzqz","state":"searching","season":null,"number":null,"name":null,"release_dates":{"cinema":null,"digital":null,"physical":null,"air":null},"absolute":null,"searched_at":"2026-12-14T18:13:07Z","running_minutes":120,"download":null,"unlisted_kept":false,"listed":false,"dropped":false,"asked":false}');
INSERT INTO part VALUES('part_0VdnWzY3DGQZ1xBts','title_0VdnWzY1RwjrvOwBl','{"id":"part_0VdnWzY3DGQZ1xBts","title_id":"title_0VdnWzY1RwjrvOwBl","state":"available","season":null,"number":null,"name":null,"release_dates":{"cinema":null,"digital":null,"physical":null,"air":null},"absolute":null,"searched_at":"2026-12-14T18:13:07Z","running_minutes":120,"download":null,"unlisted_kept":false,"listed":false,"dropped":false,"asked":false}');
INSERT INTO part VALUES('part_0VdnWzY462NJ9aJgt','title_0VdnWzY462NJ9aJgq','{"id":"part_0VdnWzY462NJ9aJgt","title_id":"title_0VdnWzY462NJ9aJgq","state":"available","season":null,"number":null,"name":null,"release_dates":{"cinema":null,"digital":null,"physical":null,"air":null},"absolute":null,"searched_at":"2026-12-14T18:13:07Z","running_minutes":120,"download":null,"unlisted_kept":false,"listed":false,"dropped":false,"asked":false}');
INSERT INTO media_file VALUES('media_file_0VdnWzaRIjzmqJi67','part_0VdnWzY3DGQZ1xBts','movies','Quiet Meadow (2019)/Quiet.Meadow.2019.720p.HDTV.x264-GRP.mkv','{"id":"media_file_0VdnWzaRIjzmqJi67","part_id":"part_0VdnWzY3DGQZ1xBts","media_path_id":"movies","path":"Quiet Meadow (2019)/Quiet.Meadow.2019.720p.HDTV.x264-GRP.mkv","bytes":3000000000,"quality":{"source":"tv","resolution":"720p","modifier":null,"codec":"h264","hdr":null,"audio":null,"size":null},"revision":{"version":1,"repack":false},"unchecked":null,"added_at":"2026-12-14T17:13:07Z","piece":null}');
INSERT INTO media_file VALUES('media_file_0VdnWzgc5csxdw41z','part_0VdnWzY462NJ9aJgt','movies','Ember Road (2018)/Ember.Road.2018.1080p.WEB-DL.DDP5.1.H.264-GRP.mkv','{"id":"media_file_0VdnWzgc5csxdw41z","part_id":"part_0VdnWzY462NJ9aJgt","media_path_id":"movies","path":"Ember Road (2018)/Ember.Road.2018.1080p.WEB-DL.DDP5.1.H.264-GRP.mkv","bytes":8000000000,"quality":{"source":"web_dl","resolution":"1080p","modifier":null,"codec":"h264","hdr":null,"audio":"eac3","size":null},"revision":{"version":1,"repack":false},"unchecked":null,"added_at":"2026-12-14T17:13:07Z","piece":null}');
INSERT INTO job VALUES('job_0VdnWzah7vTtpaje4','title_0VdnWzY06GbcxVzqz','{"id":"job_0VdnWzah7vTtpaje4","title_id":"title_0VdnWzY06GbcxVzqz","want_id":"want_0VdnWzY06GbcxVzr0","stage":"decide","state":"failed","release":null,"offered":[],"take":null,"client_download_id":null,"seeding_since":null,"searches":1,"started_at":"2026-12-14T17:13:07Z","updated_at":"2026-12-14T17:13:07Z","choose_at":null,"replaced":[],"replaced_files":[],"alternatives":[]}');
INSERT INTO job VALUES('job_0VdnWzah7vTtpaje5','title_0VdnWzY462NJ9aJgq','{"id":"job_0VdnWzah7vTtpaje5","title_id":"title_0VdnWzY462NJ9aJgq","want_id":"want_0VdnWzY462NJ9aJgr","stage":"decide","state":"failed","release":null,"offered":[],"take":null,"client_download_id":null,"seeding_since":null,"searches":1,"started_at":"2026-12-14T17:13:07Z","updated_at":"2026-12-14T17:13:07Z","choose_at":null,"replaced":[],"replaced_files":[],"alternatives":[]}');
INSERT INTO job VALUES('job_0VdnWzapEmbRpGYp5','title_0VdnWzY1RwjrvOwBl','{"id":"job_0VdnWzapEmbRpGYp5","title_id":"title_0VdnWzY1RwjrvOwBl","want_id":"want_0VdnWzY2NvH6HdxjX","stage":"decide","state":"failed","release":null,"offered":[],"take":null,"client_download_id":null,"seeding_since":null,"searches":1,"started_at":"2026-12-14T17:13:07Z","updated_at":"2026-12-14T17:13:07Z","choose_at":null,"replaced":[],"replaced_files":[],"alternatives":[]}');
INSERT INTO job VALUES('job_0VdnWzbn4aAZ2APcZ','title_0VdnWzY462NJ9aJgq','{"id":"job_0VdnWzbn4aAZ2APcZ","title_id":"title_0VdnWzY462NJ9aJgq","want_id":"want_0VdnWzY462NJ9aJgr","stage":"fetch","state":"cancelled","release":{"id":"release_nzna15sV3EPkAwju9","indexer_id":"example","name":"Ember.Road.2018.1080p.WEB-DL.DDP5.1.H.264-GRP","link":"magnet:?xt=urn:btih:secret","bytes":8000000000,"seeders":5,"peers":null,"published_at":null,"ids":{"tmdb_id":null,"imdb_id":null,"tvdb_id":null},"info_url":null,"info_hash":null},"offered":[],"take":null,"client_download_id":null,"seeding_since":null,"searches":1,"started_at":"2026-12-14T17:13:07Z","updated_at":"2026-12-15T19:13:07Z","choose_at":"2026-12-14T19:13:07Z","replaced":[],"replaced_files":[],"alternatives":[],"shadowed_at":"2026-12-14T19:13:07Z"}');
INSERT INTO job VALUES('job_0VdnWzbpLteYhwgSX','title_0VdnWzY06GbcxVzqz','{"id":"job_0VdnWzbpLteYhwgSX","title_id":"title_0VdnWzY06GbcxVzqz","want_id":"want_0VdnWzY06GbcxVzr0","stage":"fetch","state":"running","release":{"id":"release_LDC7pU6Hb97rtAbEg","indexer_id":"example","name":"Lantern.Harbor.2022.2160p.WEB-DL.DDP5.1.HDR.H.265-GRP","link":"magnet:?xt=urn:btih:secret","bytes":18000000000,"seeders":5,"peers":null,"published_at":null,"ids":{"tmdb_id":null,"imdb_id":null,"tvdb_id":null},"info_url":null,"info_hash":null},"offered":[],"take":null,"client_download_id":null,"seeding_since":null,"searches":1,"started_at":"2026-12-14T17:13:07Z","updated_at":"2026-12-15T06:13:07Z","choose_at":"2026-12-14T19:13:07Z","replaced":[],"replaced_files":[],"alternatives":[],"shadowed_at":"2026-12-15T06:13:07Z"}');
INSERT INTO job VALUES('job_0VdnWzbr06cUCEV0g','title_0VdnWzY1RwjrvOwBl','{"id":"job_0VdnWzbr06cUCEV0g","title_id":"title_0VdnWzY1RwjrvOwBl","want_id":"want_0VdnWzY2NvH6HdxjX","stage":"fetch","state":"running","release":{"id":"release_ejS09zWlgNpGCgBGM","indexer_id":"example","name":"Quiet.Meadow.2019.1080p.BluRay.x264-GRP","link":"magnet:?xt=urn:btih:secret","bytes":10000000000,"seeders":5,"peers":null,"published_at":null,"ids":{"tmdb_id":null,"imdb_id":null,"tvdb_id":null},"info_url":null,"info_hash":null},"offered":[],"take":null,"client_download_id":null,"seeding_since":null,"searches":1,"started_at":"2026-12-14T17:13:07Z","updated_at":"2026-12-14T19:13:07Z","choose_at":"2026-12-14T19:13:07Z","replaced":[],"replaced_files":[],"alternatives":[],"shadowed_at":"2026-12-14T19:13:07Z","shadowed_over":["media_file_0VdnWzaRIjzmqJi67"]}');
INSERT INTO job_part VALUES('job_0VdnWzah7vTtpaje4','part_0VdnWzY1RwjrvOwBk');
INSERT INTO job_part VALUES('job_0VdnWzah7vTtpaje5','part_0VdnWzY462NJ9aJgt');
INSERT INTO job_part VALUES('job_0VdnWzapEmbRpGYp5','part_0VdnWzY3DGQZ1xBts');
INSERT INTO job_part VALUES('job_0VdnWzbn4aAZ2APcZ','part_0VdnWzY462NJ9aJgt');
INSERT INTO job_part VALUES('job_0VdnWzbpLteYhwgSX','part_0VdnWzY1RwjrvOwBk');
INSERT INTO job_part VALUES('job_0VdnWzbr06cUCEV0g','part_0VdnWzY3DGQZ1xBts');
INSERT INTO step_result VALUES('step_result_0VdnWzbD93HLBQp4x','job_0VdnWzah7vTtpaje4','{"id":"step_result_0VdnWzbD93HLBQp4x","job_id":"job_0VdnWzah7vTtpaje4","stage":"search","step":"indexer example","outcome":"ok","reason":"0 Releases","detail":{"name":"searched","indexer_ids":["example"],"releases":0,"feed":false},"happened_at":"2026-12-14T17:13:07Z"}');
INSERT INTO step_result VALUES('step_result_0VdnWzbD93HLBQp4y','job_0VdnWzah7vTtpaje4','{"id":"step_result_0VdnWzbD93HLBQp4y","job_id":"job_0VdnWzah7vTtpaje4","stage":"decide","step":"choose","outcome":"failed","reason":"Nothing on offer","detail":{"name":"missed","missed":{"job_id":"job_0VdnWzah7vTtpaje4","part_ids":["part_0VdnWzY1RwjrvOwBk"],"profile_id":"4k-preferred","releases":0,"asked":1,"causes":[],"best":null,"unsearched":[],"lead":"Nothing on offer","words":"Nothing on offer"}},"happened_at":"2026-12-14T17:13:07Z"}');
INSERT INTO step_result VALUES('step_result_0VdnWzbHUllKaPvaX','job_0VdnWzah7vTtpaje5','{"id":"step_result_0VdnWzbHUllKaPvaX","job_id":"job_0VdnWzah7vTtpaje5","stage":"search","step":"indexer example","outcome":"ok","reason":"0 Releases","detail":{"name":"searched","indexer_ids":["example"],"releases":0,"feed":false},"happened_at":"2026-12-14T17:13:07Z"}');
INSERT INTO step_result VALUES('step_result_0VdnWzbHUllKaPvaY','job_0VdnWzah7vTtpaje5','{"id":"step_result_0VdnWzbHUllKaPvaY","job_id":"job_0VdnWzah7vTtpaje5","stage":"decide","step":"choose","outcome":"failed","reason":"Nothing on offer","detail":{"name":"missed","missed":{"job_id":"job_0VdnWzah7vTtpaje5","part_ids":["part_0VdnWzY462NJ9aJgt"],"profile_id":"1080p","releases":0,"asked":1,"causes":[],"best":null,"unsearched":[],"lead":"Nothing on offer","words":"Nothing on offer"}},"happened_at":"2026-12-14T17:13:07Z"}');
INSERT INTO step_result VALUES('step_result_0VdnWzbJCods36JVZ','job_0VdnWzapEmbRpGYp5','{"id":"step_result_0VdnWzbJCods36JVZ","job_id":"job_0VdnWzapEmbRpGYp5","stage":"search","step":"indexer example","outcome":"ok","reason":"0 Releases","detail":{"name":"searched","indexer_ids":["example"],"releases":0,"feed":false},"happened_at":"2026-12-14T17:13:07Z"}');
INSERT INTO step_result VALUES('step_result_0VdnWzbJCods36JVa','job_0VdnWzapEmbRpGYp5','{"id":"step_result_0VdnWzbJCods36JVa","job_id":"job_0VdnWzapEmbRpGYp5","stage":"decide","step":"choose","outcome":"failed","reason":"Nothing on offer","detail":{"name":"missed","missed":{"job_id":"job_0VdnWzapEmbRpGYp5","part_ids":["part_0VdnWzY3DGQZ1xBts"],"profile_id":"1080p","releases":0,"asked":1,"causes":[],"best":null,"unsearched":[],"lead":"Nothing on offer","words":"Nothing on offer"}},"happened_at":"2026-12-14T17:13:07Z"}');
INSERT INTO step_result VALUES('step_result_0VdnWzbyCAvPDdWSE','job_0VdnWzbn4aAZ2APcZ','{"id":"step_result_0VdnWzbyCAvPDdWSE","job_id":"job_0VdnWzbn4aAZ2APcZ","stage":"search","step":"feed example","outcome":"ok","reason":"1 Releases from the Feed","detail":{"name":"searched","indexer_ids":["example"],"releases":1,"feed":true},"happened_at":"2026-12-14T17:13:07Z"}');
INSERT INTO step_result VALUES('step_result_0VdnWzbyCAvPDdWSF','job_0VdnWzbn4aAZ2APcZ','{"id":"step_result_0VdnWzbyCAvPDdWSF","job_id":"job_0VdnWzbn4aAZ2APcZ","stage":"decide","step":"collect","outcome":"ok","reason":"choosing at 2026-12-14T19:13:07Z: 1 Release seen, best level 1, 1080p","release_name":"Ember.Road.2018.1080p.WEB-DL.DDP5.1.H.264-GRP","detail":{"name":"collecting","choose_at":"2026-12-14T19:13:07Z","releases":1,"best":"Ember.Road.2018.1080p.WEB-DL.DDP5.1.H.264-GRP","level_name":"level 1, 1080p"},"happened_at":"2026-12-14T17:13:07Z"}');
INSERT INTO step_result VALUES('step_result_0VdnWzc0C6b8hcea8','job_0VdnWzbpLteYhwgSX','{"id":"step_result_0VdnWzc0C6b8hcea8","job_id":"job_0VdnWzbpLteYhwgSX","stage":"search","step":"feed example","outcome":"ok","reason":"1 Releases from the Feed","detail":{"name":"searched","indexer_ids":["example"],"releases":1,"feed":true},"happened_at":"2026-12-14T17:13:07Z"}');
INSERT INTO step_result VALUES('step_result_0VdnWzc0C6b8hcea9','job_0VdnWzbpLteYhwgSX','{"id":"step_result_0VdnWzc0C6b8hcea9","job_id":"job_0VdnWzbpLteYhwgSX","stage":"decide","step":"collect","outcome":"ok","reason":"choosing at 2026-12-14T19:13:07Z: 1 Release seen, best level 2, 1080p, on target","release_name":"Lantern.Harbor.2022.1080p.WEB-DL.DDP5.1.H.264-GRP","detail":{"name":"collecting","choose_at":"2026-12-14T19:13:07Z","releases":1,"best":"Lantern.Harbor.2022.1080p.WEB-DL.DDP5.1.H.264-GRP","level_name":"level 2, 1080p, on target"},"happened_at":"2026-12-14T17:13:07Z"}');
INSERT INTO step_result VALUES('step_result_0VdnWzc3Hccmoo44Q','job_0VdnWzbr06cUCEV0g','{"id":"step_result_0VdnWzc3Hccmoo44Q","job_id":"job_0VdnWzbr06cUCEV0g","stage":"search","step":"feed example","outcome":"ok","reason":"1 Releases from the Feed","detail":{"name":"searched","indexer_ids":["example"],"releases":1,"feed":true},"happened_at":"2026-12-14T17:13:07Z"}');
INSERT INTO step_result VALUES('step_result_0VdnWzc3Hccmoo44R','job_0VdnWzbr06cUCEV0g','{"id":"step_result_0VdnWzc3Hccmoo44R","job_id":"job_0VdnWzbr06cUCEV0g","stage":"decide","step":"collect","outcome":"ok","reason":"choosing at 2026-12-14T19:13:07Z: 1 Release seen, best level 1, 1080p, on target","release_name":"Quiet.Meadow.2019.1080p.BluRay.x264-GRP","detail":{"name":"collecting","choose_at":"2026-12-14T19:13:07Z","releases":1,"best":"Quiet.Meadow.2019.1080p.BluRay.x264-GRP","level_name":"level 1, 1080p, on target"},"happened_at":"2026-12-14T17:13:07Z"}');
INSERT INTO step_result VALUES('step_result_0VdnWzcGImMHHQvQD','job_0VdnWzbn4aAZ2APcZ','{"id":"step_result_0VdnWzcGImMHHQvQD","job_id":"job_0VdnWzbn4aAZ2APcZ","stage":"search","step":"collected","outcome":"ok","reason":"1 Release collected","happened_at":"2026-12-14T17:13:07Z"}');
INSERT INTO step_result VALUES('step_result_0VdnWzcGImMHHQvQE','job_0VdnWzbn4aAZ2APcZ','{"id":"step_result_0VdnWzcGImMHHQvQE","job_id":"job_0VdnWzbn4aAZ2APcZ","stage":"decide","step":"rule chain","outcome":"accepted","reason":"level 1, 1080p","release_name":"Ember.Road.2018.1080p.WEB-DL.DDP5.1.H.264-GRP","detail":{"name":"judged","indexer_id":"example","level":1,"level_name":"level 1, 1080p","on_target":false,"per_hour":"4.0 GB/h","running_assumed":false,"parts":1,"revision":1,"seeders":5,"size":8000000000,"ruled_out":null,"rules":[{"rule":"title_match","verdict":"accept","reason":"title \"Ember Road\" and year match"},{"rule":"min_seeders","verdict":"accept","reason":"5 seeders"},{"rule":"reject_dub_only","verdict":"accept","reason":"no language tagged"},{"rule":"reject_hardcoded_subs","verdict":"accept","reason":"no hardcoded subtitles"}],"ruled_out_words":null},"happened_at":"2026-12-14T17:13:07Z"}');
INSERT INTO step_result VALUES('step_result_0VdnWzcGImMHHQvQF','job_0VdnWzbn4aAZ2APcZ','{"id":"step_result_0VdnWzcGImMHHQvQF","job_id":"job_0VdnWzbn4aAZ2APcZ","stage":"decide","step":"choose","outcome":"ok","reason":"best of 1 Release: level 1, 1080p","release_name":"Ember.Road.2018.1080p.WEB-DL.DDP5.1.H.264-GRP","detail":{"name":"chosen","found":1,"distinct":1,"acceptable":1,"level":1,"level_name":"level 1, 1080p","levels":2,"on_target":false,"largest":false,"decided_by":"only"},"happened_at":"2026-12-14T17:13:07Z"}');
INSERT INTO step_result VALUES('step_result_0VdnWzcIElW7imYGH','job_0VdnWzbn4aAZ2APcZ','{"id":"step_result_0VdnWzcIElW7imYGH","job_id":"job_0VdnWzbn4aAZ2APcZ","stage":"fetch","step":"shadow","outcome":"ok","reason":"nothing fetched","release_name":"Ember.Road.2018.1080p.WEB-DL.DDP5.1.H.264-GRP","happened_at":"2026-12-14T17:13:07Z"}');
INSERT INTO step_result VALUES('step_result_0VdnWzcKJhDqdRbZQ','job_0VdnWzbpLteYhwgSX','{"id":"step_result_0VdnWzcKJhDqdRbZQ","job_id":"job_0VdnWzbpLteYhwgSX","stage":"search","step":"collected","outcome":"ok","reason":"1 Release collected","happened_at":"2026-12-14T17:13:07Z"}');
INSERT INTO step_result VALUES('step_result_0VdnWzcKJhDqdRbZR','job_0VdnWzbpLteYhwgSX','{"id":"step_result_0VdnWzcKJhDqdRbZR","job_id":"job_0VdnWzbpLteYhwgSX","stage":"decide","step":"rule chain","outcome":"accepted","reason":"level 2, 1080p, on target","release_name":"Lantern.Harbor.2022.1080p.WEB-DL.DDP5.1.H.264-GRP","detail":{"name":"judged","indexer_id":"example","level":2,"level_name":"level 2, 1080p","on_target":true,"per_hour":"4.5 GB/h","running_assumed":false,"parts":1,"revision":1,"seeders":5,"size":9000000000,"ruled_out":null,"rules":[{"rule":"title_match","verdict":"accept","reason":"title \"Lantern Harbor\" and year match"},{"rule":"min_seeders","verdict":"accept","reason":"5 seeders"},{"rule":"reject_dub_only","verdict":"accept","reason":"no language tagged"},{"rule":"reject_hardcoded_subs","verdict":"accept","reason":"no hardcoded subtitles"}],"ruled_out_words":null},"happened_at":"2026-12-14T17:13:07Z"}');
INSERT INTO step_result VALUES('step_result_0VdnWzcKJhDqdRbZS','job_0VdnWzbpLteYhwgSX','{"id":"step_result_0VdnWzcKJhDqdRbZS","job_id":"job_0VdnWzbpLteYhwgSX","stage":"decide","step":"choose","outcome":"ok","reason":"best of 1 Release: level 2, 1080p, on target","release_name":"Lantern.Harbor.2022.1080p.WEB-DL.DDP5.1.H.264-GRP","detail":{"name":"chosen","found":1,"distinct":1,"acceptable":1,"level":2,"level_name":"level 2, 1080p","levels":2,"on_target":true,"largest":false,"decided_by":"only"},"happened_at":"2026-12-14T17:13:07Z"}');
INSERT INTO step_result VALUES('step_result_0VdnWzcMQIyjY157j','job_0VdnWzbpLteYhwgSX','{"id":"step_result_0VdnWzcMQIyjY157j","job_id":"job_0VdnWzbpLteYhwgSX","stage":"fetch","step":"shadow","outcome":"ok","reason":"nothing fetched","release_name":"Lantern.Harbor.2022.1080p.WEB-DL.DDP5.1.H.264-GRP","happened_at":"2026-12-14T17:13:07Z"}');
INSERT INTO step_result VALUES('step_result_0VdnWzcOHbJJ6Gd5J','job_0VdnWzbr06cUCEV0g','{"id":"step_result_0VdnWzcOHbJJ6Gd5J","job_id":"job_0VdnWzbr06cUCEV0g","stage":"search","step":"collected","outcome":"ok","reason":"1 Release collected","happened_at":"2026-12-14T17:13:07Z"}');
INSERT INTO step_result VALUES('step_result_0VdnWzcOHbJJ6Gd5K','job_0VdnWzbr06cUCEV0g','{"id":"step_result_0VdnWzcOHbJJ6Gd5K","job_id":"job_0VdnWzbr06cUCEV0g","stage":"decide","step":"rule chain","outcome":"accepted","reason":"level 1, 1080p, on target, better: level 1, 1080p is above level 2, 720p on disk","release_name":"Quiet.Meadow.2019.1080p.BluRay.x264-GRP","detail":{"name":"judged","indexer_id":"example","level":1,"level_name":"level 1, 1080p","on_target":true,"per_hour":"5.0 GB/h","running_assumed":false,"parts":1,"revision":1,"seeders":5,"size":10000000000,"ruled_out":null,"rules":[{"rule":"title_match","verdict":"accept","reason":"title \"Quiet Meadow\" and year match"},{"rule":"min_seeders","verdict":"accept","reason":"5 seeders"},{"rule":"reject_dub_only","verdict":"accept","reason":"no language tagged"},{"rule":"reject_hardcoded_subs","verdict":"accept","reason":"no hardcoded subtitles"}],"ruled_out_words":null},"happened_at":"2026-12-14T17:13:07Z"}');
INSERT INTO step_result VALUES('step_result_0VdnWzcOHbJJ6Gd5L','job_0VdnWzbr06cUCEV0g','{"id":"step_result_0VdnWzcOHbJJ6Gd5L","job_id":"job_0VdnWzbr06cUCEV0g","stage":"decide","step":"choose","outcome":"ok","reason":"best of 1 Release: level 1, 1080p, on target","release_name":"Quiet.Meadow.2019.1080p.BluRay.x264-GRP","detail":{"name":"chosen","found":1,"distinct":1,"acceptable":1,"level":1,"level_name":"level 1, 1080p","levels":2,"on_target":true,"largest":false,"decided_by":"only"},"happened_at":"2026-12-14T17:13:07Z"}');
INSERT INTO step_result VALUES('step_result_0VdnWzcPI0B4MOEv7','job_0VdnWzbr06cUCEV0g','{"id":"step_result_0VdnWzcPI0B4MOEv7","job_id":"job_0VdnWzbr06cUCEV0g","stage":"fetch","step":"shadow","outcome":"ok","reason":"nothing fetched","release_name":"Quiet.Meadow.2019.1080p.BluRay.x264-GRP","happened_at":"2026-12-14T17:13:07Z"}');
INSERT INTO step_result VALUES('step_result_0VdnWzedURgJnWVKt','job_0VdnWzbpLteYhwgSX','{"id":"step_result_0VdnWzedURgJnWVKt","job_id":"job_0VdnWzbpLteYhwgSX","stage":"decide","step":"rule chain","outcome":"accepted","reason":"level 1, 2160p, on target","release_name":"Lantern.Harbor.2022.2160p.WEB-DL.DDP5.1.HDR.H.265-GRP","detail":{"name":"judged","indexer_id":"example","level":1,"level_name":"level 1, 2160p","on_target":true,"per_hour":"9.0 GB/h","running_assumed":false,"parts":1,"revision":1,"seeders":5,"size":18000000000,"ruled_out":null,"rules":[{"rule":"title_match","verdict":"accept","reason":"title \"Lantern Harbor\" and year match"},{"rule":"min_seeders","verdict":"accept","reason":"5 seeders"},{"rule":"reject_dub_only","verdict":"accept","reason":"no language tagged"},{"rule":"reject_hardcoded_subs","verdict":"accept","reason":"no hardcoded subtitles"}],"ruled_out_words":null},"happened_at":"2026-12-14T17:13:07Z"}');
INSERT INTO step_result VALUES('step_result_0VdnWzedURgJnWVKu','job_0VdnWzbpLteYhwgSX','{"id":"step_result_0VdnWzedURgJnWVKu","job_id":"job_0VdnWzbpLteYhwgSX","stage":"fetch","step":"shadow","outcome":"ok","reason":"level 1, 2160p is above level 2, 1080p on disk","release_name":"Lantern.Harbor.2022.2160p.WEB-DL.DDP5.1.HDR.H.265-GRP","happened_at":"2026-12-14T17:13:07Z"}');
INSERT INTO step_result VALUES('step_result_0VdnWzedURgJnWVKv','job_0VdnWzbpLteYhwgSX','{"id":"step_result_0VdnWzedURgJnWVKv","job_id":"job_0VdnWzbpLteYhwgSX","stage":"fetch","step":"shadow","outcome":"ok","reason":"nothing fetched","release_name":"Lantern.Harbor.2022.2160p.WEB-DL.DDP5.1.HDR.H.265-GRP","happened_at":"2026-12-14T17:13:07Z"}');
INSERT INTO step_result VALUES('step_result_0VdnWzh10oUptS8tp','job_0VdnWzbn4aAZ2APcZ','{"id":"step_result_0VdnWzh10oUptS8tp","job_id":"job_0VdnWzbn4aAZ2APcZ","stage":"fetch","step":"shadow","outcome":"ok","reason":"on disk","happened_at":"2026-12-14T17:13:07Z"}');
INSERT INTO event VALUES('event_0VdnWzY1RwjrvOwBj',68,'2026-12-14T17:13:07Z','want_added','{"name":"want_added","by":"local","want":{"id":"want_0VdnWzY06GbcxVzr0","title":{"id":"title_0VdnWzY06GbcxVzqz","kind":"film","name":"Lantern Harbor","year":2022,"ids":{"tmdb_id":null,"imdb_id":null,"tvdb_id":null},"profile_id":"4k-preferred","never_upgrade":false,"removed":false,"needs_pick":false,"tags":["2020s","film"]},"scope":{"selection":"all","future":false},"matched":false,"progress":{"parts":0,"available":0,"missing":0,"searching":0,"choosing":0,"downloading":0,"queued":0,"shadowed":0,"processing":0,"unreleased":0,"needs_help":0,"wants_better":0},"state":"not_matched","added_at":"2026-12-14T17:13:07Z"}}');
INSERT INTO event VALUES('event_0VdnWzY2NvH6HdxjY',69,'2026-12-14T17:13:07Z','want_added','{"name":"want_added","by":"local","want":{"id":"want_0VdnWzY2NvH6HdxjX","title":{"id":"title_0VdnWzY1RwjrvOwBl","kind":"film","name":"Quiet Meadow","year":2019,"ids":{"tmdb_id":null,"imdb_id":null,"tvdb_id":null},"profile_id":"1080p","never_upgrade":false,"removed":false,"needs_pick":false,"tags":["2010s","film"]},"scope":{"selection":"all","future":false},"matched":false,"progress":{"parts":0,"available":0,"missing":0,"searching":0,"choosing":0,"downloading":0,"queued":0,"shadowed":0,"processing":0,"unreleased":0,"needs_help":0,"wants_better":0},"state":"not_matched","added_at":"2026-12-14T17:13:07Z"}}');
INSERT INTO event VALUES('event_0VdnWzY462NJ9aJgs',70,'2026-12-14T17:13:07Z','want_added','{"name":"want_added","by":"local","want":{"id":"want_0VdnWzY462NJ9aJgr","title":{"id":"title_0VdnWzY462NJ9aJgq","kind":"film","name":"Ember Road","year":2018,"ids":{"tmdb_id":null,"imdb_id":null,"tvdb_id":null},"profile_id":"1080p","never_upgrade":false,"removed":false,"needs_pick":false,"tags":["2010s","film"]},"scope":{"selection":"all","future":false},"matched":false,"progress":{"parts":0,"available":0,"missing":0,"searching":0,"choosing":0,"downloading":0,"queued":0,"shadowed":0,"processing":0,"unreleased":0,"needs_help":0,"wants_better":0},"state":"not_matched","added_at":"2026-12-14T17:13:07Z"}}');
INSERT INTO event VALUES('event_0VdnWzbKGwdHlA6KV',73,'2026-12-14T17:13:07Z','want_fulfilled','{"name":"want_fulfilled","want":{"id":"want_0VdnWzY2NvH6HdxjX","title":{"id":"title_0VdnWzY1RwjrvOwBl","kind":"film","name":"Quiet Meadow","year":2019,"ids":{"tmdb_id":null,"imdb_id":null,"tvdb_id":null},"profile_id":"1080p","never_upgrade":false,"removed":false,"needs_pick":false,"tags":["2010s","film"]},"scope":{"selection":"all","future":false},"matched":true,"progress":{"parts":1,"available":1,"missing":0,"searching":0,"choosing":0,"downloading":0,"queued":0,"shadowed":0,"processing":0,"unreleased":0,"needs_help":0,"wants_better":0},"state":"available","added_at":"2026-12-14T17:13:07Z"},"parts":[{"id":"part_0VdnWzY3DGQZ1xBts","title_id":"title_0VdnWzY1RwjrvOwBl","state":"available","season":null,"number":null,"name":null,"release_dates":{"cinema":null,"digital":null,"physical":null,"air":null},"absolute":null}]}');
INSERT INTO event VALUES('event_0VdnWzcGImMHHQvQG',74,'2026-12-14T17:13:07Z','release_chosen','{"name":"release_chosen","job_id":"job_0VdnWzbn4aAZ2APcZ","title":{"id":"title_0VdnWzY462NJ9aJgq","kind":"film","name":"Ember Road","year":2018,"ids":{"tmdb_id":null,"imdb_id":null,"tvdb_id":null},"profile_id":"1080p","never_upgrade":false,"removed":false,"needs_pick":false,"tags":["2010s","film"]},"want_id":"want_0VdnWzY462NJ9aJgr","parts":[{"id":"part_0VdnWzY462NJ9aJgt","title_id":"title_0VdnWzY462NJ9aJgq","state":"searching","season":null,"number":null,"name":null,"release_dates":{"cinema":null,"digital":null,"physical":null,"air":null},"absolute":null}],"release_id":"release_nzna15sV3EPkAwju9","release_name":"Ember.Road.2018.1080p.WEB-DL.DDP5.1.H.264-GRP"}');
INSERT INTO event VALUES('event_0VdnWzcIElW7imYGI',75,'2026-12-14T17:13:07Z','release_shadowed','{"name":"release_shadowed","job_id":"job_0VdnWzbn4aAZ2APcZ","title":{"id":"title_0VdnWzY462NJ9aJgq","kind":"film","name":"Ember Road","year":2018,"ids":{"tmdb_id":null,"imdb_id":null,"tvdb_id":null},"profile_id":"1080p","never_upgrade":false,"removed":false,"needs_pick":false,"tags":["2010s","film"]},"want_id":"want_0VdnWzY462NJ9aJgr","parts":[{"id":"part_0VdnWzY462NJ9aJgt","title_id":"title_0VdnWzY462NJ9aJgq","state":"searching","season":null,"number":null,"name":null,"release_dates":{"cinema":null,"digital":null,"physical":null,"air":null},"absolute":null}],"release_id":"release_nzna15sV3EPkAwju9","release_name":"Ember.Road.2018.1080p.WEB-DL.DDP5.1.H.264-GRP","indexer_id":"example","level_name":"level 1, 1080p","quality":{"source":"web_dl","resolution":"1080p","modifier":null,"codec":"h264","hdr":null,"audio":"eac3","size":8000000000},"size":8000000000,"replaces":null}');
INSERT INTO event VALUES('event_0VdnWzcKJhDqdRbZT',76,'2026-12-14T17:13:07Z','release_chosen','{"name":"release_chosen","job_id":"job_0VdnWzbpLteYhwgSX","title":{"id":"title_0VdnWzY06GbcxVzqz","kind":"film","name":"Lantern Harbor","year":2022,"ids":{"tmdb_id":null,"imdb_id":null,"tvdb_id":null},"profile_id":"4k-preferred","never_upgrade":false,"removed":false,"needs_pick":false,"tags":["2020s","film"]},"want_id":"want_0VdnWzY06GbcxVzr0","parts":[{"id":"part_0VdnWzY1RwjrvOwBk","title_id":"title_0VdnWzY06GbcxVzqz","state":"searching","season":null,"number":null,"name":null,"release_dates":{"cinema":null,"digital":null,"physical":null,"air":null},"absolute":null}],"release_id":"release_CTXHp9PhECp27TaP2","release_name":"Lantern.Harbor.2022.1080p.WEB-DL.DDP5.1.H.264-GRP"}');
INSERT INTO event VALUES('event_0VdnWzcMQIyjY157k',77,'2026-12-14T17:13:07Z','release_shadowed','{"name":"release_shadowed","job_id":"job_0VdnWzbpLteYhwgSX","title":{"id":"title_0VdnWzY06GbcxVzqz","kind":"film","name":"Lantern Harbor","year":2022,"ids":{"tmdb_id":null,"imdb_id":null,"tvdb_id":null},"profile_id":"4k-preferred","never_upgrade":false,"removed":false,"needs_pick":false,"tags":["2020s","film"]},"want_id":"want_0VdnWzY06GbcxVzr0","parts":[{"id":"part_0VdnWzY1RwjrvOwBk","title_id":"title_0VdnWzY06GbcxVzqz","state":"searching","season":null,"number":null,"name":null,"release_dates":{"cinema":null,"digital":null,"physical":null,"air":null},"absolute":null}],"release_id":"release_CTXHp9PhECp27TaP2","release_name":"Lantern.Harbor.2022.1080p.WEB-DL.DDP5.1.H.264-GRP","indexer_id":"example","level_name":"level 2, 1080p","quality":{"source":"web_dl","resolution":"1080p","modifier":null,"codec":"h264","hdr":null,"audio":"eac3","size":9000000000},"size":9000000000,"replaces":null}');
INSERT INTO event VALUES('event_0VdnWzcOHbJJ6Gd5M',78,'2026-12-14T17:13:07Z','release_chosen','{"name":"release_chosen","job_id":"job_0VdnWzbr06cUCEV0g","title":{"id":"title_0VdnWzY1RwjrvOwBl","kind":"film","name":"Quiet Meadow","year":2019,"ids":{"tmdb_id":null,"imdb_id":null,"tvdb_id":null},"profile_id":"1080p","never_upgrade":false,"removed":false,"needs_pick":false,"tags":["2010s","film"]},"want_id":"want_0VdnWzY2NvH6HdxjX","parts":[{"id":"part_0VdnWzY3DGQZ1xBts","title_id":"title_0VdnWzY1RwjrvOwBl","state":"available","season":null,"number":null,"name":null,"release_dates":{"cinema":null,"digital":null,"physical":null,"air":null},"absolute":null}],"release_id":"release_ejS09zWlgNpGCgBGM","release_name":"Quiet.Meadow.2019.1080p.BluRay.x264-GRP"}');
INSERT INTO event VALUES('event_0VdnWzcPI0B4MOEv8',79,'2026-12-14T17:13:07Z','release_shadowed','{"name":"release_shadowed","job_id":"job_0VdnWzbr06cUCEV0g","title":{"id":"title_0VdnWzY1RwjrvOwBl","kind":"film","name":"Quiet Meadow","year":2019,"ids":{"tmdb_id":null,"imdb_id":null,"tvdb_id":null},"profile_id":"1080p","never_upgrade":false,"removed":false,"needs_pick":false,"tags":["2010s","film"]},"want_id":"want_0VdnWzY2NvH6HdxjX","parts":[{"id":"part_0VdnWzY3DGQZ1xBts","title_id":"title_0VdnWzY1RwjrvOwBl","state":"available","season":null,"number":null,"name":null,"release_dates":{"cinema":null,"digital":null,"physical":null,"air":null},"absolute":null}],"release_id":"release_ejS09zWlgNpGCgBGM","release_name":"Quiet.Meadow.2019.1080p.BluRay.x264-GRP","indexer_id":"example","level_name":"level 1, 1080p","quality":{"source":"blu_ray","resolution":"1080p","modifier":null,"codec":"h264","hdr":null,"audio":null,"size":10000000000},"size":10000000000,"replaces":null}');
INSERT INTO event VALUES('event_0VdnWzeeCUjXlcFnS',80,'2026-12-14T17:13:07Z','release_shadowed','{"name":"release_shadowed","job_id":"job_0VdnWzbpLteYhwgSX","title":{"id":"title_0VdnWzY06GbcxVzqz","kind":"film","name":"Lantern Harbor","year":2022,"ids":{"tmdb_id":null,"imdb_id":null,"tvdb_id":null},"profile_id":"4k-preferred","never_upgrade":false,"removed":false,"needs_pick":false,"tags":["2020s","film"]},"want_id":"want_0VdnWzY06GbcxVzr0","parts":[{"id":"part_0VdnWzY1RwjrvOwBk","title_id":"title_0VdnWzY06GbcxVzqz","state":"searching","season":null,"number":null,"name":null,"release_dates":{"cinema":null,"digital":null,"physical":null,"air":null},"absolute":null}],"release_id":"release_LDC7pU6Hb97rtAbEg","release_name":"Lantern.Harbor.2022.2160p.WEB-DL.DDP5.1.HDR.H.265-GRP","indexer_id":"example","level_name":"level 1, 2160p","quality":{"source":"web_dl","resolution":"2160p","modifier":null,"codec":"h265","hdr":"hdr10","audio":"eac3","size":18000000000},"size":18000000000,"replaces":"Lantern.Harbor.2022.1080p.WEB-DL.DDP5.1.H.264-GRP"}');
INSERT INTO event VALUES('event_0VdnWzh10oUptS8tq',82,'2026-12-14T17:13:07Z','want_fulfilled','{"name":"want_fulfilled","want":{"id":"want_0VdnWzY462NJ9aJgr","title":{"id":"title_0VdnWzY462NJ9aJgq","kind":"film","name":"Ember Road","year":2018,"ids":{"tmdb_id":null,"imdb_id":null,"tvdb_id":null},"profile_id":"1080p","never_upgrade":false,"removed":false,"needs_pick":false,"tags":["2010s","film"]},"scope":{"selection":"all","future":false},"matched":true,"progress":{"parts":1,"available":1,"missing":0,"searching":0,"choosing":0,"downloading":0,"queued":0,"shadowed":0,"processing":0,"unreleased":0,"needs_help":0,"wants_better":0},"state":"available","added_at":"2026-12-14T17:13:07Z"},"parts":[{"id":"part_0VdnWzY462NJ9aJgt","title_id":"title_0VdnWzY462NJ9aJgq","state":"available","season":null,"number":null,"name":null,"release_dates":{"cinema":null,"digital":null,"physical":null,"air":null},"absolute":null}]}');
CREATE TABLE feed_reject (
    title_id TEXT NOT NULL,
    release_id TEXT NOT NULL,
    seen_at TEXT NOT NULL,
    body TEXT NOT NULL CHECK (json_valid(body)),
    PRIMARY KEY (title_id, release_id)
) STRICT;
INSERT INTO feed_reject VALUES('title_0VdiXxYJJoSKKTmfK','release_ZLqO4WSbJlRsRCeY2','2026-12-14T09:45:00Z','{"title_id":"title_0VdiXxYJJoSKKTmfK","release_id":"release_ZLqO4WSbJlRsRCeY2","indexer_id":"example","name":"Salt.Meridian.2021.720p.HDTV.x264-GRP","bytes":1468006400,"seeders":31,"link":"http://127.0.0.1:9/download/42?key=⟦access:key⟧","info_url":"http://127.0.0.1:9/torrents/42","seen_at":"2026-12-14T09:45:00Z"}');
CREATE INDEX feed_reject_seen_at ON feed_reject (seen_at);
CREATE TABLE indexer_site_session (
    indexer_id TEXT PRIMARY KEY,
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;
INSERT INTO indexer_site_session VALUES('example','{"indexer_id":"example","sealed":"bXza1bV6V6B8uF0AHkt5RIewwbsZafHH2wezrY0fotvr4ncoSR/sbxhn9lvdL9FpMCAEktxXcgOkIVOnMPI="}');
INSERT INTO event VALUES('event_0VdqspNNMO0DrAvJn',90,'2026-12-15T06:58:40Z','shows_refreshed','{"name":"shows_refreshed","by":"user_0VdiXxBmOlyfS6ISf","refreshed":0,"added":0,"redated":0,"failed":[]}');
CREATE TABLE comb (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;
INSERT INTO comb VALUES(1,'{"last":"2026-12-15T07:00:00Z","after_season":[{"part_id":"part_0VdiXxLs7yxtqtXi2","at":"2026-12-15T07:00:00Z"},{"part_id":"part_0VdiXxLtHSS3VGN3m","at":"2026-12-15T07:00:00Z"}]}');
INSERT INTO event VALUES('event_0VdulFOVFyIIjsPv1',99,'2026-12-15T22:53:38Z','warning_restored','{"name":"warning_restored","by":"user_0VdiXxBmOlyfS6ISf","warning":{"id":"warning_0VdiY5ZK77fsbCQLH","kind":"scan_refused","media_path_id":"standup","want_id":null,"parts":[],"paths":[],"reason":"the folder is not there","message":"standup: the folder is not there; mount it, or change the Media path","answers":[],"raised_at":"2026-12-13T20:46:06Z"}}');
INSERT INTO event VALUES('event_0VdydslcM5axCbP2D',109,'2026-12-16T14:49:29Z','title_moved','{"name":"title_moved","by":"user_0VdiXxBmOlyfS6ISf","title":{"id":"title_0VdiXxKILCbPcajs5","kind":"film","name":"Paper Lanterns","year":2016,"ids":{"tmdb_id":517573,"imdb_id":"tt5569122","tvdb_id":null},"poster":"https://image.tmdb.org/t/p/w342/salt-meridian.jpg","profile_id":null,"never_upgrade":false,"removed":false,"needs_pick":false,"tags":["2010s","documentary","english","film"],"namesakes":{"place":1,"of":1},"genre":"Documentary"},"from":"movies","to":"standup","from_folder":"/tmp/bowerbird-kept-state/library/movies/Paper Lanterns (2016)","to_folder":"/tmp/bowerbird-kept-state/library/standup/Paper Lanterns (2016)","files":1,"copied":false,"kept":[]}');
CREATE TABLE automation (
    id TEXT PRIMARY KEY,
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;
INSERT INTO automation VALUES('old-films','{"name":"Old films","enabled":true,"priority":0,"triggers":["title.requested"],"form":{"match":"all","conditions":[{"fact":"year","test":"to","values":["1950"]}],"webhook":true},"webhook":{"url":"https://receiver.example/"}}');
CREATE TABLE automation_run (
    id TEXT PRIMARY KEY,
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;
INSERT INTO automation_run VALUES('old-films','{"at":"2026-12-26T10:00:00Z"}');
CREATE TABLE webhook (
    id TEXT PRIMARY KEY,
    automation_id TEXT NOT NULL,
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;
INSERT INTO webhook VALUES('webhook_0VdydslcM5axCbP2D','old-films','{"headers":{"x-title":"Salt Meridian"},"content":"{}"}');
CREATE TABLE tag_rule_set (
    id TEXT PRIMARY KEY,
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;
INSERT INTO tag_rule_set VALUES('built-in','{"name":"Built-in rules","enabled":true,"priority":0,"rules":[]}');
CREATE TABLE adapter_fixture (
    adapter_id TEXT NOT NULL,
    name TEXT NOT NULL,
    body TEXT NOT NULL CHECK (json_valid(body)),
    PRIMARY KEY (adapter_id, name)
) STRICT;
INSERT INTO adapter_fixture VALUES('example','feed-signed-out','{"adapter_id":"example","name":"feed-signed-out","function":"feed_request","response":{"status":200,"url":"http://127.0.0.1:9/torrents.php","headers":{"content-type":"text/html; charset=utf-8","set-cookie":"<set-cookie>"},"body":"<html><form action=\"login.php\"></form></html>","state":null},"expect":{"failure":"signed_out"},"kept_at":"2026-12-17T10:00:00Z","by":"user_0VdiXxBmOlyfS6ISf"}');
CREATE TABLE task (
    id TEXT PRIMARY KEY,
    run TEXT NOT NULL,
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;
INSERT INTO task VALUES('task_0VdydslcM5axCbP2E','task_0VdydslcM5axCbP2E','{"id":"task_0VdydslcM5axCbP2E","change":{"kind":"move","title_id":"title_0VdiXxKILCbPcajs5","media_path_id":"standup"},"state":"done","by":"user_0VdiXxBmOlyfS6ISf","queued_at":"2026-12-16T14:49:28Z","ended_at":"2026-12-16T14:49:29Z","files":[{"path":"Paper Lanterns (2016)/Paper.Lanterns.2016.2160p.WEB-DL.DDP5.1.HDR.H.265-GRP.mkv","bytes":0,"method":"rename","seeding":false}]}');
INSERT INTO step_result VALUES('step_result_0VdiYHxRNZ87wngKJ','job_0VdiYHxQU2XywSZjz','{"id":"step_result_0VdiYHxRNZ87wngKJ","job_id":"job_0VdiYHxQU2XywSZjz","stage":"search","step":"indexer example","outcome":"ok","reason":"4 found","happened_at":"2026-12-13T20:46:54Z","detail":{"name":"searched","indexer_ids":["example"],"releases":4,"feed":false}}');
INSERT INTO step_result VALUES('step_result_0VdiYHxRNZ87wngKK','job_0VdiYHxQU2XywSZjz','{"id":"step_result_0VdiYHxRNZ87wngKK","job_id":"job_0VdiYHxQU2XywSZjz","stage":"decide","step":"rule chain","outcome":"accepted","reason":"made up","release_name":"Salt.Meridian.2021.1080p.WEB-DL-GRP","detail":{"name":"judged","indexer_id":"example","level":1,"level_name":"level 1, 1080p","on_target":true,"per_hour":"2.0 GB/h","running_assumed":true,"parts":1,"revision":2,"seeders":40,"size":4000000000,"rules":[],"compared":[{"reason":"hdr_loss","better":false,"decided":"hdr","held":{"level":1,"resolution":"1080p","source":"web_dl","hdr":"hdr10","bytes_per_hour":2000000000,"language":"original","beside_another":false,"tracker":null,"preferred":false},"release":{"level":1,"resolution":"1080p","source":"web_dl","hdr":"sdr","bytes_per_hour":2000000000,"language":"original","beside_another":false,"tracker":null,"preferred":false},"target":{"rate":"2GB/h","tolerance":"20%"},"parts":null}]},"happened_at":"2026-12-13T20:46:54Z"}');
INSERT INTO step_result VALUES('step_result_0VdiYHxRNZ87wngKL','job_0VdiYHxQU2XywSZjz','{"id":"step_result_0VdiYHxRNZ87wngKL","job_id":"job_0VdiYHxQU2XywSZjz","stage":"decide","step":"rule chain","outcome":"rejected","reason":"made up","release_name":"Salt.Meridian.2021.2160p-GRP","detail":{"name":"judged","indexer_id":"example","level":1,"level_name":"level 1, 1080p","on_target":true,"per_hour":"2.0 GB/h","running_assumed":true,"parts":1,"revision":2,"seeders":40,"size":4000000000,"rules":[],"compared":[{"reason":"hdr_gain","better":true,"decided":"hdr","held":{"level":1,"resolution":"1080p","source":"web_dl","hdr":"sdr","bytes_per_hour":2000000000,"language":"original","beside_another":false,"tracker":null,"preferred":false},"release":{"level":1,"resolution":"1080p","source":"web_dl","hdr":"hdr10","bytes_per_hour":2000000000,"language":"original","beside_another":false,"tracker":null,"preferred":false},"target":{"rate":"2GB/h","tolerance":"20%"},"parts":null}]},"happened_at":"2026-12-13T20:46:54Z"}');
INSERT INTO step_result VALUES('step_result_0VdiYHxRNZ87wngKM','job_0VdiYHxQU2XywSZjz','{"id":"step_result_0VdiYHxRNZ87wngKM","job_id":"job_0VdiYHxQU2XywSZjz","stage":"decide","step":"rule chain","outcome":"rejected","reason":"made up","release_name":"Salt.Meridian.2021.720p.HDTV-GRP","detail":{"name":"judged","indexer_id":"example","level":1,"level_name":"level 1, 1080p","on_target":true,"per_hour":"2.0 GB/h","running_assumed":true,"parts":1,"revision":2,"seeders":40,"size":4000000000,"rules":[],"compared":[{"reason":"nearer_target","better":true,"decided":"size","held":{"level":1,"resolution":"1080p","source":"web_dl","hdr":"sdr","bytes_per_hour":3000000000,"language":"original","beside_another":false,"tracker":null,"preferred":false},"release":{"level":1,"resolution":"1080p","source":"web_dl","hdr":"sdr","bytes_per_hour":2000000000,"language":"original","beside_another":false,"tracker":null,"preferred":false},"target":{"rate":"2GB/h","tolerance":"20%"},"parts":null}]},"happened_at":"2026-12-13T20:46:54Z"}');
INSERT INTO step_result VALUES('step_result_0VdiYHxRNZ87wngKN','job_0VdiYHxQU2XywSZjz','{"id":"step_result_0VdiYHxRNZ87wngKN","job_id":"job_0VdiYHxQU2XywSZjz","stage":"decide","step":"rule chain","outcome":"rejected","reason":"made up","release_name":"Salt.Meridian.2021.1080p.BluRay-GRP","detail":{"name":"judged","indexer_id":"example","level":1,"level_name":"level 1, 1080p","on_target":true,"per_hour":"2.0 GB/h","running_assumed":true,"parts":1,"revision":2,"seeders":40,"size":4000000000,"rules":[],"compared":[{"reason":"not_nearer_target","better":false,"decided":"size","held":{"level":1,"resolution":"1080p","source":"web_dl","hdr":"sdr","bytes_per_hour":2000000000,"language":"original","beside_another":false,"tracker":null,"preferred":false},"release":{"level":1,"resolution":"1080p","source":"web_dl","hdr":"sdr","bytes_per_hour":3000000000,"language":"original","beside_another":false,"tracker":null,"preferred":false},"target":{"rate":"2GB/h","tolerance":"20%"},"parts":null}]},"happened_at":"2026-12-13T20:46:54Z"}');
INSERT INTO step_result VALUES('step_result_0VdiYHxRNZ87wngKO','job_0VdiYHxQU2XywSZjz','{"id":"step_result_0VdiYHxRNZ87wngKO","job_id":"job_0VdiYHxQU2XywSZjz","stage":"decide","step":"choose","outcome":"accepted","reason":"made up","release_name":"Salt.Meridian.2021.1080p.WEB-DL-GRP","detail":{"name":"chosen","found":3,"distinct":2,"acceptable":1,"level":1,"level_name":"level 1, 1080p","levels":2,"on_target":true,"largest":false,"decided_by":"distance"},"happened_at":"2026-12-13T20:46:54Z"}');
CREATE TABLE task_counts (
    id TEXT PRIMARY KEY,
    queued INTEGER NOT NULL,
    running INTEGER NOT NULL,
    done INTEGER NOT NULL,
    failed INTEGER NOT NULL,
    canceled INTEGER NOT NULL,
    ended_at INTEGER
) STRICT;
INSERT INTO task_counts VALUES('task_0VdydslcM5axCbP2E',0,0,1,0,0,1797432569);
CREATE TABLE task_title_counts (
    run TEXT NOT NULL,
    title_id TEXT NOT NULL,
    tasks INTEGER NOT NULL,
    done INTEGER NOT NULL,
    failed INTEGER NOT NULL,
    reason TEXT,
    PRIMARY KEY (run, title_id)
) STRICT;
INSERT INTO task_title_counts VALUES('task_0VdydslcM5axCbP2E','title_0VdiXxKILCbPcajs5',1,1,0,NULL);
CREATE TABLE watched (
    title_id TEXT PRIMARY KEY REFERENCES title (id) ON DELETE CASCADE,
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;
INSERT INTO watched VALUES('title_0VdiXxYJJoSKKTmfK','{"at":"2026-12-01T20:00:00Z","parts":1}');
CREATE TABLE cleanup (
    title_id TEXT NOT NULL REFERENCES title (id) ON DELETE CASCADE,
    season INTEGER,
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;
INSERT INTO cleanup VALUES('title_0VdiXxYJJoSKKTmfK',NULL,'{"marked_at":"2026-12-20T20:00:00Z","approved_at":null,"keep":true}');
CREATE UNIQUE INDEX cleanup_of ON cleanup (title_id, coalesce(season, -1));
CREATE TABLE cleanup_deleted (
    id INTEGER PRIMARY KEY,
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;
INSERT INTO cleanup_deleted VALUES(1,'{"title_id":"title_0VdiXxYJJoSKKTmfK","season":null,"at":"2026-12-28T20:00:00Z","bytes":16000000000,"reason":"low_space","files":[],"kept":[],"ended":true}');
CREATE TABLE tuner_search (
    title_id TEXT PRIMARY KEY,
    searched_at INTEGER NOT NULL,
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;
INSERT INTO tuner_search VALUES('title_0VdiXxYJJoSKKTmfK',1797292800,'{"part_ids":["part_0VdiYHxNEmZX8k20o"],"releases":[{"id":"release_ZLqO4WSbJlRsRCeY3","indexer_id":"example","name":"Salt.Meridian.2021.2160p.WEB-DL-GRP","link":"http://127.0.0.1:9/download/43?key=⟦access:key⟧","bytes":16000000000,"seeders":12,"peers":null,"published_at":"2026-12-14T12:00:00Z","ids":{"tmdb_id":900001,"imdb_id":null,"tvdb_id":null},"info_url":"http://127.0.0.1:9/torrents/43","info_hash":null,"category_language":null}]}');
CREATE TABLE last_search_result (
    title_id TEXT NOT NULL,
    asked_for TEXT NOT NULL,
    searched_at INTEGER NOT NULL,
    body TEXT NOT NULL CHECK (json_valid(body)),
    links TEXT CHECK (json_valid(links)),
    PRIMARY KEY (title_id, asked_for)
) STRICT;
INSERT INTO last_search_result VALUES('title_0VdiXxYJJoSKKTmfK','part_0VdiYHxNEmZX8k20o',1797292800,'{"part_ids":["part_0VdiYHxNEmZX8k20o"],"ids":{"tmdb_id":900001,"imdb_id":"tt9000001","tvdb_id":null},"answered":["example"],"releases":[{"id":"release_ZLqO4WSbJlRsRCeY3","indexer_id":"example","name":"Salt.Meridian.2021.2160p.WEB-DL-GRP","link":"","bytes":16000000000,"seeders":12,"peers":null,"published_at":"2026-12-14T12:00:00Z","ids":{"tmdb_id":900001,"imdb_id":null,"tvdb_id":null},"info_url":"http://127.0.0.1:9/torrents/43","info_hash":null,"category_language":null}]}','{"release_ZLqO4WSbJlRsRCeY3":"http://127.0.0.1:9/download/43?key=⟦access:key⟧"}');
CREATE TABLE release_file_list (
    title_id TEXT NOT NULL,
    release_id TEXT NOT NULL,
    body TEXT NOT NULL CHECK (json_valid(body)),
    PRIMARY KEY (title_id, release_id)
) STRICT;
INSERT INTO release_file_list VALUES('title_0VdiXxYJJoSKKTmfK','release_ZLqO4WSbJlRsRCeY3','[{"path":"Salt.Meridian.2021.2160p.WEB-DL-GRP.mkv","bytes":16000000000}]');
CREATE TABLE library_search (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;
INSERT INTO library_search VALUES(1,'{"changed":["profile.1080p","scoring.hdr"],"changed_at":"2026-12-15T00:00:00Z","started_at":"2026-12-15T00:01:00Z"}');
CREATE TABLE library_search_title (
    title_id TEXT PRIMARY KEY,
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;
INSERT INTO library_search_title VALUES('title_0VdiXxYJJoSKKTmfK','{"done":true,"not_searched":"example did not answer","found":[],"answered_at":1797292800}');
CREATE TABLE lets_encrypt_failure (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;
INSERT INTO lets_encrypt_failure VALUES(1,'{"at":"2026-12-19T08:00:00Z","failures":2,"reason":"Connection refused"}');
CREATE TABLE finding_ignored (
    media_file_id TEXT PRIMARY KEY
) STRICT;
INSERT INTO finding_ignored VALUES('media_file_0VdiXxKILCbPcajs4');
CREATE TABLE replace_asked (
    media_file_id TEXT PRIMARY KEY
) STRICT;
INSERT INTO replace_asked VALUES('media_file_0VdiXxKILCbPcajs4');
CREATE TABLE removed_user (
    email TEXT PRIMARY KEY
) STRICT;
INSERT INTO removed_user VALUES('fifth@example.com');
INSERT INTO event VALUES('event_0VeRK9mT3qZ1xYbLc',110,'2026-12-21T12:30:00Z','file_kept','{"name":"file_kept","by":"user_0VdiXxBmOlyfS6ISf","title":{"id":"title_0VdiXxKILCbPcajs5","kind":"film","name":"Paper Lanterns","year":2016,"ids":{"tmdb_id":517573,"imdb_id":"tt5569122","tvdb_id":null},"poster":"https://image.tmdb.org/t/p/w342/salt-meridian.jpg","profile_id":null,"never_upgrade":false,"removed":false,"needs_pick":false,"tags":["2010s","documentary","english","film"],"namesakes":{"place":1,"of":1},"genre":"Documentary"},"media_path_id":"standup","path":"Paper Lanterns (2016)/Paper Lanterns (2016).mkv","dropped":["Paper Lanterns (2016)/Paper Lanterns (2016) DVD.mkv"],"files_deleted":true}');
INSERT INTO event VALUES('event_0VeYL2aV8rW4kNcPd',112,'2026-12-22T19:00:00Z','seasons_deleted','{"name":"seasons_deleted","by":"user_0VdiXxBmOlyfS6ISf","title":{"id":"title_0VdiXxLs7yxtqtXi1","kind":"show","name":"Glass Harbour","year":null,"ids":{"tmdb_id":null,"imdb_id":null,"tvdb_id":null},"profile_id":"1080p","locked":false,"removed":false,"needs_pick":false,"tags":["show"]},"seasons":[2],"files":["/media/standup/Glass Harbour/Season 02/Glass Harbour S02E01.mkv"],"kept":[]}');
INSERT INTO event VALUES('event_0VeSc4kWp7tNdQm2X',111,'2026-12-22T12:30:00Z','indexer_tested','{"name":"indexer_tested","by":"user_0VdiXxBmOlyfS6ISf","indexer_id":"example","hosts":["127.0.0.1"],"unsaved":false}');
CREATE TABLE onboarding_step_passed (
    step TEXT PRIMARY KEY
) STRICT, WITHOUT ROWID;
INSERT INTO onboarding_step_passed VALUES('tracker');
CREATE TABLE list_barred (
    kind TEXT NOT NULL,
    id INTEGER NOT NULL,
    PRIMARY KEY (kind, id)
) STRICT;
INSERT INTO list_barred VALUES('film',9300007);
CREATE TABLE list_identity (
    list_id TEXT PRIMARY KEY,
    place TEXT NOT NULL,
    account TEXT
) STRICT;
INSERT INTO list_identity VALUES('friends','address https://lists.example/friends/json',NULL);
CREATE TABLE feedback (
    id TEXT PRIMARY KEY,
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;
INSERT INTO feedback VALUES('feedback_0VeZr4kWp7tNdQm2X','{"sent_at":"2026-12-26T12:00:00Z","unconfirmed":false,"about":"title_search","kind":"show","happened":"A made-up report."}');
CREATE TABLE prowlarr_left_out (
    site TEXT PRIMARY KEY,
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;
INSERT INTO prowlarr_left_out VALUES('4','{"name":"Tin Harbour News","left_out":"usenet"}');
CREATE TABLE prowlarr_direct_site (
    site TEXT PRIMARY KEY,
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;
INSERT INTO prowlarr_direct_site VALUES('4','{"tracker":"alpha","direct":{"adapter":"unit3d","url":"https://tin-harbour.example/","variables":{"film_categories":"1"}}}');
COMMIT;
