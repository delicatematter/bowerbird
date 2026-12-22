# Compare

Shadow's comparison with the Sonarr and Radarr it runs beside ([#1234](https://github.com/delicatematter/bowerbird/issues/1234)). Crate `bowerbird-compare`. The engine never calls it.

### The poller is the crate's own loop, not a Schedule
**Chose:** `Poller` runs only in Shadow, started from `main.rs`. It reads history every 15 minutes, imports what was added since, and runs the whole Import every hour.
**Over:** a sixth Schedule.
**Because:** Schedules are a fixed list shown in both modes. One that only Shadow runs would need a mode check in Schedules (invariant 7). The cost: no "run now".
**Revisit if:** people want to read their history on demand.

### A failed read is a Warning
**Chose:** a read that fails raises `history_unreadable` for that source, its cause in the message. An answer whose records all fail to decode counts as failed. The next read that works closes it.
**Over:** a log line only.
**Because:** otherwise only the log says why Compare is empty (#1701).

### Only the start poll tries a read again
**Chose:** in the poll at start, a read with no answer or an error answer is tried again after 5, 10, 20 and 40 seconds. Only then is it a Warning. Later polls try once.
**Over:** trying again in every poll.
**Because:** at a host's start the network, or Sonarr itself, comes up a moment after Bowerbird (#1737). Each start raised two Warnings that held for 15 minutes. Later, a source that does not answer is news, and the next poll is the next try. A refused key or an unreadable answer is an answer, so it is not tried again.
**Revisit if:** a short outage mid-run raises Warnings people learn to ignore.

### History is read by time, not by page
**Chose:** each poll asks `/api/v3/history/since` from a minute before the newest record kept (the first time, from 30 days back). Each record is kept once by source and id, and `compare_read` moves in the same transaction.
**Over:** the paged `/api/v3/history`, resumed by page number.
**Because:** a restart or a new build must neither read a record twice nor skip one. Pages are offsets: deleting a series deletes its history and shifts every later page. A time is a key, and the minute's overlap covers a record written late in the same second. A quarter hour of history is a small answer.
**Revisit if:** a poller is down long enough that one answer gets large (it is read whole, up to 256 MiB).

### Their history is read back 30 days
**Chose:** a source with no `compare_last_read` row, one that never answered, starts its read 30 days back. A record kept without its size gains it when read again.
**Over:** reading back at every start; a table marking the read back done; a setting; waiting for both sides to act on the same film or episode.
**Because:** their history holds weeks of grabs, and judging their names costs no Tracker call (#1771). A read back at every start fetches weeks of records, each with its show and episode attached. The last read already says a source answered, in the transaction that keeps its records. A store that read before this is read back by deleting its `compare_last_read` rows. Adding a size to a kept body changes no stored shape.
**Revisit if:** 30 days of a large library nears the 256 MiB answer limit.

### The last read is stored
**Chose:** each poll that answers writes its time to `compare_last_read`, in the transaction that moves `compare_read`. `compare_list` serves both and `late`.
**Over:** keeping the time in the poller's memory.
**Because:** the read point stays put on a quiet night, so it cannot tell a quiet night from a stopped reader. A time in memory is lost at a restart, and a source down since then would have no last read to show. A new table needs no change to a stored one.

### What is kept of a history record
**Chose:** `grabbed`, `downloadFolderImported` (`imported`), `downloadFailed` (`failed`) and a file deleted for `Upgrade` (`deleted`). Each keeps the ids that join it, the release name, Quality, size, indexer name, `guid`, info URL and download id; a grab also its `releaseSource` and custom format score. A link is kept with its secret parameters redacted, and left out when another part of it looks like a key. Their `downloadUrl` is not kept: nothing reads it. Renames, ignored downloads, folder imports and other deletes are left out.
**Because:** where only they grabbed, Compare must say whether Bowerbird saw their Release (#1234). Their cell's why is what their history gives: what found the grab, and its score (#1778). That match uses the site's own id where they give one, else the name. A Prowlarr or tracker link carries a key or passkey, which the store must not hold.

### A row is joined by ids both sides hold
**Chose:** a film joins by TMDB id; an episode by its show's TVDB id with season and episode number. Consecutive episodes whose two sides name the same Releases fold into one row.
**Over:** joining by name; one row per episode.
**Because:** names differ between their metadata and ours, and these ids are in both stores. Folding makes a season pack one row instead of ten.
**Revisit if:** a show Bowerbird follows by another id than TVDB.

### Why Bowerbird chose nothing, from what it stores
**Chose:** `compare_list` looks up their grabbed Release by name, case aside, in the Part's Refusals and in its Jobs' `rule chain` steps. A match reads Refused, Ruled out, Choosing or, when the Job ruled it out as `not_upgrade`, Same file, and the row reads Matched. Otherwise it looks in the Title's Feed rejects: first by their `guid` or info URL against ours, then by name, case aside. A match reads Ruled out, `by` that Feed, with `release_explain`'s answer now as the reason, but only when that answer turns it down. A passed-over one (its Tracker not used for the Title), or one naming an episode the source did not list (`not_listed`), gives that as the reason, judged when the Feed showed it. No match reads Not seen.
**Over:** also looking it up in `release_seen`; asking `release_explain` for a Job's Release too; matching a Feed reject by their indexer's name.
**Because:** a Job's stored step says why it lost when it was judged; a Feed reject keeps no verdict except `passed_over` and `not_listed` (wants.md), so only `release_explain` can answer. Those two are facts of the poll: judged again, a Tracker may be used for the Title, or the source may list the episode, by then. It reads the stored Title by its id, as a search does, but cannot see the Indexer, so a reject it would take has no reason rather than a winner's words. The `release_seen` ids hash our Tracker id and the site's torrent id, and their history gives neither. Their indexer's name is theirs, not our Tracker id; a site link names the Tracker already.
**Revisit if:** their links rarely equal ours, so a name match picks another Tracker's copy.

### A Not seen row carries a verdict on their Release
**Chose:** `compare_list` judges each Not seen row's Release through `bowerbird_rules::judge`, the path `release_explain` uses. It gives the stored Title (aliases, Tags), their grab's size, the row's Part count and the file held at their grab. It judges every row off the store, because the counts read them all.
**Over:** a judge of Compare's own; judging only the rows served; asking a Tracker.
**Because:** one path keeps one set of rules (#1771). The held file is measured by `bowerbird_engine::held_measured`, Decide's measure: a multi-episode file's bytes split across its Parts, over its own running time when its container gives one. The costs: the Rule `same_named` sees no other Title, so a name two Titles share reads Takes where Decide refuses it. The held file is weighed as an open Want weighs one, so a done Want's same-Level upgrade can read Takes.
**Revisit if:** the trial shows a verdict and Decide disagree.

### Not listed is read from when the Part was made
**Chose:** a Not seen row reads Not listed when its Title's id was made before their grab and its Part's id after. Ids sort by when they were made (`made_at`).
**Over:** a stored listing time; reading every Part as listed always.
**Because:** the store keeps no listing time, and a new field would be empty on every Part already stored. A Title made after their grab, as a read back's mostly are, is judged instead: Bowerbird did not know it then. The cost: a Part made again under a new id reads the newer time.

### Not wanted is read from the Want now
**Chose:** Not wanted is read from the Want's Scope as it is now, before every other cause. A Part narrowed out of the Scope reads Not wanted because `apply_scope` skips it.
**Over:** reading what the Want was at their grab.
**Because:** the store keeps a Want's Scope, not its history. Reading it at the grab would mean replaying `want_canceled` and the Scope changes from the Event log. The cost: a Want canceled after their grab reads Not wanted, though Bowerbird was looking then.
**Revisit if:** people cancel a Want often after the other side grabbed it.

### A held file is judged as it was at their grab
**Chose:** a Part that held a file at their grab reads Not wanted when the Want looked for nothing better than it. The rule is `search_now`'s, from `bowerbird_engine::looks_for_better`: an open Want takes what its Profile wants better; a done one only a higher Level. The file is the one recorded by then that no scan had found gone and no upgrade had replaced. The Want's state and a Pick Release are read now. This check comes before Refused, so a refused Release over a good-enough file reads Not wanted.
**Over:** a cause of its own (`good_enough`); judging the file held now.
**Because:** the most common row only they grabbed is a film they grabbed while it was missing. The scan adopts their file after, so the file held now would read Not wanted, though Bowerbird was looking. The costs: a file recorded again at its own path keeps only its newest record, so before that it reads as no file, and the grab reads Not seen. A file that went missing before their grab and came back after loses its `gone_at`, so it reads as held at the grab.
**Revisit if:** Radarr or Sonarr often upgrade a file in place under the same name.

### A Shadow choice just before the window still counts
**Chose:** `compare_list` reads both sides from a day before `since`. A row needs a Shadow choice or a grab inside the window.
**Over:** reading only the window.
**Because:** a Shadow choice at 23:50 and a grab at 00:10 would read as theirs alone in a window that starts at midnight.
**Revisit if:** the two sides often pick more than a day apart.

### A choice only Bowerbird made reads its kind off Decide's comparison (#2609)
**Chose:** the kind, the chosen Level and Decide's reason come from the Job's latest accepted `rule chain` step for that Release. The kind reads the Levels of the comparison that covers the Part (`Comparison::covers`). A Part no comparison covers reads Missing when no file was held at the choice (`media_file::on_disk_at`), else no kind. Higher level needs the chosen Level above the held one, or a held file that meets none.
**Over:** judging the held file again under today's Profile; the Job's `shadowed_over`.
**Because:** a second judging disagreed with the comparison beside it: one pack's rows read two kinds. A Profile or file change judges a waiting choice again and writes a new step, so the step is already today's reading. `shadowed_over` holds the files of the Job's latest choice only.
**Revisit if:** a step's comparison stops covering every held Part it takes.

### A waiting choice is judged again from what it was judged from, kept in memory (#2542)
**Chose:** each round compares a waiting Shadow choice's Profile and its Parts' live files with what this process last judged it from.
**Over:** a stored fingerprint (a store change); hooks on every write of a Profile or a media file (many writers, one missed is a stale choice); judging every choice every round.
**Because:** it reads the facts Decide reads, so no writer is missed, for one short read per choice per round. Judging runs off the store lock and each choice writes in its own short transaction. Measured on a release build: a round over 100 waiting choices takes 0.07 s, 0.11 s when a start judges all 100 again, 0.32 s when a saved Profile ends all 100.
**Revisit if:** that read shows in a round's time.

### Their cutoff comes from the hourly Import's read
**Chose:** the Import hands back each file's `qualityCutoffNotMet`, and the poller keeps it in `compare_cutoff`. A whole read replaces a source's set; one stopped short only adds and updates. The row reads their file now.
**Over:** a read of Compare's own; the file they held at Bowerbird's choice.
**Because:** the Import already reads every film and episode file each hour. A second read doubles the calls to Sonarr, two per show. Their history keeps no cutoff, so the word at the choice is not there to read. The cost: the word is up to an hour old. `qualityCutoffNotMet` covers quality only, so Cutoff met can still mean they would upgrade for a custom format score. It already follows the profile's upgrade switch: with upgrades off, `qualityCutoffNotMet` is judged against the profile's first allowed quality, not its cutoff.

### Go Active's plan counts each choice once
**Chose:** `shadow_plan` puts each waiting choice under the kind most of its Parts get, its whole size there, and counts each held file it replaces once.
**Over:** a line per Part, the size split between kinds.
**Because:** a pack over held and missing episodes is one download. Splitting its bytes would show sizes no Tracker gave.

### A name differs only by season and episode
**Chose:** `named_differs` is true when a name's season and episode cover none of the row's episodes. A pack covers its season. A name with only an Absolute number or an air date never differs.
**Over:** also comparing Absolute numbers against the Parts'.
**Because:** a row is keyed by season and episode, and the scene numbering gap (#1518) is about seasons. Absolute numbers would need each Part's from the store, and anime already follows the source's (#1349). `named` still shows them, so an agent can count them by eye.
**Revisit if:** the trial shows anime grabs filed under another episode than their number.

### Compare searches for a grab Bowerbird has no choice for
**Chose:** one search per grab (a film, an episode, or a pack's episodes of one season) through `Engine::release_list_held_at`: the Release list's own operation, judged against the file held at their grab. Only where Bowerbird holds a file now, wanted better than the one held at their grab, and made no Shadow choice from a day before it. Only for grabs since reading began (`compare_began`) and within a day: the first read goes back 30 days (Read back), and those grabs cost no Tracker call. Kept per record in `compare_search`, so no grab is searched twice.
**Over:** leaving it to the engine; a ranking of Compare's own; searching every grab Bowerbird chose nothing for.
**Because:** a film added there is grabbed within a minute, and its file is often there before the next poll. The engine then never searches it, and Bowerbird's side read nothing, with nothing to compare (#1774). A Part still missing is the engine's own to search: a Compare search there would ask the Trackers twice. A Title not matched yet has no episode Parts, so its grab waits for a later poll. Older history is left alone, since what the Trackers list has moved on.
**Revisit if:** the engine is often slower than their download, so a missing film's row has neither side's choice.

### A search that takes nothing is why Bowerbird chose nothing
**Chose:** ruled out `by` `search`, with the reason their Release was ruled out when it was among the answers. Their Release not among the answers reads Not seen, on the row and on their line (`seen: false`). A search refused, or with a Tracker that failed, claims neither: `seen` is null and the row keeps its other cause.
**Over:** matching their indexer's name to one of Bowerbird's Trackers.
**Because:** their indexer's name is theirs, not a Tracker id (see 'Why Bowerbird chose nothing, from what it stores'). Whether the search listed their name is what Bowerbird can measure, and it is what keeps a Release only they could see from reading as a fault of the choice. A Tracker that did not answer may carry it, so only a full answer says Not seen.

### Two outcomes, and what differs as fields
**Chose:** a row is Matched when the latest choice and their latest grab have the same name, case aside. Otherwise it is Differed, and `differs` lists the release, the quality, the HDR, the Tracker, the size, or the side that chose nothing. Each cell says why: their history's quality, indexer, source and score, or why they chose nothing; Decide's Level, reason and what the choice replaces, or why Bowerbird chose nothing.
**Over:** four outcome words over two logs set side by side.
**Because:** a product decision. No outcome is stored: each call works it out, so the old words leave with no mapping.

### Quality differs by what both names read to
**Chose:** both Release names go through Bowerbird's Parser; their source, resolution and remux are compared.
**Over:** their Quality name against Bowerbird's Level.
**Because:** their Quality names and a Profile's Levels are different scales, and one Parser reads both names the same way. The cost: a name the Parser misreads differs falsely.

### HDR differs as its own field; codec and audio stay out
**Chose:** each line carries the HDR its name reads to. `hdr` differs when the two lines read another HDR, or one reads none. It is listed apart from `quality`.
**Over:** folding HDR into `quality`; also comparing codec and audio.
**Because:** HDR alone can be why the sides chose differently chose an SDR one (#1949). Their Quality name does not carry HDR, so each cell shows the HDR its own name reads to. Folded into `quality`, a row differing only by HDR would mark two equal quality words. An HDR release names its HDR, so a name with none is SDR. Names often leave out codec and audio, so a missing one says nothing.
**Revisit if:** the trial shows HDR rows differing on names that leave their HDR out.

### The Tracker is matched by name
**Chose:** their indexer is Bowerbird's Tracker when either name, in letters and digits before any bracket, holds the other. A size or a Tracker only one side gives never differs, so a search's line never differs by Tracker.
**Over:** matching the site links.
**Because:** a Shadow choice keeps its Tracker id, not its link. Prowlarr names a site `Site (Prowlarr)`.
**Revisit if:** the trial's indexer names rarely hold the Tracker ids, so every row differs by Tracker.
