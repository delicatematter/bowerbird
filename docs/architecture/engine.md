# Engine

### Resume by unit, not by Step
**Chose:** a Job persists at three points: the chosen Release (after Search and Decide), the client's download id (after Fetch), and the end (after Process and Place). A restart reruns the unit it stopped in.
**Over:** persisting after every Step.
**Because:** searching again is harmless, and unpacking again reads the archives the client still holds. Writing a unit's step results in one transaction with the state change means a half-run unit leaves no trace to explain away.
**Revisit if:** a unit gets expensive to repeat, e.g. a long unpack.

### One step result per Release in Decide
**Chose:** each Release gets one `rule chain` step result; every Rule's Decision sits in its `detail`, rejects included, since `bowerbird_rules::ChainDecision::of` runs every Rule (rules.md).
**Over:** one step result per Rule per Release.
**Because:** a search returns dozens of Releases and the Rule chain runs several Rules, so per-Rule rows bury `job_get` output. The reason line already names the Rules that lost it.
**Revisit if:** someone needs to query step results by Rule.

### Search and Decide steps carry typed detail
**Chose:** a typed `StepDetail` on Search and Decide step results; in `decided_by`, the same Release from another Tracker is not a rival.
**Over:** free JSON in `detail` and a reason string per step.
**Because:** the Activity page groups Releases and says why one won; parsing reasons would tie it to their wording, and the UI types are generated from the schema.
**Revisit if:** Fetch, Process or Place need grouping too.

### Among equals: the Revision, seeders, the Release id
**Chose:** after Level, score and the larger ([choosing.md](choosing.md)), `bowerbird_rules::Rank` takes the higher Revision, then more seeders by order of magnitude, then the lower Release id. Decide, `release_explain` (which has no Tracker, so skips the Tracker's number) and the Feed's pick share it.
**Over:** the first found (Trackers in id order, each in its listing order); exact seeder counts.
**Because:** a PROPER fixes a broken release, and a healthy torrent finishes. Magnitudes keep 51 against 50 from deciding anything. A Tracker a person prefers gets points in the Tuner, which rank above all of these; `searching.priority` went in #3083. Unknown sits above none because a site may omit seeders, while none is a dead torrent. The Release id makes the pick independent of which Tracker answered first, so the same inputs always give the same pick.
**Revisit if:** seeders should outrank closeness to the target.

### Only a Feed's find waits; a search chooses at once ([#1386](https://github.com/delicatematter/bowerbird/issues/1386))
**Chose:** a Job whose Releases a Feed offered (`JobRow::fed`: `offered` with no `found_by`), and whose Decide finds something better than what is held with its choosing time ahead, stays at Decide with `job.choose_at`, the first better Release's publish time plus `wait_for_better`, and keeps every acceptable Release in `collected_release`. It searches no more; the Feed hands it what else appears for its Parts and moves `choose_at` earlier, never later. At `choose_at` the worker chooses from what was collected, and the rows go. Every other Job chooses at once: a search on adding a Want, on a Profile change, by hand or by the schedule, and a Job judging what another Job found. A search by hand (`job::ask`) empties a waiting Feed Job's `offered`, so it searches the Trackers and chooses at once among that and what it collected; a Profile change judges what was collected again and chooses. The backlog search and the missing search skip Parts a running Job holds, so they never touch a wait; a season pack another Job takes still takes the waiting episodes (below).
**Over:** counting the wait from publish time whatever found the Release; a stored flag for an ask.
**Because:** the project: asking is the sign it is wanted now, and only a Feed's find is not urgent. A restart must not lose a pending choice, and a second search costs Tracker calls for what the Feed already brought. A choosing Job with no Feed's `offered` is one a person asked to search; so emptying `offered` is the whole ask. At most 100 rows per Part, the best by Decide's rank, and a sweep each tick of rows no choosing Job holds, keep the table small. Pruning and the Want page rank as Decide does, `full_season` read from the name; Decide ranks again at `choose_at` with it.
**Revisit if:** a Feed that misses releases leaves a choosing Job with less than a search would find.

### A search that finds nothing again folds into the last Job
**Chose:** a Job that ends `failed` without ever choosing a Release, for exactly the Parts the previous Job for them held, which ended the same way, replaces it: the count of `searches` carries over, and the earlier Job and its step results go. When the Search asked the Trackers or took a Feed's Releases, each Part's `searched_at` is stamped; judging what was collected again, or finding no Tracker, is no search.
**Over:** a failed Job per search, bounded by Retention; a search record on the Part and no Job until something is chosen.
**Because:** the backlog search reaches a Part nothing finds about daily, and Retention keeps every Job of a Wanted Title, so failed Jobs grew for as long as the Want lasted. Folding keeps the Job, which `job_list`, Activity and pacing already read, and says how often it looked; a Part's `searched_at` lets `want_list` say when it last looked without reading Jobs below the engine. The backlog search still paces from Job history, which also knows a Job is running; the two can differ by a Job's run time. Any other outcome (a choice, a Refusal, a Part let go) breaks the run, so a new Job tells something new. Nothing found, every Release rejected or refused, and a Tracker down all fold: the kept step results say which.
**Revisit if:** people need each fruitless search's results, e.g. to see when a Tracker started failing.

### A search that takes nothing stays `failed`; its outcome is read from its last step
**Chose:** the Job state stays `failed`. `want::ended_outcome` reads the newest step: a `choose` miss is `nothing_found` or `none_fit` once a Tracker answered, and anything else is `failed`. `job_list`, `job_get`, the Want's last attempt and the metric all ask it.
**Over:** a `nothing_found` Job state.
**Because:** folding, pacing, the backlog search and the canceled reading all key on `failed`. A new state would touch each of them. The miss's step already holds the facts, so Jobs stored before read right with no rewrite.
**Revisit if:** something other than a page needs to filter Jobs by outcome in SQL.

### Matching is not a Job Step
**Chose:** `want_search` refuses a Want not yet matched. The worker matches them on its own schedule, outside any Job, writing through `want::match_title` as `want_match` does.
**Over:** a match Step at the start of every Job.
**Because:** matching writes Titles and Parts, not one Part's attempt. One writer of Parts keeps the two paths from disagreeing.
**Revisit if:** agents keep calling `want_search` on unmatched Wants.

### A refused match is not a failed try
**Chose:** a match the Metadata source's Rate limit refused (a pause from a 429, Retry-After or 5xx, a queue too long, a spent quota) records `refused_until` and is tried again when that ends, without adding to the backoff; any answer from the source backs off as before. The Call budget spaces the Titles a refusal held.
**Over:** the match backoff for every failure, which left a first scan's shows blank for an hour after a one-minute pause (#573).
**Because:** a refused call asked the source nothing, and the source said when it can be asked. A 5xx counts as a pause because the HTTP client already pauses a Metadata source on one, so a source that stays down is asked once per pause, not per Title.
**Revisit if:** a source down for days keeps hundreds of attempts rewriting every pause.

### Follow Feeds; search on add, without a Feed, and in the backlog search
**Chose:** a Part is searched once when it becomes missing (a new Want, a Part just out) or its Title takes a Profile that wants better than its file, then only by the backlog search (`schedules.search_every`, oldest searched first, a Part at most once a day) and by Feeds. While any Tracker has no usable Feed (none configured, or its last poll failed), every missing Part last searched before a `missing_search` run is searched again ([schedules.md](schedules.md)). Release dates schedule nothing.
**Over:** the back-off by age and the fresh window (#168), and a separate upgrade timer.
**Because:** BEHAVIORS.md 3.1: releases are followed, not hunted. A Feed sees every new Release at the cost of one request per poll; searching the catalog on a timer costs a request per Part and still misses what appears between searches. The backlog search covers what a Feed cannot: Releases from before the Want, and Feeds that moved on while Bowerbird was down. A fallback search asks every Tracker, not only those without a Feed, since a Job has no notion of which Trackers to ask; the backlog search's rate bounds the cost.
**Revisit if:** Trackers with Feeds notice the fallback's daily searches; give a Job the Trackers to ask.

### Only a Want looks for better; the schedule leaves a done one to the Feed
**Chose:** the backlog search looks for a better copy of a held file only while its Title's Want is open (`want::available`, `want::is_open`), or for a file off target (next decision). A done Want's better file (`want::available_done`, `CompiledProfile::upgrade`) comes from a Feed Release, after the usual wait, and so does an ask: a search by hand, a new Profile, upgrades turned back on (#1790), a `want_add` that reopens the Want (`search_now`, #1365), or one that brings back a canceled Want done at once (#2437). A canceled Want, or a Title with no Want, takes nothing. Nor does a held file of a Title set Locked; an upgrade running when it is set stops as one whose Parts are no longer wanted, unless it is a pick (#1780).
**Over:** upgrading every held file whose Title has a Profile, Want or not; never upgrading a done Want; leaving a done Want's ask to the Feed alone.
**Because:** the project (#1057): chase the top Level only while the Want is open, and a done film should still get the 4K that comes out years later. A Feed is read anyway, so a done Want's other upgrades cost no request to a Tracker on the schedule; only the Titles a Feed Release may match grow. An ask is the sign it is wanted now (#1386), and with the Feed off nothing else would ever bring it. A file that meets no Level moves up to any Level (rules.md).
**Revisit if:** done Wants' files below the top Level or in a later language make the Feed's matching slow.

### The backlog search also takes a fulfilled Want's file off target (#2142)
**Chose:** the backlog search also takes each fulfilled Want's Part whose file is off its Level's target (`backlog_wanted`), after every other Part and never while catching up. Such a Want takes a Release at the same Level scoring at least `engine.min_increase` more (#2657, #2756).
**Over:** leaving an off-target file to the Feed alone, as other done Wants are.
**Because:** a product decision. The cost is up to the full backlog pace, about 96 searches a day, while any Part is off target: the ceiling missing Parts already use. Adopted files outside the bands are searched too.
**Revisit if:** off-target Parts crowd out missing ones, or the Tracker load is too high.

### A new Profile searches at once; it is the Want's
**Chose:** a new Profile, by `title_set`, `want_set` or a repeated `want_add`, judges choosing Jobs again and chooses at once, and searches missing Parts and held files it wants better than at once. `title_set` refuses a Profile for a Title with no Want, naming `want_add`.
**Over:** leaving held files to the backlog search (up to a day later); a Profile on a Title nobody asked for.
**Because:** BEHAVIORS.md 2.8: changing the Profile is asking. The Jobs search through the Trackers like any other, so the Rate limit holds. One Title has one Want for life (#1057), so its Profile is that Want's. A repeated `want_add` naming another Profile reaches `want_set` through `want::AskAgainOf`, which the Engine gives the store area at startup (#860); one path judges and searches. With no new Profile, a `want_add` that reopens a done Want searches through it as `want_search` does. Turning locked off with `title_set` searches the same way, under the same Profile (#1790): whoever set it, nothing else would search before the backlog search, and never for a done Want.
**Revisit if:** a Title nobody asked for should still be upgraded.

### An ask searches what it brings into the Scope at once
**Chose:** a Part an ask moves to `missing` (`want_add`, `want_rescope`, Import's widening) is marked `PartRecord::asked`, and the worker searches it at the start spacing whatever its Jobs; the next search Job to start for it clears the mark. Parts already in the Scope keep the backlog search's rest (#1232).
**Over:** comparing the ask's time with the last Job's; an in-memory list of asked Parts.
**Because:** Jobs are stamped by the wall clock, so a time compare is a tie within a second and either misses the ask or searches again and again. A list in memory is lost on a restart, and the Part then waits up to a day for the backlog search. Since it is cleared when the Job starts, not when it searches, a Job failing at once (no Tracker) is still one try per ask. A Feed's Job does not clear it: it judges only what the Feed offered.
**Revisit if:** something other than an ask should search a Part at once.

### A choice judged under an old Profile is dropped at the write
**Chose:** the worker's Search or Decide write re-reads the Title's Profile and the Job's `choose_at` in its transaction; if either moved since it read them, nothing is written and the Job is advanced again from the top, searching again when it was searching (#397). A Feed poll writing to a choosing Job and `title_set` judging one again make the same check, `title_set` comparing what the Job collected too; on a change, each judges again from a fresh read (#674).
**Over:** holding the store across the search; passing what was found into the second judging; `title_set` replacing only what it read and keeping a Feed's later additions unjudged.
**Because:** a search awaits Trackers and their Rate limits outside the store, and the store has one connection. A Profile change mid-search is rare, so a second search costs little, and every Tracker call still goes through its Rate limit. Judging collected or Feed Releases again asks no Tracker, and a kept addition the new Profile never judged could leave `choose_at` where the old one put it.
**Revisit if:** Profile changes become frequent enough that the repeated searches show in a Tracker's budget.

### A Feed match is a Job that judges what the Feed offered
**Chose:** a `follow` pass reads every Feed, then judges all their new Releases together against every Title each names (by `title::comparable`, over name and aliases); where Decide accepts one, a Job starts with the accepted Releases stored on it (`job.offered`). Its Search step judges those instead of asking the Trackers. The column is cleared once a Release is chosen, so a Refusal searches for real. Releases for different Parts of one Title start a Job each (#1017): the best accepted Release's Parts get a Job with every accepted Release holding any of them, and the rest go round again. A Release holding two episodes outranks either single, so they share its Job; a single for an episode outside it gets its own.
**Over:** grabbing at the poll, outside a Job; a search per match; judging each Feed as it is read.
**Because:** one path, Decide in a Job, picks and explains every grab, and a Feed's Release is already in hand. Judging at the poll keeps a Feed full of rejects from starting a Job each. Judged one Feed at a time, the first Feed's Job is not choosing yet when the second's Releases come, so they reached no Job (#726); judging the pass together has a cost: a failed judgment leaves every Feed of the pass for the next. A later pass's Release for a Job's Parts, by where the Job is: not yet judged (Feed-started, at Search, no `choose_at`), it joins `job.offered`, and a worker that read `offered` before finds it moved in its own write and judges again (#847); choosing, it joins the collection; chosen (Fetch, Process or Place), it joins the Job's `alternatives` (below); ended between the pass's read and its write, it reaches no Job, and the Job's Parts wait for the backlog search. Yet to search (`JobRow::unsearched`), it joins `job.from_feed`. The Job judges those with what its search finds, chooses at once, and forgets them; the moved check covers `from_feed` too (#1489). A search a person asks for (`job::ask`) moves a waiting Job's `offered` into `from_feed` for the same reason: a Tracker's search often does not list a new Release yet (#1669). An `offered` would turn its search into judging that one Release. Dropping it would lose it for good: a Feed shows a Release once, and a fulfilled Want is searched only for a file off target. Not yet judged also covers a Feed-started Job held at Search by the Rate limit or a Tracker error; joining `offered` there is right, since its judgment is still to come.
**Revisit if:** offered Releases go stale before the Job reaches Fetch, e.g. while the Job waits on the Rate limit.

### A placed Job's alternatives are judged as a Feed's Releases ([#1448](https://github.com/delicatematter/bowerbird/issues/1448), [#1469](https://github.com/delicatematter/bowerbird/issues/1469), [#1668](https://github.com/delicatematter/bowerbird/issues/1668), [#1724](https://github.com/delicatematter/bowerbird/issues/1724))
**Chose:** a Job that places keeps its `alternatives` on the ended record. The next worker round judges them against what is now held, as a Feed's new Releases, and then clears them. One still better starts a Feed's Job, which waits `wait_for_better` from its publish time. Every round scans for them, so a restart between the placing and the judging loses nothing. While the Job downloads, a Feed's Release is ranked against the kept ones, which are judged again for that. Past `job::ALTERNATIVES_KEPT`, the worst go, never the newcomer for being new. A Job that takes a Part hands its Feed's Releases to the taker unjudged (`job::apply`), so they are kept past the cap until the next Feed offer ranks the list (#1724).
**Over:** judging them in the placing write's wake, in memory; scanning only after a placing, behind an in-memory flag; letting the Feed see them again; turning a Feed's Release away when the list is full; judging a taken Job's Releases inside `job::apply`.
**Because:** a Feed marks a Release seen once a Job takes it, and a better copy usually lands minutes after the first (choosing.md). Judged in memory, a restart in that window lost it until the backlog search, a day or more later. The scan reads the whole `job` table, as `job::running` already does every round. They are not kept as Feed rejects: their Job's Decide accepted them, and some came from a search. A popular episode's search fills the list, so a full list that turned newcomers away lost the better copy for good. Ranking costs one Decide over at most 20 Releases per offer to a downloading Job, more after a take. `apply` runs in a store transaction with no Profile or Tracker order to rank by.
**Revisit if:** that Decide shows in a Feed poll's time.

### The backlog search's clock is stored and hurries after a gap
**Chose:** one search every `schedules.search_every` (`15m`), or every 2 minutes for 12 hours after a gap opens; during catch-up a Part last searched before the gap opened is due whatever its rest. The last search's time is kept in the `comb` table (its stored name) with the season searches below, read at its first use after a start (#1784). The spacing is read at each check, so a gap or a saved `schedules.search_every` counts from that search; a gap is in the `feed` table.
**Over:** the clock in memory, so a restart searched at once.
**Because:** a well-behaved peer spends no call on a restart: the Tracker call count across one equals the count without.
**Revisit if:** a backlog search write shows in a round's store time.

### The backlog search asks for a season, then alone for what it left
**Chose:** when the backlog search reaches a season with more than one episode missing, or held and wanting better, it asks for the season once (#1641). Each episode that search left wanting goes next, alone, one per backlog search spacing, ahead of the queue. A search you ask for, or a new Profile, groups the same way and hands its season searches to the backlog search (#1645). Which Parts a season search asked for is kept in the `comb` table until the backlog search's minimum interval passes, a day by default (`BacklogSearch::after_season`).
**Over:** one search per held episode; searching the leftovers at once, inside the season's Job or the ask; the season search in memory.
**Because:** some Trackers list a season pack only under the season, so episode searches never find it. One season search costs one call per Tracker, not one per episode. Some Trackers list single episodes only under the episode, so a season search alone could miss them for good. Searching the leftovers at the backlog search's spacing keeps its pace, even after an ask. Job history shows the leftovers unsearched, so only the backlog search's own record keeps them past a restart (#1784).
**Revisit if:** a Tracker's season search lists single episodes too, so the alone searches only repeat it; or a large backlog no Tracker can fill slows the queue: a season of N leftovers costs N spacings before the queue moves on.

### Paced starts, not queued requests
**Chose:** the worker starts at most one search for a Part never searched or for the no-Feed fallback, and one match, per minute, most overdue first. The backlog search has its own rate. For Trackers and the Metadata source the Rate limit is the backstop.
**Over:** starting every due Part at once and letting the Rate limit queue them.
**Because:** a library of hundreds of Wants would otherwise burst at every Tracker after a restart or an import, and queued requests hold Jobs in `searching`.
**Revisit if:** one spacing is wrong for both Trackers and the metadata source.

### A missing plugin fails its Step, not the start
**Chose:** the download client is an `Option` in `Plugins`; without one, Fetch fails and says so. With no Tracker the worker starts no search at all, and `want_search` starts none either.
**Over:** refusing to start `serve` until both exist; letting the worker start Jobs that fail at once.
**Because:** Trackers come from Config, which can be empty at start, and `serve` must be up for setup to add them. Pacing reads Job history, where a Job that failed at once looks like a search, so Wants imported before the first Tracker would wait until the backlog search reached them instead of being searched at the start spacing (#535).
**Revisit if:** a deployment should refuse to run without a download client.

### Unpack into the Media path, then move
**Chose:** a Processor reads the Download's files where they seed and writes what it makes into the Job's Unpack folder at the root of the Media path the Title goes to; Place moves each made file into the Library (`move`, a rename, before the Media path's own methods) and places the Download's loose files straight from the Download. When the folder is removed: [file-safety.md](file-safety.md).
**Over:** copying the Download into a folder to unpack in; unpacking beside the archives; a folder under the state folder.
**Because:** a product decision. The Media path is the one place sure to share a filesystem with the destination, so the video is written once. Beside the archives it would write into a folder the client owns and often cross to another filesystem, writing it twice; the state folder is usually another filesystem too. Hidden, the folder is never adopted by a scan; a crash's leftover is removed at startup.
**Revisit if:** a Processor needs to change a Download file rather than make new ones.

### Process and Place run apart from the round, one Job at a time ([#1465](https://github.com/delicatematter/bowerbird/issues/1465))
**Chose:** a Job's Process and Place (unpack, Verify, a copy across file systems) runs in a task of its own, the file work, while the round goes on. One Job's file work runs at a time. Nothing about it is stored: a restart runs Process and Place again from the top. Nothing cancels it (`want::MOVING`); a Title removed or a Want canceled just before still waits for the file work to end, and what it placed by then is recorded.
**Over:** awaiting it in the round; any number at once; aborting the task on a cancel.
**Because:** a large season pack unpacks for minutes, and every other Job stood still meanwhile. One at a time keeps two unpacks from both passing Unpack's free-space check and filling the disk together, and keeps the disk to one long writer. An abort cannot stop the blocking unpack thread, and it could cut a placement between its rename and its record.
**Revisit if:** a Job with no archive waits long behind another's unpack.

### Indexers through a closure, Profiles, the Library, the Matcher and Parsers direct
**Chose:** `Plugins.indexers` is a closure, over `bowerbird_indexers::Indexers::indexers` in `main.rs`; Profiles (`bowerbird_rules::Profiles`), media files and the Matcher (`bowerbird_library`, `match_files`) and Parsers (`bowerbird_rules::parser::for_kind`) are concrete crates the engine depends on.
**Over:** one pattern for both, either all plugins or all direct dependencies.
**Because:** the engine stays off `bowerbird_indexers` and its protocols, and its tests hand it fake Indexers. Rules, the Library and the Matcher have one implementation each and no test fakes them, so a trait would only hide it. `for_kind` is the one place a Kind picks its Parser, shared with `release_parse` and `release_explain`. A new per-Kind piece follows the same test: a plugin if tests fake it, a `for_kind` function if not.
**Revisit if:** a Kind needs a Parser or Matcher that tests must fake.

### A Part with a media file stays available
**Chose:** while a Part has a live media file, every Job transition leaves it `available`; an upgrade shows as its running Job (`job_list`, `title_get`'s `jobs`) and its Download progress, kept on the Part as any Download's is.
**Over:** `searching` and `downloading` during an upgrade.
**Because:** the file is in the Library the whole time, and a failed upgrade would otherwise send the Part to `missing`.
**Revisit if:** a reader of Part states alone has to tell an upgrading Part from an idle one.

### Retire the old file after the commit
**Chose:** the new file is placed, then recorded with the old rows marked `replaced_by` in one transaction, then the old files are removed. Every other live file of the Part is retired, a second adopted edition and every piece of a joined film included (library.md, films in pieces). A new file taking the old one's name replaces it in one rename once it is whole, so a failure keeps the old file ([file-safety.md](file-safety.md#placing-never-replaces-except-the-old-file-under-the-same-name-in-one-rename)). Placing a film raises `videos_beside` naming other videos in its folder that may be films.
**Over:** removing the old file before or inside the transaction.
**Because:** a crash leaves at worst an orphan file, never a Part without one. A video beside may be another film, so deleting it is a person's call (BEHAVIORS.md 8.9).
**Revisit if:** orphans from crashes show up; a sweep over replaced rows can remove them.

### A Job keeps the ids of the files it replaced, and each file as it was
**Chose:** a Job's record lists the media files its placements replaced (`replaced`), a row taken over at the same path included, and each file's path, Quality and size from before (`replaced_files`, the `release_placed` Event's `replaced`); `job_list` serves those, and the chosen Release's Tracker, size and Quality, from the record, for the Title page's History (#775, #893).
**Over:** a `placed_by` Job id on each media file; reading the path out of the placer step's `reason`; a fresh row for a file placed under the old one's name; reading the Job's `release_placed`.
**Because:** nothing stored said which Job replaced a file. The record is never trimmed, where Retention trims step results and Events, and `reason` is for people. One list on the Job is written only in an upgrade, where `placed_by` would touch every media file write. A media file is unique by Media path, path and Part, so a same-name upgrade rewrites the old row: only a copy taken first still says what was replaced.
**Revisit if:** a page needs, from a file, the Job that placed it.

### Cancel at a Step boundary, and remove what only the Job used
**Chose:** before each advance, a Job whose Want is canceled or whose every Part is `skipped` ends `canceled` with a step result saying why. Its Download goes as a refused one does (below). A `canceled` Job does not count as a search.
**Over:** stopping Jobs inside `want_rescope` or `want_cancel`.
**Because:** the worker already owns every Job transition and the client calls. A canceled Job never searched to the end, so a Part back in its Scope is searched at once.
**Revisit if:** private trackers count a partial download as a snatch (see below).

### A Job that stops mid-search ends; the start does not wait for the Import ([#1847](https://github.com/delicatematter/bowerbird/issues/1847))
**Chose:** the transaction that writes a searched Job's Decide reads `stop_reason` again. When it now holds, nothing is written and the next advance ends the Job `canceled`.
**Over:** a start that holds the worker until the first Import has run.
**Because:** in Shadow the first Import waits for Sonarr and Radarr to answer, so holding the worker for it delays every Job. And only the start would be covered: the hourly Import can switch upgrades off mid-search too.
**Revisit if:** the worker comes to wait for the first Import for another reason.

### A complete Download nothing was placed from follows its Tracker's rule ([#990](https://github.com/delicatematter/bowerbird/issues/990), [#1228](https://github.com/delicatematter/bowerbird/issues/1228))
**Chose:** when a Job lets go of its Download unplaced (refused for any reason, or canceled), one decision (`Engine::let_go`) says what happens. A complete one stays in the client, listed in the Job's `seeding_out`, and the seeding sweep treats it as a placed one, with seed time counted from the let-go: Unmanaged never removes it, Managed removes it once its conditions are met. A Tracker gone from Config is Unmanaged. One a rule removes at once (`seed_time: 0s`) and an incomplete one are removed now. Neither path removes a Download another hold still has: a Job running with it, placed from it and seeding, or seeding it out, the letting-go Job included ([#1044](https://github.com/delicatematter/bowerbird/issues/1044), [#1541](https://github.com/delicatematter/bowerbird/issues/1541)). The letting-go hold is forgotten, and the last one removes the Download.
**Over:** removing every unplaced Download at once; keeping incomplete ones too; a rule of the site's own for unplaced ones.
**Because:** a full download removed early is a hit-and-run on a private tracker. Trackers count a snatch when a download completes, and an incomplete torrent cannot seed what it lacks. The cost is disk: under Unmanaged, a refused sample stays until the client's own limits or a person remove it, as Unmanaged says. The client keeps one Download per info hash, so a refused Job that takes the same torrent from another Tracker gets the same Download back. Each hold keeps its own Tracker's rule, and the last rule met removes the Download. So no Tracker sees a hit-and-run.
**Revisit if:** a site counts a partial download as a snatch.

### One query for who holds a Download; removal and placed-as read it apart ([#1581](https://github.com/delicatematter/bowerbird/issues/1581))
**Chose:** one query, `job::download_holders`; removal reads `in_client`, placed-as reads `placed_as`.
**Over:** two queries, one per caller.
**Because:** the two rules answer different questions. Removal asks whether a copy in the client is still needed. Placed-as asks which Title the files went to, and a torrent client answers a later add of the same torrent with the same id, so it must outlive the copy. A seeding-out entry placed nothing (#1528). One query keeps the set of holds in one place.
**Revisit if:** a third rule needs a hold the query leaves out.

### A removal the client does not answer stays a hold ([#1681](https://github.com/delicatematter/bowerbird/issues/1681))
**Chose:** a refusal or replacement whose removal goes unanswered records a `seeding_out` entry marked `removal_unanswered`. The seeding sweep removes it at the first round the client answers, whatever the Tracker's rule or an open question. Like any hold, it removes nothing another hold still has. A person's cancel still waits and retries the whole step.
**Over:** waiting and retrying the whole refusal or replacement, as a cancel does.
**Because:** only the removal needs the client; the Refusal and the next Release do not. The hold is stored, so a restart keeps it.
**Revisit if:** a refusal ever needs the removal done before the Job moves on.

### A Job that fails seeds its Download out, and keeps it while its files may still be placed ([#1464](https://github.com/delicatematter/bowerbird/issues/1464))
**Chose:** a Job that fails with nothing placed, and not for the Release's sake, puts the Download in its `seeding_out` without asking the client, so it counts as complete. That includes a Fetch-stage failure on an unfinished Download, which under Managed keeps downloading until its seed time removes it. One whose files were not placed (`SeedingOut::unplaced`) stays while a Part of the Job is wanted and no later Job placed it, even under `0s` (`job::Seeding::placeable`). Seed time counts from the Job's end.
**Over:** a `needs_help` state that waited for a person's answer; removing at once, as for an incomplete Download.
**Because:** the client may be what failed, and a complete Download removed early is a hit-and-run. The next search takes the same Release again, and would download it a second time. A product decision.
**Revisit if:** Downloads that never place pile up in the client.

### A Job takes every Part its Release holds
**Chose:** a Job holds a set of Parts (`job_part`). A season's missing, due episodes are one Job that searches for the season when there is more than one. Decide ranks accepted Releases by Parts held, then Level and closeness to its target, then Revision; the Job keeps what the winner holds and the rest go back to `missing`. A Release holding a `skipped` Part, or another Job's, is refused, but a season pack (below); one holding an `available` Part must be an upgrade for each, and must hold every Part that Part's multi-episode file holds. A multi-episode file is one media file row per Part, removed only when no Part still lives in it.
**Over:** taking a pack over a partly skipped season and leaving the skipped episodes unplaced.
**Because:** the operator picks seasons and episodes, so a pack that brings back what they left out should lose to singles, and one rule then covers packs and multi-episode files. A season Job that finds no pack takes one single; the episodes it lets go carry no history from it, so each is searched alone at once.
**Revisit if:** a partly skipped season is often only offered as a pack, multi-episode files Locked because only singles are offered, or the media file key (Media path, path, Part) gets in a rescan's way.

### An anime season is searched by name
**Chose:** a season Job of a show tagged `anime` asks by name alone, with no season; Decide and the Matcher match its Releases and files to Parts by Absolute number.
**Over:** asking for `S01`, as other shows do; searching each episode by its Absolute number.
**Because:** anime batches are named `(01-12)`, so an `S01` search misses them; one search per episode costs a season's worth of Tracker quota and still misses the batch.
**Revisit if:** a long-running show's name search returns so many Releases that the season's Releases fall past the pages read.

### One anime episode: Absolute number first, `SxxEyy` only if needed ([#1422](https://github.com/delicatematter/bowerbird/issues/1422))
**Chose:** a Job for one episode of a show tagged `anime` asks each Tracker by its Absolute number. It asks that Tracker again as `SxxEyy` only when no Release found holds the episode (`decide::held`). At most two searches per Tracker.
**Over:** always asking both ways; asking again only when the first search found no Release at all.
**Because:** a Tracker names an episode one way or the other, so asking both always doubles the quota spent. A substring search for `05` also matches `S01E05`, and full-text search drops words shorter than its minimum (MySQL's `ft_min_word_len` is 4), so "found something" does not mean "found the episode".
**Revisit if:** a Tracker's answers to the first search hold the episode only as a pack that loses to a single.

### An episode no Tracker names is asked as its season ([#2784](https://github.com/delicatematter/bowerbird/issues/2784))
**Chose:** a Job for one episode of a `Numbering::Seasons` show asks each Tracker for `SxxEyy`. A Tracker that answers with no Release is asked once more for `Sxx`, after any other order's numbers. What it finds is judged as any answer is (4.4, 4.5).
**Over:** asking again while nothing found holds the episode, as the anime fallback does; never asking the season for one episode.
**Because:** a Tracker that drops single episodes once a pack is out holds the episode only inside the pack. The Want then read Nothing found, though the pack was there, passed over or taken.
**Revisit if:** a Tracker answers an episode search with unrelated Releases while it holds the episode only in a pack.

### A season asked lately is not asked again for one episode ([#2787](https://github.com/delicatematter/bowerbird/issues/2787))
**Chose:** the `Sxx` call is skipped at a Tracker whose stored Search steps show it answered that season of the Title within `trackers.backlog_min_interval_hours` (`job::season_asked`).
**Over:** marking the Jobs the backlog search starts from a season search's leftovers.
**Because:** the steps already name each Tracker that answered, so one that failed the season search still gets its call. A season asked by any Job counts, not only the backlog's, and nothing new is stored. A Job loses the Parts its Release left out (`job_part`), so the match goes by Title and season.
**Revisit if:** a season Job whose Release held one Part makes the next episode's `Sxx` call often enough to show in the hourly cap.

### A full season wins, but never for one missing episode
**Chose:** a season pack is taken only when the episodes it fills or betters number more than one. It takes every missing episode and, of those with a file, only what it upgrades. It counts and takes them whichever Job holds them while that Job has not chosen (Search or Decide), whoever found the pack. That Job loses them in the same write (`job::apply`), with a `step aside` step, and ends `canceled` when it has none left. The Feed's Releases it had yet to judge or choose among pass to the taker: its `alternatives`, judged once it places (#1669). An episode whose Job has chosen a Release (Fetch on, a Shadow choice too) stays with it and is not counted. With one left the pack is ruled out and that episode's own Release is waited for, unless a person takes it by hand. A Job whose Parts moved, or whose claim meets a Job that chose meanwhile, judges again rather than write (`job::claim_moved`).
**Over:** leaving the episode to a Job that has not chosen, which had every upgrade Job pick the pack and each write refused forever (#1446), and a waiting single beat the pack it collected (#1458); one Job per season for every ask.
**Because:** the project's ruling (#325): a full season wins, but a season's download for one episode is not worth it. One Job per Part holds, so a pack is downloaded once. A Job that has not chosen has fetched nothing, so taking its episode costs nothing; a chosen one may be nearly done, and leaving it costs only the overlap. A file the pack does not better would be a near-identical download.
**Revisit if:** packs often arrive while singles download; or a pack that betters the season's files with one episode missing should be taken.

### A refresh rests from the stored fill time ([#2260](https://github.com/delicatematter/bowerbird/issues/2260))
**Chose:** a `title_refresh` rest counts from this process's last lookup, else from the stored `metadata_at`, which a match and every successful lookup set.
**Over:** memory alone, where the first run after a restart, or after a match, looked up every such Title (about one in six); a table of refresh times.
**Because:** `metadata_at` is already stored and set by every fill, so the store stays as it is. A failed lookup sets no `metadata_at`, so after a restart it is tried again at the next run: one call per failed Title.
**Revisit if:** failed lookups are common enough that retrying them all after a restart costs real calls, or a lookup should rest without setting `metadata_at`.

### A Title's refresh follows its release date ([#2245](https://github.com/delicatematter/bowerbird/issues/2245))
**Chose:** a Title is out once every Part is out (`part::is_out`) and, for a show, its status is ended; it is then refreshed only by age. A show with an episode airing within 7 days rests nothing between runs. Anything else to come rests a week. An open Want no longer makes a lookup daily.
**Over:** daily for every open Want's show and unreleased film, weekly for an ended show (6.3 before #2245); weekly for a show in mid-season too.
**Because:** a product decision. Mid-season stays daily: weekly would list a new episode up to a week late, and the Feed lookup (3.12) catches only one a Tracker posts. For a library of several hundred titles, about 120 lookups a day before and 32 after (estimate in #2264).
**Revisit if:** a show whose status stays continuing for years after its last episode holds many libraries' lookups weekly.

### A Feed Release for an unlisted episode looks its show up again, past the File cache ([#1770](https://github.com/delicatematter/bowerbird/issues/1770))
**Chose:** before a Feed pass judges, each matched show a Release names a season or episode of that its Title lacks, and its Scope would take, is refreshed at once, unless this process refreshed it in the last hour (the same in-memory clock as `title_refresh`'s). The lookup runs inside `past_the_cache`, a task-local the Metadata sources' client reads. It takes no turn from the match pacer. What the source still lacks is kept as a `not_listed` Feed reject, ahead of Decide's own.
**Over:** waiting for the daily `title_refresh`; a lookup per poll; a `fresh` flag on `MetadataSource::lookup` threaded through every source; a stored lookup time.
**Because:** a new show's whole first season came out and was taken by Sonarr while the Title listed nothing, so the Want held no Part a Feed Release could match. The File cache keeps a lookup's answer 24 hours, so a cached lookup returns the answer that lacked the season. A task-local reaches the one HTTP client under every source without changing four of them and their fakes. The pacer is skipped because a Feed shows a Release once; the Rate limit still holds, and the hour caps a show at 24 a day. After a restart a show may be looked up once more.
**Revisit if:** a busy Feed with many such shows makes the lookups show in a source's Rate limit.

### Download progress lives on the Part rows, written when it changed
**Chose:** while a Job waits in Fetch, a poll whose figures differ from the stored ones writes the client's Download progress to each of its Parts `downloading`, or `available` under an upgrade (`part.download`, cleared by any other state set, which every Job step makes); `Job::download` reads it back. The client's `queued` stays in that progress, not in a new Part state. `reported_at` is when the client first gave the figures stored.
**Over:** keeping it in the engine's memory; a `job` column; a `queued` Part state.
**Because:** the Library card's read is the store's `want::titles`, which cannot reach the engine's memory or the `job` table; `title_list` and `title_get` sit in the engine only for its judgments (`wanting_better`, the `job` table). A held film's Library card reads "Downloading 42%" while its upgrade downloads. The cost is one UPDATE per poll per running Download whose figures moved; a queued, paused or stalled one writes nothing. A `queued` Part state would need every reader of Part states (Want state, Scope, the scheduler) to treat it as `downloading`.
**Revisit if:** many Downloads at a short poll interval make the writes visible.

### Choosing and Queued come from the Job at read, not from the Part state
**Chose:** `PartActivity` reads a Part's running Job at every read: a Job choosing is `choosing`; holding a Release the client does not have yet, or a Download in the client's queue, is `queued`. Want progress counts by it, and `want_get` and `title_get` serve it on each Part, so a Part's word and its Want's count agree. The stored Part stays `searching` until the client has the Release.
**Over:** setting the Part `downloading` when Decide takes a Release.
**Because:** `searching` gates the readers that ask whether a Part still waits on a search (Warnings' `still_wanted`, a pack's `searched_elsewhere`); moving it earlier changes them for a window of one tick. The cost: a Job waiting in Fetch on a read-only Media path reads `queued`, not `read_only`.
**Revisit if:** the read-only case is seen, or the Part needs the word stored.

### A Shadow choice is a running Job held at Fetch ([#1234](https://github.com/delicatematter/bowerbird/issues/1234))
**Chose:** in Shadow the Fetch arm records `release_shadowed` once, sets `shadowed_at` and waits. A start in Active sends such a Job back to Search. Leaving Fetch for Search forgets `choose_at`, so it searches rather than choose from what it collected and has since forgotten; a Refusal goes the same way. The Event's Level is read from the Job's `rule chain` step for the choice.
**Over:** a terminal `shadowed` Job state; re-judging the choice at Fetch for its Level.
**Because:** a running Job already holds its Parts against the backlog search, Decide and the Feed. Decide writes that step for every choice it makes. The cost: a stuck Download's replacement that a Feed offered later was never judged in a step, so its Event carries no Level.
**Revisit if:** the Compare page needs the Level of every Shadow choice.

### A waiting Shadow choice takes a better Release and ends on a new file ([#1237](https://github.com/delicatematter/bowerbird/issues/1237))
**Chose:** a better alternative becomes the choice at once; the Job ends only on a file that was not there when it decided.
**Over:** waiting `wait_for_better` for a better choice; ending on any live file.
**Because:** a Shadow choice is not a download, so a wait would only delay the Compare line. An upgrade Shadow choice holds a file from the start, so only a new file can end it. Dropping judged alternatives keeps the 20 kept for a later Release. The cost: one stored list per decided Job, Active ones included, and a Part with a file stays held until the Job's other Parts get theirs. A file replaced at its own path counts as new only when its size changed (library.md).
**Revisit if:** a waiting season pack should let go of each episode as its file appears.

### A refused Release sends the Job back to Search
**Chose:** a Refusal returns the Job to Search at once for the Parts still worth a try; Decide skips Releases refused for any Part they hold. When nothing acceptable is left the Job ends `failed`, and the Feed and the backlog search look again.
**Over:** keeping the ranked Search results on the Job and taking the next one.
**Because:** one path, Decide, picks Releases, so a Refusal needs no second ranking that could disagree with it, and no Releases stored per Job. The cost is one more search per Refusal.
**Revisit if:** Trackers rate-limit hard enough that the extra search matters.

### Why a Want took nothing is read from its Job's steps
**Chose:** a Decide that takes nothing records a Missed as its failed `choose` step's detail; `want_list` and `want_get` (in the wants crate) read it from each missing Part's latest failed Job.
**Over:** a column on the Part or Want; working it out from the `judged` steps on each read.
**Because:** a folded Job keeps only its latest search's steps, so the step already is the last look, and Retention keeps each Part's latest Job. The best that missed needs the Quality and a ranking only Decide has. The cost: the wants crate reads the engine's tables, as Retention does, so its tests create every area's tables (`bowerbird_wants::testing`). It matches the detail by its serde tag `"missed"`, since it cannot see `StepDetail`: renaming that variant silently empties `WantDetail::missed`.
**Revisit if:** listing Wants slows on that per-Want read.

### Refusals are keyed by Release name
**Chose:** a Refusal names the Release as Trackers list it, plus the client's id (a torrent's info hash) when there was one. Decide compares names, case aside.
**Over:** a Tracker's guid, or the info hash.
**Because:** `Release` carries no guid, and the info hash is known only after Fetch. The same name on two Trackers is almost always the same upload, so refusing it everywhere is what we want.
**Revisit if:** different uploads under one name get refused together often enough to matter.

### A Job's refusal reads forgotten from the stored Refusals (#1867)
**Chose:** each `refuse` step of a Job is a `JobRefusal`, `forgotten` when no Refusal of that Job names its Release any more. Forgotten ones still count as tries; Activity's Refused table leaves them out.
**Over:** matching each refuse step to a later step that took the same Release again.
**Because:** the stored Refusal is what Decide skips, so it is what "refused" means; step names that take a Release would be a second list to keep in step. The cost: a Job that refused a Release, had it forgotten, took it again and refused it again reads both refusals as kept.
**Revisit if:** that case turns up on a real Job.

### A Job that ended on a cancel stays `failed` and reads Canceled (#1879)
**Chose:** the Job stays `failed`. `job_list` serves `canceled` when its newest step is a person's cancel's refuse step. The step names who canceled (`StepDetail::Canceled`).
**Over:** ending such a Job in state `canceled`.
**Because:** `canceled` means no search ran: pacing skips such a Job when it reads when a Part was last searched, and the fold reads `failed`.
**Revisit if:** another reader needs to tell such a Job apart from a failed one.

### A canceled Download refuses nothing
**Chose:** a download cancel removes the Download with its files and ends the Job. Its Parts go back to `missing`, or stay held. The next backlog search or Feed may take the same Release.
**Over:** the mark it used to leave on each Part, which held every search back until a person searched or picked (#1899), and the block on its Release.
**Because:** a product decision. The Want is the one switch for what is fetched.
**Revisit if:** people cancel to get another Release and the same one comes back; Select different Release is for that.

### Nothing cancels a complete Download on its way into the Library
**Chose:** each operation that could stop it (`download_cancel`, `want_cancel`, `want_rescope`, `title_save`, `title_set`, `title_remove`, a pick over it) makes its change, asks `want::refuse_to_stop_moving` in the same transaction and is refused with `want::MOVING`. `download_cancel` reads the client first, so the refusal starts at the last byte, not at the next round. The worker drops a cancel whose Download completed after it was asked.
**Over:** a list of what each operation may do while a Job is in Process or Place.
**Because:** a product decision. Asking after the change uses the worker's own rule (`want::wants_none`), so an operation and the worker never disagree.
**Except:** no Media path takes the Title. It moves nowhere until a person adds one, so it reads No place and can be canceled.

### Stall clocks live in memory, their start in the stored progress
**Chose:** the worker keeps each running Download's last progress and when it last moved, by Job, in memory. The clock runs only while the client says `downloading`. Once a Download has been stuck 10 minutes, its kind and start go into the stored `DownloadProgress.stuck`; a restart resumes the clock from there.
**Over:** a column per Download; restarting the clock at each start.
**Because:** limits counted in days would never be reached by a server restarted weekly. A Download queued or paused in the client waits on the client, not on its peers. The 10 minutes keep the word off a Download that pauses between pieces.
**Revisit if:** a client reports `downloading` for a torrent it is not trying to fetch.

### No limit on refusals; a stuck Download is replaced only by one found (#1055)
**Chose:** no cap on refusals. A Download with no byte for `downloads.replace_not_started_after` (`1d`), or none new for `replace_stalled_after` (`7d`), is removed only once another fitting Release is found, searching no more often than a missing Part. A stuck season pack is replaced only by Releases that cover every Part it still owes.
**Over:** `engine.max_failures`, stopping after so many; one 60-minute give-up for both kinds of stuck.
**Because:** the project's call: a slow torrent is still the best source until a better one exists, and giving up left Parts waiting on a person for no cause they could fix. Days, not minutes, so a torrent waiting on its one seeder is not thrown away. A fault on the client's side refuses nothing (see below).
**Revisit if:** a stuck pack waits long on singles that cover all but one episode.

### A Download the Profile rules out gives way as a stuck one does ([#1859](https://github.com/delicatematter/bowerbird/issues/1859))
**Chose:** the worker judges a running Download's Release once per Profile id and Levels it runs under, keeping the verdict in memory by Job. A Release that fits stores that Profile id and its Levels on its Job (`judged_under`, `judged_levels`), cleared when the Release changes; a start judges again only a Download with none, another Profile or other Levels. One ruled out goes through the stuck path: replaced only once another fitting Release is found, and refused. A Profile change, or a saved edit to its Levels (#2777), searches at once; later searches wait for the daily search. The save's count of what an edit rules out is judged before the write, from the same Decide.
**Over:** stopping it at once; judging it at every poll; storing a ruled-out verdict; judging every Download again at a start; keying on the whole Profile.
**Because:** the project's ask was a Download that no longer fits, not one that leaves the Part with nothing. The Release does not change, so judging it at every poll would only repeat a Decide every few seconds per Download. Judged again at a start, a season pack a pick shrank to one episode reads as a pack for one episode, ruled out with no Profile change (#1998). A ruled-out one stores nothing, so a start still rules it out; it only loses the at-once search. Only Levels say what a Profile takes: a note, the wait or the points rank and take nothing away. A record from before `judged_levels` reads as unedited.
**Revisit if:** Profile fields other than Levels start taking Releases away.

### A pick over a running Download rides on its cancel record
**Chose:** a pick of another Release over what one running Download holds writes `DownloadCancel::pick` on that Job. The worker lets the Download go and blocks its Release, as a cancel does, then goes on at Fetch with the pick in the same Job. A pick of part of what it holds takes those Parts from it, and it keeps downloading the rest.
**Over:** ending the old Job in the pick's transaction and starting a new one; a second stored request kind.
**Because:** only the worker talks to the client about a Job's Download, and it already reads the cancel record at each round. Ending the Job from the pick would race a transition the worker computed meanwhile. Going on in the same Job keeps its Parts held throughout, so no other Job takes them in between. A cancel's next search (#1899) never runs for it.
**Revisit if:** a pick should replace several running Downloads at once.

### One request per tick for every running Download
**Chose:** a tick asks the client once (`DownloadClient::downloads`) for every Download its Jobs watch in Fetch; a Job that adds its Download during the tick asks for that one alone. Files (`DownloadClient::files`) are read only once a Download completes, and in Process.
**Over:** a status call per Download, with its files, every tick.
**Because:** each request waits on the per-host gap: two per Download made a tick of 50 Downloads take 50 s. A Download missing from the answer is gone; an error in the answer applies to every Job it covers.
**Revisit if:** a client cannot read many Downloads in one call.

### Open pages read running Downloads every 2 s, apart from the tick
**Chose:** a task of its own reads every Download a Job has in Fetch with one `downloads` call every 2 s while a Live stream is open, and sends one `downloads` Nudge for all of them. It logs no Event and stores a read only when its state is new (below); the tick keeps the stall clock and every move. Its ids come from memory the tick fills; it waits on the stream count and that map, never polling either.
**Over:** a shorter poll interval; a Nudge per Download.
**Because:** a page wants the client's figures as fresh as the client has them (it refreshes about every 1.5 s), but only someone watching does: with no page open, nothing leaves at that rate. A shorter tick would write the Parts and run every Job each time. A stream queues 32 messages and drops Nudges past that, so 50 Downloads as 50 Nudges would lose most.
**Revisit if:** another client charges per request, or the open stream stops meaning someone is watching (a stream is open while any tab is, hidden ones too).

### Every read of the client stores a new state ([#2429](https://github.com/delicatematter/bowerbird/issues/2429))
**Chose:** the Live read and `download_list` store a running Download's state on its Parts when it differs from the stored one (`keep_states`). A Stuck mark is kept only while the client says it downloads. The Live read stores through one task of its own that takes only the newest read, so a slow store never slows the reads and writes never land out of order.
**Over:** `download_list` serving the stored state; the Want reading the client.
**Because:** the Want's state is read from the store, while pages and `download_list` show what the client says. A Download going from queued to downloading read Downloading on Downloads and the Wants card but Queued on its Want for up to a round. A state changes seldom, so the writes are few. Serving the stored state would be one round stale.
**Revisit if:** a state change must reach a Want with no page open and no `download_list` read before the next round.

### A placed Download follows its Tracker's rule, read every round ([#1217](https://github.com/delicatematter/bowerbird/issues/1217))
**Chose:** each round the seeding sweep asks Config for the rule of the Tracker behind each placed Download (`Plugins::seeding_rules`); a Tracker gone from Config is Unmanaged. Seed time counts from placing; ratios come from the round's list (below), and a Download missing from it is no longer Bowerbird's. The first start made `downloads.after_placing: remove` a `seed_time: 0s`, since Managed needs a condition.
**Over:** copying the rule onto each Job when it places; global `downloads` settings.
**Because:** a saved rule applies from the next round to every download of that Tracker, old ones included, with no stored copy to edit. Counting from placing, not the client's seeding time, works with any client.
**Revisit if:** a client reports its own seeding time and sites count from completion.

### Only the Tracker states a seeding rule ([#699](https://github.com/delicatematter/bowerbird/issues/699), [#1228](https://github.com/delicatematter/bowerbird/issues/1228))
**Chose:** no rule from a site's Listings; a stored `seed_rule` key is ignored.
**Over:** a Listing's `seed_rule` that every removal waited for.
**Because:** see indexers.md, [A seeding rule lives only on its Tracker](indexers.md#a-seeding-rule-lives-only-on-its-tracker-1217). No shipped Adapter filled `seed_rule`.
**Revisit if:** a site states its rule in its answers and the project wants it read.

### One list of the category every round
**Chose:** each worker round ends with one `list` of the client's category, after the Jobs moved: it gives `/metrics` the client's answer, speeds, transferred bytes and complete Downloads (metrics.md), and the seeding sweep its ratios.
**Over:** metrics from the running Downloads' read alone; the seeding sweep's own list every 10 minutes.
**Because:** seeding Downloads are most of the upload and are not in the running read, and a round with nothing running asks the client nothing, so nothing would say it is down. One request to a local client every 30 s is cheap, and a second list on the sweep's own clock would be the same call twice. Read after the Jobs, a Download added and placed in the same round is in it.
**Revisit if:** a category holds enough Downloads that its list is slow.

### Refuse only what the Release is to blame for
**Chose:** a Release the download client cannot read (or already holds outside the category), a Download that vanished, one stuck once another Release replaces it, one that came out under a quarter of the Release's size, held no video the Matcher took for a Part or one named for another episode or show, or that a Processor or Verify refused, refuses the Release. Naming, Placer, Guard and Processor errors end the Job and refuse nothing: the Part is `missing` again, or keeps its file, and the backlog search tries it. The client's own faults refuse nothing: no answer, a refused login, an add it would not take though it read the file, and a Download it stopped on its own error (`error`: a full disk, a save path it cannot write, files gone). The Job waits, the client's Warning says `error`, and work goes on once the client does (#1115). A Download is removed only when nothing was placed from it; a Release placed for some Parts ends the Job, and the backlog search takes the rest.
**Over:** refusing on every failure after Fetch.
**Because:** another Release cannot fix a Title with no year or a full disk, and refusing on those would burn through every Release before anyone looks. A placed file may share blocks with the Download, which keeps seeding.
**Revisit if:** a failure that refuses nothing turns out to be the Release's fault often enough to refuse.

### A Download's file Bowerbird cannot read is sorted where it is read
**Chose:** Unpack and Verify sort each read error with `Blame` (#1461). A file not where the client says, a permission denied or a disk error ends the Job and refuses nothing, with a step that names the path and says to check the path mapping, the mount and the permissions. A file cut short or bytes that do not decode still refuse. Once the cause is gone, the next search takes the same Release, the client answers with the Download it still holds, and its files are placed.
**Over:** checking before Process that every file the client lists opens; retrying each round.
**Because:** one missing mapping would otherwise refuse every Release of every Want, each a download from a Tracker. The client lists files it never downloaded, such as a file unchecked in it, so a check of every listed file would stop a Release over a file Bowerbird never reads.
**Revisit if:** a mapping that misses only a later RAR volume turns up: Unpack reports that as a missing volume, so the Release is refused.

### A Job fetches nothing while the client is down or turning down adds
**Chose:** a Job holding a Release it has not added fetches no torrent file while `client_unavailable` is open for any state but `error`, or for ten minutes after the client turned down an add, the same wait as a Tracker turning down links; then the Job tries once (#1157). An `error` from a Download the client stopped holds back nothing. The Warning for turned-down adds stays open through those tries until an add gets another answer or a round finds no Job waiting to add (#1174). Only memory knows the add was turned down, so after a restart the first waiting Job tries at once.
**Over:** fetching every round; waiting on any open `client_unavailable`; keeping the fetched file between rounds; closing the Warning when the ten minutes are up; storing the turned-down add.
**Because:** each fetch is a call to the tracker inside the Tracker's Rate limit, for a file the client cannot take yet. Only an add tells whether adds work again, so a turned-down add has to be retried. One torrent with missing files must not stop every other Job until a person fixes it. A Warning that closes between tries makes one fault look like many. One extra fetch per restart costs less than a stored record.
**Revisit if:** one turned-down add holding back every Job turns out to be wrong for adds turned down per torrent.

### Job history filters read the body, unindexed
**Chose:** the worker tick, pacing (`history`, `last_success`, `held_elsewhere`), `job_list`, Retention and the gauges filter Jobs with `json_extract` on their `body`; no expression index.
**Over:** expression indexes on `state`, `want_id`, `seeding_since`, `updated_at`.
**Because:** at 10,000 Jobs and 100,000 step results the slowest shape, a `job_list` page, takes 21 ms and a worker tick's `running` 8 ms (#616), under the 50 ms that would earn an index.
**Revisit if:** a Job query passes 50 ms; then `CREATE INDEX IF NOT EXISTS` on the same `json_extract` expression the query uses.

### Tasks are their own stored queue, not Jobs (#2663)
**Chose:** a list of changes becomes Tasks in table `task`, run in the order queued by one worker, up to four at once (#2933, below), each through its single-title operation. A run is the Tasks queued while any was waiting: the top menu's bar counts one, and `Nudge::Task` tells open pages a Task moved. A move is a Task per file (#2685, below). At start, after the start's sweep has run, a running Task is queued again; each kind's run is safe to repeat. A new Profile's searches stay search Jobs; its Task waits for them (#2736, below).
**Over:** Tasks as a Job Stage; a queue only in memory.
**Because:** a Job is an attempt at Parts with no waiting state and no order: the worker advances every running Job each round. A Profile change or a removal as a Job would show on every page that reads Jobs. Search Jobs are already the stored, paced queue for searches, so making them Tasks too would be a second queue.
**Revisit if:** a list of Profile changes waits long behind slow copies.

### A move is one Task per file, and Tasks keep their own counts (#2685)
**Chose:** `title_move` Apply and a move in `task_add` both queue one Task per file of the Title's folder, through `move_tasks`. Each Task renames, or copies into `.bowerbird-move-<task id>`, checks and renames into place; then deletes the old copy and removes the old folders it emptied. The Task records the file's identity at queuing and, before the rename, the identity it placed, so a run after a restart reads its progress from the disk. The files the store holds as the Title's own go last, and `NEWEST_FILE_MEDIA_PATH` lists a Title by its files outside the picked Media path first: it is listed where it was until those move. Tables `task_counts` and `task_title_counts` hold each run's and each Title's counts, written in the transaction that changes a Task. The next Task is read through index `task_state`, so neither taking one nor counting reads the run. Runs that ended more than 30 days ago are deleted (`KEPT_SECONDS`).
**Over:** a Move to Job copying the whole folder, then one rename; counting a run by reading its Tasks.
**Because:** a restart mid-move leaves one file in question, and each Task says which files moved and which are left. A whole-folder rename cannot be split by file without the same per-file record. A run of 20,000 Tasks read whole for each next Task is quadratic.
**Revisit if:** a Title with tens of thousands of files makes per-file Tasks slower than a copy of the folder.

### Moves are checked for room together
**Chose:** every move's plan (`task_add`, `title_move`, `title_save`) adds up copies per destination filesystem or ZFS pool: first what the queued and running Tasks have left to copy (#3269), then its own list's in order. It refuses with `no_room` each move that does not fit beside those before it. A copy within one pool is left out.
**Over:** refusing the whole list; counting the room the list's own moves and removals free.
**Because:** each plan reads the free space alone, so copies that fit only one by one all passed and the later ones failed while running. Within one pool each old file is deleted before the next copy starts, so a sum would refuse moves that work. Freed room is not sure: a Download or a snapshot may hold it.
**Revisit if:** btrfs subvolumes hold Media paths: they read as separate filesystems, so copies between them are added up.

### A Task's handler decides when it ends; the queue only marks it alive (#2697)
**Chose:** each kind, `entity.action`, has one `TaskHandler` in `HANDLERS`; the queue looks it up and names no kind. Every read of `task` rows takes only handled kinds, and a run counts as the kind of its first Task, so old kind words and another build's kinds are never read, counted or changed. While a handler runs, the worker stores `last_alive_at` once a minute and waits however long the handler takes. A running Task whose stored mark is 30 minutes old fails as `SILENT` at the next take and frees its place (#2933). `file.move` quits by its own rule: a copy whose placing file grows by no byte for 10 minutes. A restart queues every running Task again. Task times come from `TaskClock`: the wall clock at start, moved on by the runtime's clock.
**Over:** the queue giving up on a Task after a time limit; a typed enum of kinds the queue matches on; recounting old runs at start.
**Because:** a queue that gives up on a stalled move starts the next Task beside it, and a stalled move retried piles up Tasks on one file. Only the handler knows what progress is. The worker marks a Task alive while its handler's future is polled, so a slow handler never goes silent; an old mark means a thread blocked under it, or an end the store did not take. Half an hour of silence is far past any handler's own quit rule, so failing then frees a place no live work holds. A silent handler that ends later leaves its Task failed. A copy stuck in the kernel cannot be stopped from user space: the move stops waiting, removes its copy folder, and the stuck thread writes on into removed files. `TaskClock` lets a test's paused clock drive the marks; a wall-clock jump while running is not followed, which only shifts marks.
**Revisit if:** a kind needs its own restart rule other than queuing again.

### A placement waits for a queued move, and for a move being planned (#2693, #2724)
**Chose:** `start_file_work` starts nothing while a `file.move` Task of the Title is queued or running, or while the Title is marked `queuing`. `title_move` Apply and `task_add` mark their Titles under the file work's lock (`Engine::queuing`) before the plan and drop the mark once the Tasks are stored. The plan's Busy check comes before its walk. So a file Task never meets a placement of its Title, and there is no Busy at its run.
**Over:** holding the file work's lock from the plan's check until the Tasks are stored; queuing a file Task again when it meets a placement.
**Because:** a move is one Task per file, and a file placed between two of them stays in the old Media path. The stored Tasks already say a move is under way, and survive a restart. A placement that starts after the walk listed the files, or that starts and ends during it, is missed by the plan. Holding the lock through the walk would stall every round for as long as a slow disk takes to list the folder; the mark stalls only that Title's placement. Queuing a Task again made the queue behind it wait on the placement.
**Revisit if:** a Title's placement must start while a long `task_add` list is planned.

### Bulk work is Tasks of bulk kinds, which run after the rest (#2690)
**Chose:** the Library scan is a `media_path.scan` Task per Media path, queued by `library_scan`, its Schedule and an added Media path through `Engine::queue_scans`; a refresh of every show is a `title.refresh` Task per show. A handler marked `bulk` is never taken by `task_add`, has at most one queued or running Task per kind and Title or Media path (`kind_has_task`), and `next_queued` takes the oldest Task of every other kind first, one index lookup per kind (`task_kind`); #2736 orders those (below). Every handler quits by its own rule: an hour for a Profile change and its search, 10 minutes for a removal; 10 minutes in which no scan reads a folder entry or header (`entries_read`); for a refresh, the HTTP client's 30-second timeout on each call, with no cap on the whole lookup, which may make several calls and wait on the Rate limit. A Schedule's or Bowerbird's own Task keeps `by` as `OWN`, so its scan names no Caller. One Title's `title_refresh` stays a direct call: it answers with what changed. The found-Title lookups and the `title_refresh` Schedule stay in their paced lanes (#2726).
**Over:** one Task for a whole scan; one per folder; file kinds alone first; a queue-wide time limit.
**Because:** a Task per Media path lets a refused path fail alone and a restart resume by path, without storing walk progress per folder. Each Media path's Task walks every root to follow moved files, so a scan of N paths walks N times; with a handful of paths that is cheap next to the header reads. Tasks on files run one at a time (#2933), so a long scan still holds a move queued behind it until that scan ends, but never behind the scans after it. A Profile change or a removal a person queued is as urgent as a move, so every kind that is not bulk goes first at the same cost. The read count is process-wide: a scan run by a direct call only makes a Task's scan look less quiet. A paused test clock does not move while a blocking thread runs, so the store-bound quits are tested on their rule, not on a stuck store.
**Revisit if:** a single Media path's scan routinely runs long enough to hold person-queued work, which would need a scan split per folder.

### A queued Profile change ends when its search has (#2736)
**Chose:** `title.set_profile` runs `set_title`, then waits until no Job of its Title is `unsearched` (`job::searching`), read every second. A search already running counts, so a run again after a restart starts none and waits for the cut-short run's. The running Task serves `searching` meanwhile. `next_queued` takes the kinds that wait on no search first, then those that do (`TaskHandler::searches`), then bulk kinds; a running Task is never stopped. `task_add` with `plan` answers each Profile change's `searches` (`Engine::profile_searches`: `search_now` in a rolled-back transaction, taking `set_title`'s way through `asks_held`) and queues nothing; the Organizer's Apply list shows their sum. A change `set_title` refuses counts none, and its Task fails at its run (#2744). `title_set` does not wait.
**Over:** the Task ending once its search Jobs exist; a search queue of its own; Profile changes in queue order with moves and removals.
**Because:** a Task's Done means its search ended, and N Titles no longer put N Jobs at Search at once, which made one round search them back to back without polling a Download. A list of N Profile changes takes N searches' time; a move or removal asked meanwhile waits for no search (#2933).
**Revisit if:** the plan's count and the Jobs Apply starts disagree: `profile_searches` mirrors `set_title` by hand beyond `asks_held` and `search_now`, guarded by the tests in `profile_searches.rs`.

### Up to four Tasks at once, one on files and three searching (#2933, #2940)
**Chose:** `take_next` starts a queued Task while fewer than `PLACES` (4) run, in the order above (`next_queued`). A Task waits while one of its Title runs, or one of its Title comes first in that order (`waits_behind`). Kinds whose `TaskHandler::files` is set (moves, removals, scans) run one at a time. Tasks that search (a kind that `searches`, unless its stored plan counted none) take at most `SEARCHING_PLACES` (3). While three run, `next_queued` reads only Tasks planned with none, through index `task_searches`, so a long list of searching Tasks is never walked. A Task failed as `SILENT` frees its lane and Title though its handler may still run. The plan's `searches` is stored for that; a Task an older build stored has none and counts as searching.
**Over:** one at a time; one searching Task at a time (#2933, until #2940); a lane per Tracker; a Task that ends at its change and hands its search to the backlog search; searching Tasks in every place.
**Because:** one at a time, one Title waiting on a Tracker held 18 Tasks of other Titles. One Task on files keeps two copies off one disk and a scan off a half-moved folder, as one at a time did. A Task's search waits in its Trackers' lines off the round (next decision), so searching Tasks no longer wait on each other; the place they leave keeps a move or removal asked behind many new Profiles from waiting on any search. A Task does not know its Trackers before its Jobs start, so lanes per Tracker are the searches' lines, not the Tasks'. Ending at the change would break the plan's Done-means-searched. Tasks for one Title in order keep a lock and a Profile change, or a move and a removal, from crossing. Jobs' unpack and placement keep their own one file work at a time, so two unpacks still cannot pass the free-space check together.

### Searches wait per Tracker, off the round (#2940)
**Chose:** the worker's round starts a Job's search in a task of its own (`Engine::search_apart`) and goes on; the task wakes the worker when it ends, and that round writes its outcome through the moved checks above, against the row and Profile it started from. A Job asks all its Trackers at once (`Asking::ask`), each Tracker's queries in turn. Each call waits in its Tracker's line (`TrackerLines`): one search at a Tracker at a time, the turn going round the Titles waiting. A Job that stops drops its search, which gives up its turn. Judging a Feed's or a choosing Job's Releases asks no Tracker and stays in the round. Pick Release asks outside the lines. `tick_at` awaits a search where it starts, as it does file work.
**Over:** the round awaiting each search; every search straight to the Rate limit; Trackers asked in turn; one line for all Trackers.
**Because:** the round awaited each search, so one paced Tracker held every other Job's searches, Download polls and Feed matches: many Tasks waited behind one show. The Rate limit already paces concurrent calls, but refuses one that would wait past 5 minutes: ten searches queued at once at one a minute would fail the last five. One at a time per Tracker keeps its calls and waits as they were. Round the Titles keeps one Title's ten seasons from holding another Title's one search more than the one search holding the turn. Pick Release is a person waiting on the page.
**Revisit if:** a Tracker allows calls fast enough that one search at a time leaves its pace unused.

### One search per Title after an adoption is a bulk Task (#2792)
**Chose:** `title.search`, a bulk kind that waits for its search as `title.set_profile` does. A scan's Task queues one for each Title it adopted or gave a Want (`MediaPathScan::wanted`).
**Over:** searching at once outside the queue; a Task per scan.
**Because:** a large Library would otherwise start one search per Title at once; one Title at a time behind a person's work keeps to each Tracker's pace.
**Revisit if:** a Tracker's searches for these crowd out its Feed on a real import.

### A tuning save offers a search of the Library, and Apply takes its answers
**Chose:** a save queues nothing. `settings_save`'s joint check (`tuning_save`) offers (`library_search`) each Title under a Profile whose Levels changed, and each Title with a held file another change reaches (`tuning.rs`): one that newly wants better, or one whose score a Release can now gain on. The gain is a bound: every rise in a point, the largest rise of a used Tracker, and a fall of the threshold, against the file's own change. Started, it runs one bulk `title.preview` Task per Title, which asks the Trackers with no answer under 12 hours old and judges as a Job would, taking nothing. Apply starts Jobs with those stored Releases offered (`job::start_found`), so no Tracker is asked twice. While it runs a save of a value it judges by is refused.
**Over:** queueing the searches at the save, which searched and downloaded for a whole Library on one press; Jobs that wait for a person's word; a Shadow run; searching with values not saved.
**Because:** a person tunes several times before the numbers are right, and pays the Trackers once. Jobs hold their Parts, so 500 waiting ones would stop every Feed's upgrade meanwhile. An empty offer makes a Job search, so none is started for a Title nothing was found for.
**Revisit if:** what a Feed brings during a long run makes the page's rows wrong often: Apply judges again, so the row alone is stale.

### Every search's answer is kept with its Title, and may be acted on for 12 hours
**Chose:** one store, `last_search_result`, one row per film, season or episode asked for, written by `Engine::gather` for every search. Under 12 hours old it spares a search and Apply acts on it; older it only estimates. Its download links are a column of their own, set to null past 12 hours, so an old row cannot be acted on. A Tracker that answered under 12 hours ago and was not asked now keeps its part of the row.
**Over:** a cache beside a history, which could disagree; a 12 hour row deleted at its end, which leaves an estimate nothing to read; reading each Job's steps, which a Title with no Job lacks.
**Because:** links embed passkeys, and a Release found last month may be gone.
**Revisit if:** the rows of a large Library outgrow the rest of the store.

### An adopted file is told by its exact length, from the torrent's file list
**Chose:** a Release within 0.1% of an adopted file has its torrent file fetched once and its File list kept in `release_file_list`, by Release id; `title_get` serves it with `file_lists`. The file is that Release when a video in the list is as long, to the byte.
**Over:** the listed size within 0.1% alone: a listing counts the .nfo and pictures, and two encodes may be that near. The list inside `last_search_result`: each search writes that row anew, so the list would be fetched again.
**Because:** an exact match is safer than 0.1%. A torrent file fetched and never added to a client announces nothing.
**Revisit if:** a Tracker counts a fetched torrent file as a download.

### A Tuner card's search is stored, not a Job, and stands 12 hours (#2839)
**Chose:** `release_rank` with `search` asks the Trackers as `release_list` does and stores the answers in `last_search_result`. It searches only when no search under 12 hours old holds every used Tracker's answer. The search is a background search, one per Title and not a Task (it keeps nothing across a restart, and a card must change nothing), that outlives the ask; the ask answers at once with `searching`, and a `tuner_search` Nudge tells the page when it ends (#2845). A failure lives in memory only, so a restart forgets it and the next ask searches.
**Over:** `want_search`, the Tuner's add flow, which starts a Job that decides and grabs; or `release_list`'s half-hour Memory cache.
**Because:** a card is for looking, so its search must change nothing. A Memory cache would search every card again after each restart. A search inside the request died with a closed tab or a client timeout, and a Tracker allowing one call a minute takes minutes for five shows.
**Revisit if:** a card should search a show season other than its newest out.

### A Title is saved in one call, and its plan is the save rolled back
**Chose:** `title_save` runs its store writes (match, Tags, Scope, season deletion) in one transaction, each part in its own savepoint, so every refusal is named at once; the plan runs the same writes and drops the transaction. The move's Tasks, a pick and a Profile follow through the operations that own them. A pick goes before the Profile, whose search then leaves the picked Parts alone; the last search takes only Parts the save asked for.
**Over:** the page calling each operation in turn; a plan worked out apart from the save.
**Because:** the project wants nothing to happen until Save, and a page's calls would search several times and stop halfway at a refusal. A second copy of the rules would drift from what a save does. The plan searches no Tracker: it says what will be searched for, not what will be found.
**Revisit if:** a part fails after the transaction often enough to matter: the earlier parts then stay saved.
