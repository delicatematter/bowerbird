# Engine

### Resume by unit, not by Step
**Chose:** a Job persists at three points: the chosen Release (after Search and Decide), the client's download id (after Fetch), and the end (after Process, Place and Announce). A restart reruns the unit it stopped in.
**Over:** persisting after every Step.
**Because:** searching again is harmless, and a Workspace is rebuilt from the Download the client still holds. Writing a unit's step results in one transaction with the state change means a half-run unit leaves no trace to explain away.
**Revisit if:** a unit gets expensive to repeat, e.g. a long unpack.

### One step result per Release in Decide
**Chose:** each Release gets one `rule chain` step result; every Rule's Decision sits in its `detail`, rejects included, since `bowerbird_rules::RuleChain` runs every Rule (rules.md).
**Over:** one step result per Rule per Release.
**Because:** a search returns dozens of Releases and a Profile runs several Rules, so per-Rule rows bury `job_get` output. The reason line already names the Rules that lost it.
**Revisit if:** someone needs to query step results by Rule.

### Shadow mode is fixed when a Job starts
**Chose:** `job.shadow` copies `engine.shadow` at `want_search`.
**Over:** reading the setting at Decide.
**Because:** a settings change during a Job then never strands a grab halfway, and the Job explains itself.
**Revisit if:** someone wants to promote a shadowed decision into a grab; that is a new Job.

### Matching is not a Job Step
**Chose:** `want_search` refuses a `pending` Want. The worker matches pending Wants on its own schedule, outside any Job, writing through `want::match_title` as `want_match` does.
**Over:** a match Step at the start of every Job.
**Because:** matching writes Titles and Parts, not one Part's attempt. One writer of Parts keeps the two paths from disagreeing.
**Revisit if:** agents keep calling `want_search` on pending Wants.

### The worker matches only an unambiguous result
**Chose:** the worker takes a search result only when it is the one result whose name (as `title::comparable` sees it) and year agree with the Want's, or when the Want's Title already has ids. Otherwise it records a Match attempt with the candidates and retries later.
**Over:** `want_match`'s rule, where TMDB's popularity order breaks a tie between films of the same name.
**Because:** nobody checks an automatic match before Jobs grab for it, so a wrong film costs a download. An agent asked to pick is cheap.
**Revisit if:** many Wants sit in `match_attempt_list` with one obvious candidate.

### The job table is the search schedule
**Chose:** a Part is due again `search_interval_minutes` after its last Job ended, doubling from the second Job in a row that ended without the Part (failed or shadowed), up to `search_max_interval_minutes`: 6, 12, 24, then 48 hours. No schedule table.
**Over:** a per-Part schedule row with its own next-search time.
**Because:** the Jobs already say when each search happened and how it ended, and `want_search` Jobs count without extra writes. A Job that ran out of Releases after Refusals counts too. An Indexer outage also counts as a miss, pushing Parts toward the longest wait; acceptable for now.
**Revisit if:** the window query over `job` gets slow, or a Part needs a schedule no Job explains.

### A fresh Part is searched every half hour
**Chose:** for `engine.fresh_days` (2) after a missing Part comes out, it is due `engine.fresh_interval_minutes` (30) after its last Job; after that the back-off counts that run of misses as one. Upgrades never get the short interval.
**Over:** the back-off from the first day, where one early miss meant a 6-hour wait.
**Because:** a new episode's Releases arrive in its first hours, from several groups. Counting the fresh misses as one keeps the first retry after the window at 6 hours instead of jumping to 48.
**Revisit if:** Indexers rate-limit a library with many episodes out the same day.

### A shadowed Job counts as a search that found nothing
**Chose:** in shadow mode, one shadowed Job per due Part, or due season, per interval, and the interval grows as if nothing acceptable turned up.
**Over:** recording a new shadowed Job only when the best Release changes.
**Because:** its Parts stay `missing`, so the next search most likely says the same. Only recording a change would still search every interval and need per-Part state for a mode that is temporary. Each shadowed Job is also the honest record of a search the Indexers answered.
**Revisit if:** shadow runs need to notice a better Release soon after it appears.

### Paced starts, not per-host limits
**Chose:** the worker starts at most one search, and one match, per `start_spacing_seconds`, most overdue first. The HttpClient's per-host interval stays as the backstop; for Indexers and TMDB the Rate limit is.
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

### Indexers through a trait, Profiles, Libraries and Parsers direct
**Chose:** `Plugins.indexers` is the engine's `Indexers` trait, filled by a closure over `bowerbird_torznab::Indexers::indexers`; Profiles (`bowerbird_rules::Profiles`), media files (`bowerbird_library`) and Parsers (`bowerbird_parser::for_kind`) are concrete crates the engine depends on.
**Over:** one pattern for both, either all traits or all direct dependencies.
**Because:** more Indexer protocols are coming, each its own crate, and none should depend on the engine. Rules and the Library have one implementation each, so a trait would only hide it. `for_kind` is the one place a Kind picks its Parser, shared with `release_parse` and `release_explain`. The Matcher also differs by Kind but stays `Plugins.matcher`, with `KindMatcher` dispatching, because the engine flow tests swap in `FakeMatcher`; nothing fakes the Parser. A new per-Kind piece follows the same test: a plugin if tests fake it, a `for_kind` function if not.
**Revisit if:** a Kind needs a Parser that tests must fake, or the Matcher no longer needs a fake.

### A Part with a media file stays available
**Chose:** while a Part has a live media file, every Job transition leaves it `available`; an upgrade Job shows in `job_list`, not on the Part.
**Over:** `searching` and `downloading` during an upgrade.
**Because:** the file is in the Library the whole time, and a failed upgrade would otherwise send the Part to `missing`.
**Revisit if:** people need to see upgrades in progress from the Part.

### Retire the old file after the commit
**Chose:** the new file is placed, then recorded with the old rows marked `replaced_by` in one transaction, then the old files are removed. Only when the Profile allows upgrades, never in shadow mode.
**Over:** removing the old file before or inside the transaction.
**Because:** a crash leaves at worst an orphan file, never a Part without one. A Profile without upgrades keeps both files, since the old one may be one the scan adopted. Every other live file of the Part is retired, a second adopted edition included.
**Revisit if:** orphans from crashes show up; a sweep over replaced rows can remove them.

### Upgrades share the search schedule, behind missing Parts
**Chose:** an available Part below its Profile's cutoff is due on the same job-table back-off as a missing one, with its own `upgrade_interval_hours` (24) and `upgrade_max_interval_hours` (a week), through the same pacer. Every due missing Part starts before any upgrade. `want_search` starts an upgrade at once: the interval throttles only what the worker starts unasked.
**Over:** a scheduler of its own, or one queue ordered by how overdue each Part is.
**Because:** one pacer keeps upgrades and missing Parts from bursting at an Indexer together. A Part without a file matters more than a better copy, so a long-overdue upgrade still waits. A library of files below the cutoff backs off to weekly instead of searching daily forever.
**Revisit if:** upgrades never get a turn because missing Parts always fill the pacer.

### Cancel at a Step boundary, and remove what only the Job used
**Chose:** before each advance, a Job whose Want is cancelled or whose every Part is `skipped` ends `cancelled` with a step result saying why. Its Download is removed with its files unless another running Job holds it. A `cancelled` Job does not count in the search back-off.
**Over:** stopping Jobs inside `want_rescope` or `want_cancel`; keeping the Download for seeding.
**Because:** the worker already owns every Job transition and the client calls, and a running Job has placed nothing yet, so the partial files serve no one. A cancelled Job never searched to the end, so a Part back in its Scope is searched at once.
**Revisit if:** private trackers need cancelled Downloads to keep seeding.

### A Job takes every Part its Release holds
**Chose:** a Job holds a set of Parts (`job_part`). A whole season missing and due is one Job that searches for the season. Decide ranks accepted Releases by Parts held, then score; the Job keeps what the winner holds and the rest go back to `missing`. A Release holding a `skipped` Part, or another Job's, is refused; one holding an `available` Part must be an upgrade for each, and must hold every Part that Part's multi-episode file holds. A multi-episode file is one media file row per Part, removed only when no Part still lives in it.
**Over:** taking a pack over a partly skipped season and leaving the skipped episodes unplaced.
**Because:** the operator picks seasons and episodes, so a pack that brings back what they left out should lose to singles, and one rule then covers packs and multi-episode files. A season Job that finds no pack takes one single; the episodes it lets go carry no history from it, so each is searched alone at once.
**Revisit if:** a partly skipped season is often only offered as a pack, multi-episode files never upgrade because only singles are offered, or the media file key (Library, path, Part) gets in a rescan's way.

### Show refresh times live in memory
**Chose:** the worker remembers when it last refreshed each matched show in memory, with the show status that lookup returned, refreshing each once per `engine.refresh_interval_hours` (24), or `engine.ended_refresh_interval_hours` (a week) once it has ended, paced with matches through the same spacing. After a restart every show is due once more.
**Over:** a table of refresh times; storing the status on the Title.
**Because:** a refresh is idempotent and cheap behind the TMDB cache, and the pacer spreads the post-restart round. The status matters only between two refreshes, and the first refresh after a restart learns it again, so a column would buy the schedule nothing.
**Revisit if:** restarts are frequent and libraries large enough that the round after one matters.

### Download progress lives on the Part rows, written each poll
**Chose:** while a Job waits in Fetch, every poll writes the client's Download progress to each of its Parts (`part.download`, cleared when a Part leaves `downloading`); `Job::download` reads it back. The client's `queued` stays in that progress, not in a new Part state.
**Over:** keeping it in the engine's memory; a `job` column; a `queued` Part state.
**Because:** `title_get` and `title_list` live below the engine and cannot read its memory or tables, and a CLI process has no worker at all. The cost is one UPDATE per poll per running Download. A `queued` Part state would need every reader of Part states (Want state, Scope, the scheduler) to treat it as `downloading`.
**Revisit if:** many Downloads at a short poll interval make the writes visible.

### A refused Release sends the Job back to Search
**Chose:** a Refusal returns the Job to Search at once for the Parts still worth a try; Decide skips Releases refused for any Part they hold. When nothing acceptable is left the Job ends `failed` and the search back-off applies.
**Over:** keeping the ranked Search results on the Job and taking the next one.
**Because:** one path, Decide, picks Releases, so a Refusal needs no second ranking that could disagree with it, and no Releases (with links holding API keys) stored per Job. The cost is one more search per Refusal.
**Revisit if:** Indexers rate-limit hard enough that the extra search matters.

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
**Chose:** a Release the download client would not add (or already holds outside the category), a Download that failed, stalled or vanished, came out under a quarter of the Release's size, held no video the Matcher took for a Part, or that a Processor or Verify refused, refuses the Release. Naming, Placer and Processor errors still send the Part `needs_help`. A Download is removed only when nothing was placed from it; a Release placed for some Parts ends the Job, and the back-off searches the rest.
**Over:** refusing on every failure after Fetch.
**Because:** another Release cannot fix a broken naming template or a full disk, and refusing on those would burn through every Release before anyone looks. A placed file may share blocks with the Download, which keeps seeding.
**Revisit if:** a failure that goes `needs_help` turns out to be the Release's fault often enough to refuse.
