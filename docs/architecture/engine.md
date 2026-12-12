# Engine

### Resume by unit, not by Step
**Chose:** a Job persists at three points: the chosen Release (after Search and Decide), the client's download id (after Fetch), and the end (after Process, Place and Announce). A restart reruns the unit it stopped in.
**Over:** persisting after every Step.
**Because:** searching again is harmless, and a Workspace is rebuilt from the Download the client still holds. Writing a unit's step results in one transaction with the state change means a half-run unit leaves no trace to explain away.
**Revisit if:** a unit gets expensive to repeat, e.g. a long unpack.

### One step result per Release in Decide
**Chose:** each Release gets one `rule chain` step result; every Rule's Decision sits in its `detail`, rejects included, since `bowerbird_rules::RuleChain` runs every Rule (rules.md).
**Over:** one step result per Rule per Release.
**Because:** a search returns dozens of Releases and the Rule chain runs several Rules, so per-Rule rows bury `job_get` output. The reason line already names the Rules that lost it.
**Revisit if:** someone needs to query step results by Rule.

### Search and Decide steps carry typed detail
**Chose:** a typed `StepDetail` on Search and Decide step results; in `decided_by`, the same Release from another Indexer is not a rival.
**Over:** free JSON in `detail` and a reason string per step.
**Because:** the Activity page groups Releases and says why one won; parsing reasons would tie it to their wording, and the UI types are generated from the schema.
**Revisit if:** Fetch, Process or Place need grouping too.

### Among equals: the Revision, seeders, the Indexer, the Release id
**Chose:** after Parts held, Level, on target, distance from the target and the larger at equal distance ([choosing.md](choosing.md)), `bowerbird_rules::Rank` takes the higher Revision, then more seeders by order of magnitude, then the Indexer with the lower `priority` (unset last), then the lower Release id. Decide, `release_explain` (which has no Indexer, so skips that rung) and the Feed's pick share it.
**Over:** the first found (Indexers in id order, each in its listing order); exact seeder counts.
**Because:** a PROPER fixes a broken release, and a healthy torrent finishes. Magnitudes keep 51 against 50 from deciding anything, so the person's Indexer order still matters. Unknown sits above none because Usenet never reports seeders. The Release id makes the pick independent of which Indexer answered first, so the same inputs always give the same pick and the shadow run predicts the live one.
**Revisit if:** seeders should outrank closeness to the target.

### Something better is collected, then chosen
**Chose:** a Job whose Decide finds something better than what is held, and whose choosing time is ahead, stays at Decide with `job.choose_at`, the first better Release's publish time plus `choose_after_hours`, and keeps every acceptable Release in `collected_release`. It searches no more; the Feed hands it what else appears for its Parts and moves `choose_at` earlier, never later. At `choose_at` the worker chooses from what was collected, and the rows go. A Job asked for one Release by name, or whose time is past, chooses at once.
**Over:** keeping the choosing time in memory; searching again at `choose_at`.
**Because:** a restart must not lose a pending choice, and a second search costs Indexer calls for what the Feed already brought. At most 100 rows per Part, the best by Level, on target and distance, and a sweep each tick of rows no collecting Job holds, keep the table small.
**Revisit if:** a Feed that misses releases leaves a collecting Job with less than a search would find.

### An Indexer's order is a `priority` number, not its file name
**Chose:** an optional `priority` on the Indexer kind, lower first, unset after every set one.
**Over:** file name order.
**Because:** the file name is the Indexer's id, which Release ids, Refusals and Feed state key on; reordering by renaming would orphan them. Unset by default keeps every Indexer equal until a person says otherwise.
**Revisit if:** Config gains an ordered list of Indexers.

### Shadow mode is fixed when a Job starts
**Chose:** `job.shadow` copies `engine.shadow` when the Job starts; off for a live Want.
**Over:** reading the setting at Decide.
**Because:** a settings change during a Job then never strands a grab halfway, and the Job explains itself.
**Revisit if:** someone wants to promote a shadowed decision into a grab; that is a new Job.

### One Want goes live, not one Title
**Chose:** `want.live` marks a Want; while it is set a Job started for its Title is not shadowed. Once the Want is fulfilled and gone, the Title's upgrades are shadowed again.
**Over:** a mark on the Title that outlives the Want; promoting a shadowed decision into a grab.
**Because:** one film proves the whole path; a Want is the pending request (#159 1.6), so the mark ends with it and nothing keeps grabbing unnoticed. A fresh Job keeps "fixed when a Job starts" true.
**Revisit if:** proving upgrades for real one Title at a time is wanted.

### A shadowed choice stands for the file
**Chose:** a shadowed Decide keeps its choice on each Part it holds (`part.would_take`). While shadow mode applies to the Part, Decide treats that Quality as the Part's file, `search_due` skips the Part, and the comb and the Feed take it only while the Profile still wants better than the choice.
**Over:** searching shadowed Parts as missing.
**Because:** a missing Part is combed daily and every Feed match starts a Job, so a shadow run left for weeks would pile up a shadowed Job per Part per day, all naming the same Release. Treating the choice as placed gives the Job volume the live run would have, and a new shadowed Job only when something better shows up.
**Revisit if:** a shadow run needs to show how often the same Release is found.

### A shadowed choice is kept twice: on the Part, and on the Job until retention prunes it
**Chose:** the Job keeps its own copy of its choice (`job.would_take`), which `would_take_list` reads, with totals by Level and by Indexer summed in SQL. The Part's copy stays what Decide and `title_get` read.
**Over:** reading a whole run from the Parts, or from each shadowed Job's step results.
**Because:** a Part's choice is replaced by a better one and cleared when a file is placed or its Want ends, so a day's run would lose what it chose first; the step results hold no Level. Retention still prunes an ended Job past its cutoff, so a run longer than that loses its earliest choices. Each Job counts once in `bytes`: a live run would have downloaded the first choice and then the upgrade.
**Revisit if:** the job table grows large enough that a run's totals need an index on `updated_at`.

### A search that finds nothing again folds into the last Job
**Chose:** a Job that ends `failed` without ever choosing a Release, for exactly the Parts the previous Job for them held, which ended the same way, replaces it: the count of `searches` carries over, and the earlier Job and its step results go. When the Search ran, each Part's `searched_at` is stamped.
**Over:** a failed Job per search, bounded by Retention; a search record on the Part and no Job until something is chosen.
**Because:** the comb reaches a Part nothing finds about daily, and Retention keeps every Job of a Wanted Title, so failed Jobs grew for as long as the Want lasted. Folding keeps the Job, which `job_list`, Activity and pacing already read, and says how often it looked; a Part's `searched_at` lets `want_list` say when it last looked without reading Jobs below the engine. The comb still paces from Job history, which also knows a Job is running or that its search was shadowed; the two can differ by a Job's run time. Any other outcome (a choice, a Refusal, a Part let go) breaks the run, so a new Job tells something new. Nothing found, every Release rejected or refused, and an Indexer down all fold: the kept step results say which.
**Revisit if:** people need each fruitless search's results, e.g. to see when an Indexer started failing.

### Matching is not a Job Step
**Chose:** `want_search` refuses a Want not yet matched. The worker matches them on its own schedule, outside any Job, writing through `want::match_title` as `want_match` does.
**Over:** a match Step at the start of every Job.
**Because:** matching writes Titles and Parts, not one Part's attempt. One writer of Parts keeps the two paths from disagreeing.
**Revisit if:** agents keep calling `want_search` on unmatched Wants.

### Follow Feeds; search on add, without a Feed, and in the comb
**Chose:** a Part is searched once when it becomes missing (a new Want, a Part just out), then only by the comb (`indexers.comb_per_hour`, oldest searched first, a Part at most once per `comb_min_interval_hours`) and by Feeds. While any Indexer has no usable Feed (none configured, or its last poll failed), every missing Part last searched before a `missing_search` run is searched again ([schedules.md](schedules.md)). Release dates no longer schedule anything. The job table still says when each Part was last searched.
**Over:** the back-off by age and the fresh window (#168), and a separate upgrade timer.
**Because:** #159 3.1: releases are followed, not hunted. A Feed sees every new Release at the cost of one request per poll; searching the catalogue on a timer costs a request per Part and still misses what appears between searches. The comb covers what a Feed cannot: Releases from before the Want, and Feeds that moved on while Bowerbird was down. A fallback search asks every Indexer, not only those without a Feed, since a Job has no notion of which Indexers to ask; the comb's rate bounds the cost.
**Revisit if:** Indexers with Feeds notice the fallback's daily searches; give a Job the Indexers to ask.

### A Feed match is a Job that judges what the Feed offered
**Chose:** a poll judges each new Release against every Title it names (by `title::comparable`, over name and aliases); where Decide accepts one, a Job starts with the accepted Releases stored on it (`job.offered`). Its Search step judges those instead of asking the Indexers. The column is cleared once a Release is chosen, so a Refusal searches for real.
**Over:** grabbing at the poll, outside a Job; a search per match.
**Because:** one path, Decide in a Job, picks and explains every grab, and a Feed's Release is already in hand. Judging at the poll keeps a Feed full of rejects from starting a Job each.
**Revisit if:** offered Releases go stale before the Job reaches Fetch, e.g. while the Job waits on the Rate limit.

### The comb's clock lives in memory and hurries after a gap
**Chose:** one comb search per `3600 / comb_per_hour` seconds, or `comb_catch_up_per_hour` for `comb_catch_up_hours` after a gap opens; during catch-up a Part last searched before the gap opened is due whatever its rest. The next start time is in memory; a gap is in the `feed` table.
**Over:** a stored comb schedule.
**Because:** after a restart the comb starts at once, then at its rate, which is what a restart wants; the gap that drives catch-up survives the restart because it is found by the first poll after it.
**Revisit if:** restarts are frequent enough that their first comb search adds up.

### Paced starts, not per-host limits
**Chose:** the worker starts at most one search for a Part never searched or for the no-Feed fallback, and one match, per `start_spacing_seconds`, most overdue first. The comb has its own rate. The HttpClient's per-host interval stays as the backstop; for Indexers and TMDB the Rate limit is.
**Over:** starting every due Part at once and letting the per-host limit queue them.
**Because:** a library of hundreds of Wants would otherwise burst at every Indexer after a restart or an import, and queued requests hold Jobs in `searching`.
**Revisit if:** one spacing is wrong for both Indexers and the metadata source.

### A missing plugin fails its Step, not the start
**Chose:** the download client is an `Option` in `Plugins`; without one, Fetch fails and says so. No Indexers fails Search the same way.
**Over:** refusing to start `serve` until both exist.
**Because:** shadow mode needs only Indexers and Rules, and phase 1 runs in shadow first. Indexers come from Config, which can be empty at start.
**Revisit if:** shadow mode is no longer how a deployment starts.

### A Workspace never hardlinks
**Chose:** `hardlink` is dropped from whatever order `engine.workspace_storage` gives, and an explicit `placement_methods` that names it is refused at startup.
**Over:** letting `plain` hardlink Workspaces to save space.
**Because:** a hardlinked Workspace file is the seeding file, so a Processor that edits in place changes the Download. A Workspace is made only when a Processor applies, and files a Processor only reads (archive volumes) stay out of it, so on a plain filesystem the copy is of the loose files beside an archive, not the Download.
**Revisit if:** Processors only ever write new files beside the originals.

### Indexers through a trait, Profiles, the Library and Parsers direct
**Chose:** `Plugins.indexers` is the engine's `Indexers` trait, filled by a closure over `bowerbird_indexers::Indexers::indexers`; Profiles (`bowerbird_rules::Profiles`), media files (`bowerbird_library`) and Parsers (`bowerbird_parser::for_kind`) are concrete crates the engine depends on.
**Over:** one pattern for both, either all traits or all direct dependencies.
**Because:** more Indexer protocols are coming, each its own crate, and none should depend on the engine. Rules and the Library have one implementation each, so a trait would only hide it. `for_kind` is the one place a Kind picks its Parser, shared with `release_parse` and `release_explain`. The Matcher also differs by Kind but stays `Plugins.matcher`, with `KindMatcher` dispatching, because the engine flow tests swap in `FakeMatcher`; nothing fakes the Parser. A new per-Kind piece follows the same test: a plugin if tests fake it, a `for_kind` function if not.
**Revisit if:** a Kind needs a Parser that tests must fake, or the Matcher no longer needs a fake.

### A Part with a media file stays available
**Chose:** while a Part has a live media file, every Job transition leaves it `available`; an upgrade Job shows in `job_list`, not on the Part.
**Over:** `searching` and `downloading` during an upgrade.
**Because:** the file is in the Library the whole time, and a failed upgrade would otherwise send the Part to `missing`.
**Revisit if:** people need to see upgrades in progress from the Part.

### Retire the old file after the commit
**Chose:** the new file is placed, then recorded with the old rows marked `replaced_by` in one transaction, then the old files are removed. Never in shadow mode. Every other live file of the Part is retired, a second adopted edition included, but a piece joined by a guess only loses its row, its file left on disk (library.md, films in pieces). Placing never replaces a file; a new file taking the old one's name deletes it just before, the Part `processing` meanwhile ([file-safety.md](file-safety.md#placing-never-replaces-the-old-file-under-the-same-name-goes-just-before)). Placing a film raises `videos_beside` naming other videos in its folder that may be films.
**Over:** removing the old file before or inside the transaction.
**Because:** a crash leaves at worst an orphan file, never a Part without one. Decide never replaces a file that meets no Level, since it may be one the scan adopted (rules.md). A guessed piece or a video beside may be another film, so deleting it is a person's call (#159 8.9).
**Revisit if:** orphans from crashes show up; a sweep over replaced rows can remove them.

### Cancel at a Step boundary, and remove what only the Job used
**Chose:** before each advance, a Job whose Want is cancelled or whose every Part is `skipped` ends `cancelled` with a step result saying why. Its Download is removed with its files unless another running Job holds it. A `cancelled` Job does not count as a search.
**Over:** stopping Jobs inside `want_rescope` or `want_cancel`; keeping the Download for seeding.
**Because:** the worker already owns every Job transition and the client calls, and a running Job has placed nothing yet, so the partial files serve no one. A cancelled Job never searched to the end, so a Part back in its Scope is searched at once.
**Revisit if:** private trackers need cancelled Downloads to keep seeding.

### A Job takes every Part its Release holds
**Chose:** a Job holds a set of Parts (`job_part`). A season's missing, due episodes are one Job that searches for the season when there is more than one. Decide ranks accepted Releases by Parts held, then Level and closeness to its target, then Revision; the Job keeps what the winner holds and the rest go back to `missing`. A Release holding a `skipped` Part, or another Job's, is refused; one holding an `available` Part must be an upgrade for each, and must hold every Part that Part's multi-episode file holds. A multi-episode file is one media file row per Part, removed only when no Part still lives in it.
**Over:** taking a pack over a partly skipped season and leaving the skipped episodes unplaced.
**Because:** the operator picks seasons and episodes, so a pack that brings back what they left out should lose to singles, and one rule then covers packs and multi-episode files. A season Job that finds no pack takes one single; the episodes it lets go carry no history from it, so each is searched alone at once.
**Revisit if:** a partly skipped season is often only offered as a pack, multi-episode files never upgrade because only singles are offered, or the media file key (Root, path, Part) gets in a rescan's way.

### A full season wins, but never for one missing episode
**Chose:** a season pack is taken only when it fills more than one missing episode of its season (in the Scope, with no file or shadowed choice, not downloading under another Job). It takes every missing episode and, of those with a file, only what it upgrades. Episodes another Job holds stay with it: one downloading is not counted, one still searching is counted but not taken. With one missing the pack is ruled out and that episode's own Release is waited for, unless a person takes it by hand.
**Over:** refusing a pack that holds another Job's episode; cancelling those Jobs; replacing every file of the season with the pack's.
**Because:** the project's ruling (#325), for simplicity: a full season wins, but a season's download for one episode is not worth it. A Download in flight may be nearly done, and leaving it costs only the overlap in the pack. A file the pack does not better would be a near-identical download.
**Revisit if:** packs often arrive while singles download; or a pack that betters the season's files with one episode missing should be taken (today it is not).

### Show refresh times live in memory
**Chose:** the worker remembers when it last refreshed each matched show in memory, with the show status that lookup returned, refreshing each once per `title_refresh` run (daily by default), or at most once a week once it has ended, paced with matches through the same spacing. After a restart nothing is due until the next run.
**Over:** a table of refresh times; storing the status on the Title.
**Because:** a refresh is idempotent and cheap behind the TMDB cache, and the pacer spreads the post-restart round. The status matters only between two refreshes, and the first refresh after a restart learns it again, so a column would buy pacing nothing.
**Revisit if:** restarts are frequent and libraries large enough that the round after one matters.

### Download progress lives on the Part rows, written each poll
**Chose:** while a Job waits in Fetch, every poll writes the client's Download progress to each of its Parts (`part.download`, cleared when a Part leaves `downloading`); `Job::download` reads it back. The client's `queued` stays in that progress, not in a new Part state.
**Over:** keeping it in the engine's memory; a `job` column; a `queued` Part state.
**Because:** `title_get` and `title_list` live below the engine and cannot read its memory or tables, and a CLI process has no worker at all. The cost is one UPDATE per poll per running Download. A `queued` Part state would need every reader of Part states (Want state, Scope, the scheduler) to treat it as `downloading`.
**Revisit if:** many Downloads at a short poll interval make the writes visible.

### A refused Release sends the Job back to Search
**Chose:** a Refusal returns the Job to Search at once for the Parts still worth a try; Decide skips Releases refused for any Part they hold. When nothing acceptable is left the Job ends `failed`, and the Feed and the comb look again.
**Over:** keeping the ranked Search results on the Job and taking the next one.
**Because:** one path, Decide, picks Releases, so a Refusal needs no second ranking that could disagree with it, and no Releases stored per Job. The cost is one more search per Refusal.
**Revisit if:** Indexers rate-limit hard enough that the extra search matters.

### Why a Want took nothing is read from its Job's steps
**Chose:** a Decide that takes nothing records a Missed as its failed `choose` step's detail; `want_list` and `want_get` (in the store) read it from each missing Part's latest failed Job.
**Over:** a column on the Part or Want; working it out from the `judged` steps on each read.
**Because:** a folded Job keeps only its latest search's steps, so the step already is the last look, and Retention keeps each Part's latest Job. The best that missed needs the Quality and a ranking only Decide has. The cost: the store reads the engine's tables, as Retention does, so a test of the store migrates every area (`bowerbird_store::testing`). It matches the detail by its serde tag `"missed"`, since it cannot see `StepDetail`: renaming that variant silently empties `WantDetail::missed`.
**Revisit if:** listing Wants slows on that per-Want read.

### Refusals are keyed by Release name
**Chose:** a Refusal names the Release as Indexers list it, plus the client's id (a torrent's info hash) when there was one. Decide compares names, case aside.
**Over:** an Indexer guid, or the info hash.
**Because:** `Release` carries no guid, and the info hash is known only after Fetch. The same name on two Indexers is almost always the same upload, so refusing it everywhere is what we want.
**Revisit if:** different uploads under one name get refused together often enough to matter.

### Stall clocks live in memory
**Chose:** the worker keeps each running Download's last progress and when it last moved, by Job, in memory. The clock runs only while the client says `downloading`.
**Over:** a column per Download.
**Because:** only the worker reads it, and a restart only restarts the clock: the limit is generous anyway. A Download queued or paused in the client waits on the client, not on its peers.
**Revisit if:** restarts are frequent enough that stalled Downloads are never given up.

### One give-up limit for every stalled Download
**Chose:** `downloads.give_up_after_minutes` (60) for a Download that never got data and for one that stopped making progress.
**Over:** a shorter second limit for a Download that never got data.
**Because:** a person reads and sets one number; "no seeders" and "no progress" are the same wait to them. Only tests leaned on the shorter one.
**Revisit if:** magnets that never start hold a Part up long enough that people ask for a faster give-up.

### Keep a placed Download by default
**Chose:** a placed Download stays in the client to seed (`downloads.after_placing: keep`); `remove`, `remove_at_ratio` or `remove_after_days` take it and its files out, checked at every poll.
**Over:** removing at once, or a ratio limit by default.
**Because:** placement shares blocks or hardlinks where the Root allows, so seeding costs nothing there; on a Root that copies, keeping doubles the space until removal, which the setting's note says. Days count from placing, not from the client's seeding time, so any client works, and a Download refused after placing some Parts can still be removed.
**Revisit if:** many seeding Downloads make the per-poll status calls (only made with `remove_at_ratio`) a load on the client.

### Refuse only what the Release is to blame for
**Chose:** a Release the download client would not add (or already holds outside the category), a Download that failed, stalled or vanished, came out under a quarter of the Release's size, held no video the Matcher took for a Part, or that a Processor or Verify refused, refuses the Release. Naming, Placer and Processor errors still send the Part `needs_help`. A Download is removed only when nothing was placed from it; a Release placed for some Parts ends the Job, and the comb searches the rest.
**Over:** refusing on every failure after Fetch.
**Because:** another Release cannot fix a broken naming template or a full disk, and refusing on those would burn through every Release before anyone looks. A placed file may share blocks with the Download, which keeps seeding.
**Revisit if:** a failure that goes `needs_help` turns out to be the Release's fault often enough to refuse.
