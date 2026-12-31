# Downloads

This doc exists so that a download is never thrown away for the wrong reason. Read it before you change how a running download is watched, when a release is refused, what a cancel does, or when anything is removed from the download client. Without it, the likely mistakes are a hit-and-run on a private tracker, good releases refused for a full disk, and a download removed while something else still needs it.

How a release is chosen is in [engine.md](engine.md) and [choosing.md](choosing.md). What only one client does is in [qbittorrent.md](qbittorrent.md), [transmission.md](transmission.md), [deluge.md](deluge.md) and [rtorrent.md](rtorrent.md).

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../diagrams/downloads-dark.svg">
  <img src="../diagrams/downloads-light.svg" alt="A release is added to the client. If the client is down or at fault, the job waits and refuses nothing. A stuck download is removed and its release refused. One ruled out by its profile is removed only once another release fits, and its release is not refused. A canceled one is removed and its release is not refused. A complete one cannot be canceled. It is placed, or its release is refused and the next one tried. Either way it then seeds until its tracker's rule removes it.">
</picture>

Three questions settle most cases:

1. **Whose fault is it?** Only a fault of the release refuses it. A fault of the client, the disk or a path does not.
2. **Is the download complete?** An incomplete one can be removed at once. A complete one follows its tracker's seeding rule, whether or not it was placed. The one exception [holds a program](#a-program-refuses-a-torrent-and-ends-its-seeding).
3. **Does anything else hold it?** The client keeps one download per info hash, so several jobs may share it. The last one to let go removes it.

## What every client does alike

### One client at a time, each a settings section
**Chose:** `downloads.client` names the program, and new downloads go to it alone. Every other part of Bowerbird sees a `DownloadClient` and never asks which.
**Over:** a config kind for download clients.
**Because:** a config kind would need the engine to pick among several. With a section each, the other client's address and secret are still there when a person goes back.
**Revisit if:** two clients at once are wanted.

### A mark says which downloads are Bowerbird's
**Chose:** each carries Bowerbird's category, label or `d.custom1`. A list keeps only those, and a remove is refused for one without it. An add that finds the torrent there claims it only with the mark, else the release is refused.
**Over:** the download folder as the mark; claiming any torrent with that hash.
**Because:** a folder can hold another program's torrents, and a remove with files would delete them.

### Only a fault of the torrent refuses the release
**Chose:** a torrent the client cannot read, or takes none that large, refuses it. Any other failed add makes the job wait. Later, only the client's own file error, such as a full disk, reads `error`, and the job waits. A tracker's words change no state. They show once the download is stuck (`DownloadClient::why_stuck`), asked once a poll for each stuck one.
**Over:** reading the trackers of every download; asking from `download_list` or the live read.
**Because:** another release would meet the same disk, and a download may go on from other peers after a tracker failed. Asked in the poll, it is one call per stuck download, however many pages are open. A tracker's URL carries the passkey, so only its message is passed on.

### A file list that is no release's refuses it
**Chose:** a torrent that lists a program is refused as `holds_program`, and one with neither a video nor an archive as `not_media` (`Engine::not_media`). A torrent file is read before the add. For a magnet, the job asks the client for the files each round until it knows them. One still running is removed at once, unless its tracker makes it finish.
**Over:** letting it download, since only videos are placed; the client's own list of excluded names.
**Because:** a program was downloaded and then shared with others from the user's client. The types are one fixed list of what runs, installs or mounts something when opened (`PROGRAM_EXTENSIONS`). `.jar` is not on it, since Blu-ray menus hold some, nor `.com`, since a site's text file can end so. The end of a name is trimmed first, since Windows drops dots and spaces there. A disc image can be the film, so it counts only while `storage.allow_unchecked_files` is off.
**Revisit if:** a good release is refused for a file on the list.

### A program refuses a torrent and ends its seeding
**Chose:** while `security.refuse_programs.enabled` is on, a program refuses the release wherever it is found, a person's pick too. An archive shows its files only once it is here: Unpack reads its list before it writes anything and answers `HoldsProgram`. A complete download refused for a program is removed at once with its files (`refusing_program`). This is an exception to its tracker's seeding rule. It goes through `remove_download` like any other, so its files stay where another torrent uses them or they lie in a media path. Off, only this refusal goes: a program is still no media, so nothing places it, and a torrent of nothing else is refused for having no video.
**Over:** seeding it out by the rule; no switch.
**Because:** in December 2026 a hijacked torrent site served zips that held only a program. Seeding one on spreads it from the person's own client, which is worse than an early stop on one tracker. The switch is there for a person who knows better.
**Revisit if:** a tracker punishes these early stops, or programs come in 7z archives, which Bowerbird does not open.

### A torrent far larger than its listing is refused
**Chose:** `security.listed_size_tolerance`, 25%, is how much larger than listed a torrent may be. Past it the release is refused as `larger_than_listed` (`Engine::not_as_listed`), from the torrent file before the add, or from a magnet's files while it runs. A person's pick is not. The room check then asks for the torrent's own size (`same_file::own_bytes`): too little, and the job waits as before the add, a magnet out of the client.
**Over:** the room check alone; no tolerance; refusing a complete download.
**Because:**
- The listed size chose the release and claimed its room, so a false one spends the disk others count on.
- Sites round and count in different units. One that writes GB and counts by 1024 lists 7% too little, 10% in TB, and one decimal hides up to 5% more. A listing can also leave out samples and subtitles.
- A pick overrules the size. A complete download has already cost its space.
- A magnet's room is checked once, and its list is kept. Checked again, space the client set aside for it would read as taken, and it would be removed and added in turns.

**Revisit if:** good releases are refused by it.

### A media path names its own download folder
**Chose:** a required `download_folder` on the media path, as Bowerbird sees it. The path mappings turn it into the save path. A folder no mapping covers, or none, holds the download back and refuses no release. The media path is chosen before the add as at placement, by [`media_path_choice::choose`](../../crates/bowerbird-library/src/media_path_choice.rs).
**Over:** the client's own default folder, which can change or lie inside the library without a save here; a category or a save path per kind.
**Because:** files share space only within one filesystem, and each media path can be on its own.
**Revisit if:** titles often change media path between the add and the placement: the file is then a full copy again.

### Each download has a folder of its own
**Chose:** the save path is `<download folder>/<info hash>` (`own_folder.rs`). The hash is the first of `DownloadClient::ids_of`: v1, or v2 cut to 40 characters where there is no v1. `.bowerbird-seed` names its folders the same way. A strict cross-seed goes into the folder of the download it shares files with. Nothing records the folder: the client says where a download is saved, so one that an older build saved in the download folder itself is still found. For a download that a person removed in the client, Bowerbird tries the client's id for it in each download folder set now. That misses a hybrid torrent's folder in qBittorrent, which knows it by its v2 hash. An empty folder that stays is not worth a stored path.
**Over:** comparing the names in a new torrent with those of the others; a folder named by the release or the job.
**Because:** two torrents can name the same file, by accident or on purpose. In one folder the second is written over the first, and a library file that is a hard link to it changes too. The hash is known before the add, also of a magnet, and no two torrents share it.
**Revisit if:** a client's folder for unfinished downloads matters. It is the client's own setting, and torrents can still meet there.

### `client_unavailable` comes from the worker's own calls
**Chose:** a call of the worker that fails as unavailable raises it, and any answer closes it. One marked `error` is closed only by the round's `list`, which sees every download, and not while a job waits to try [a turned-down add](#a-job-fetches-nothing-while-the-client-is-down-or-turning-down-adds) again. A start never closes it, since nothing was asked yet. `download_list` writes nothing.
**Over:** a poll only for the warning; raising it when the Downloads page reads.
**Because:** a warning is raised by the state it describes, never by a read. The round lists even when nothing downloads, so a client that is down shows within one poll.

### The worker waits for the client at start
**Chose:** before its first round it lists the client until it answers, with 5, 10, 20 and 40 seconds between.
**Over:** letting the first round raise the warning; holding the warning back while rounds run, which needs a second state.
**Because:** when a host starts, the network or the client comes up a moment after Bowerbird, and the next round would close the warning again. The cost: the first searches and asks may wait 75 seconds.
**Revisit if:** work that needs no client must start the moment Bowerbird does.

### A refused sign-in is `unavailable`, marked `refused`
**Chose:** `ErrorKind::Unavailable` with `client_state` `refused`, or `off` when its secret is not set. Pages read the state, never the message.
**Over:** `unauthenticated` or `forbidden`.
**Because:** `unavailable` keeps a job waiting; other kinds fail its step. `unauthenticated` would also tell a browser that its own session ended.

### The Downloads page reads the category in one call, through the engine
**Chose:** `download_list` makes one `list` call and joins it to the running and seeding jobs by client download id. A failed call shows as the client's `down` state.
**Over:** a call per held download; the page joining the list to `job_list`.
**Because:** only the engine knows which job and title hold a download. `ClientDownload` names its fields, so the client's own record, with its tracker URL and paths, never reaches a page.

## Adding

### A job fetches nothing while the client is down or turning down adds
**Chose:** a job with a release it has not added fetches no torrent file in two cases:

- while `client_unavailable` is open for any state but `error`
- for ten minutes after the client turned down an add; then the job tries once

The warning for turned-down adds stays open through those tries. It closes when an add gets another answer, or when no job waits to add. The turned-down add is kept in memory only, so after a restart the first waiting job tries at once.
**Over:** fetching every round; waiting on any open `client_unavailable`; keeping the fetched file between rounds; closing the warning after ten minutes; storing the turned-down add.
**Because:** each fetch is a call to the tracker for a file the client cannot take yet. Only an add tells whether adds work again. `error` means one torrent the client stopped, and that must not hold back every other job. A warning that closes between tries makes one fault look like many.
**Revisit if:** a client turns down adds one torrent at a time, so that one must not hold back every job.

### A download in progress is removed from the client left for another
**Chose:** the job removes its download from the client it was added to, with its files, before it fetches the release again (`Engine::leave_client`). It reaches that client by the kind and address stored on the job and the sign-in in its settings. A finished download stays. So does one the client does not answer for, one outside Bowerbird's category, and one whose files Bowerbird may not delete. When another torrent there uses its files, or the client does not say, only the download goes and the files stay. The release is fetched again 250 ms after the files are gone from the disk, or after 5 seconds: a client in a container on a Mac sees a deleted folder a moment longer, and Deluge then ends in error.
**Over:** leaving every download there; removing them inside the save.
**Because:** both clients save to the same folder, and two programs writing one file spoil it. A job's step survives a restart and also covers a save by an agent. Deluge answers a removal up to 22 ms before it deletes the files. Given the release by then, rTorrent counted on the old file and ended in error.

### A download no job holds is added anew
**Chose:** before an add, a download of the same torrent in Bowerbird's category that no job holds is removed with its files kept, then added again (`Engine::clear_given_up`).
**Over:** taking it over as it stands.
**Because:** the client calls it finished from what it once wrote. Another client can have written over those files since. A fresh add makes the client check them, and keeps what is good.

## Progress

### One request per round for every running download
**Chose:** a round asks the client once (`DownloadClient::downloads`) for every download its jobs watch in `fetch`. A job that adds its download during the round asks for that one alone. Files (`DownloadClient::files`) are read only once a download completes, and in `process`.
**Over:** a status call per download, with its files, every round.
**Because:** each request waits on the per-host gap, so two per download made a round of 50 downloads take 50 s.

A download missing from the answer is gone. The exception is one just added that the client has never listed, which gets 60 seconds. An error in the answer applies to every job it covers.
**Revisit if:** a client cannot read many downloads in one call.

### Open pages read running downloads every 2 s, apart from the round
**Chose:** while a live stream is open, a task of its own reads every download in `fetch` with one `downloads` call every 2 s, and sends one `downloads` nudge for all of them. It logs no event and stores a read only when its state is new (next entry). The round keeps the stall clock and makes every move. The task gets its ids from memory the round fills. It waits on the stream count and that map, and polls neither.
**Over:** a shorter round; a nudge per download.
**Because:** a page wants figures as fresh as the client has them, about every 1.5 s, but only while someone watches. A shorter round would write the parts and run every job each time. A stream queues 32 messages and drops nudges past that, so 50 nudges for 50 downloads would lose most.
**Revisit if:** another client charges per request, or an open stream stops meaning that someone is watching. A hidden tab holds one open too.

### Every read of the client stores a new state
**Chose:** the live read and `download_list` store a running download's state on its parts when it differs from the stored one (`keep_states`). A stuck mark is kept only while the client says it downloads. The live read stores through one task that takes only the newest read, so a slow store never slows the reads, and writes stay in order.
**Over:** `download_list` serving the stored state; the want reading the client.
**Because:** the want's state comes from the store, while pages and `download_list` show what the client says. Without this, one download read Downloading in one place and Queued in another for up to a round. A state changes seldom, so the writes are few.
**Revisit if:** a state change must reach a want with no page open and no `download_list` read before the next round.

### Download progress lives on the part rows, written when it changed
**Chose:** while a job waits in `fetch`, a poll whose figures differ from the stored ones writes them to each of its parts (`part.download`). Those parts are `downloading`, or `available` under an upgrade. Any other state set on the part clears them. The client's `queued` stays in the progress and is no part state. `reported_at` is when the client first gave the stored figures.
**Over:** the engine's memory; a `job` column; a `queued` part state.
**Because:** the library card is read by the store's `want::titles`, which can reach neither the engine's memory nor the `job` table. A held film's card must read "Downloading 42%" while its upgrade downloads. The cost is one UPDATE per poll for each download that moved. A `queued` part state would need every reader of part states to treat it as `downloading`.

### Choosing and Queued come from the job at read, not from the part state
**Chose:** `PartActivity` reads a part's running job at every read. A job choosing reads `choosing`. A job with a release the client does not have yet, or a download in the client's queue, reads `queued`. Want progress counts by it, and `title_read` serves it on each part, so a part's word and its want's count agree. The stored part stays `searching` until the client has the release.
**Over:** setting the part `downloading` when `decide` takes a release.
**Because:** other readers use `searching` to ask whether a part still waits on a search, like the `still_wanted` warning. Moving it earlier changes them for one round. The cost: a job waiting in `fetch` on a read-only media path reads `queued`, not `read_only`.
**Revisit if:** the read-only case shows up, or the part needs the word stored.

### One list of the category every round
**Chose:** each round ends with one `list` of the client's category, after the jobs moved. `/metrics` reads the client's answer, speeds, bytes and complete downloads from it ([metrics.md](../metrics.md)). The seeding sweep reads its ratios from it.
**Over:** metrics from the running downloads alone; a list of the sweep's own every 10 minutes.
**Because:** seeding downloads are most of the upload and are not in the running read. A round with nothing running asks the client nothing else, so nothing would say it is down. One request to a local client every 30 s is cheap. Read after the jobs, the list holds a download added and placed in the same round.

## Stuck or ruled out

### Stall clocks live in memory, their start in the stored progress
**Chose:** the worker keeps each running download's last progress, and when it last moved, in memory. The clock runs only while the client says `downloading`. After 10 minutes without a byte, its kind and start go into the stored `DownloadProgress.stuck`. The day it is measured over, and since when it gains too little, go into `DownloadProgress.slow`. A restart resumes both clocks from there.
**Over:** a column per download; starting the clock again at each start.
**Because:** a limit counted in days would never be reached on a server restarted weekly. A download queued or paused in the client waits on the client, not on its peers. The 10 minutes keep the word off a download that pauses between pieces.
**Revisit if:** a client reports `downloading` for a torrent it is not trying to fetch.

### A stuck download is canceled by a schedule
**Chose:** BEHAVIORS.md 5.2 has the rule. Each day is measured on its own, and the day not over yet by its pace so far. The `stuck_downloads` schedule marks each stuck one in memory (`Engine::give_up_stuck`). At its next look the worker removes it and refuses its release with `blocked_by: bowerbird`. Past the tracker's `hit_and_run_threshold` it goes on and reads Stalled. There is no cap on refusals.
**Over:** keeping it until another release is found; a limit for each kind of stuck; two checks in a row before a cancel; canceling at any poll of the worker.
**Because:** a week under the least is not a slow torrent but a dead one, and one rule for every download is easy to say. A trickle of bytes would reset a clock that waits for no byte at all.
**Revisit if:** outages of the network, with the client up, cancel healthy downloads.

### A download the profile rules out is searched for once
**Chose:** a download that no longer fits its profile is replaced by another fitting one, and its release is not refused. A profile change, or a saved edit to its levels, marks the job (`profile_check`). The worker's next look judges the release, then looks at the job's alternatives, then searches once. With nothing found the download goes on and its parts are flagged `search_again`, like one that must finish. A feed's release can still replace it. A season pack is replaced only by releases that cover every part it still owes. A save counts what its edit rules out with the same `decide`, before the write.
**Over:** stopping it at once; a daily search of its own; judging at every poll or start; keying on the whole profile.
**Because:** stopping it at once can leave the part with nothing. The release does not change, so judging at every poll repeats the same `decide`. Judged again at a start, a season pack that a pick shrank to one episode reads as a pack for one episode, and is ruled out with no profile change. The flag's daily run already searches for what a download left short, so a second timer would do the same work. Only levels decide what a profile takes. Its other fields rank.
**Revisit if:** profile fields other than levels start ruling releases out.

### A better release replaces a running download, unless its tracker makes it finish
**Chose:** the worker judges the releases offered to a job since its choice (`JobRecord::newly_offered`) against the one downloading. A better one that holds every part replaces it, with cause `bettered` and no refusal. Past the tracker's `hit_and_run_threshold`, a share of the whole torrent, nothing Bowerbird chose stops it. The parts are flagged `search_again`, and the schedule of that name searches for them once no job holds them. The flag goes once every tracker asked has answered, so one that was down costs a second search, not the upgrade.
**Over:** keeping every better release until the running one is placed; keeping the found release and fetching it afterwards.
**Because:** a download just begun costs little to drop, and one a site counts as a hit and run costs the person's account. By the time the download is done, a new search knows more than the release kept.

## Refusals

### Refuse only what the release is to blame for
**Chose:** what happens depends on the cause:

| Cause | Result |
|---|---|
| **The release.** Its file list holds a program or no video. The client cannot read it, or holds it outside the category. It vanished. It came out under a quarter of its listed size. It held no video for a part, or one named for another episode or show. A processor or `verify` refused the file. It was stuck. | The release is refused and the next is tried. |
| **The title or the disk.** A naming, placer, guard or processor error. | The job ends and nothing is refused. The part is `missing` again, or keeps its file, and waits for a feed or an ask. |
| **The client.** No answer, a refused login, an add it would not take though it read the file, or a download it stopped on its own error: a full disk, a save path it cannot write, files gone. | The job waits, the client's warning says why, and work goes on once the client does. Nothing is refused. |
| **Another client is chosen, or it has another address.** The download is still in the one before. | The job removes it there if it is in progress, lets go of it and fetches the same release again. Nothing is refused. With no client set, it waits for one. A plan of the save says what is removed, what stays and what is finished but not placed (`left_behind` of `settings_save`), and the page asks. |

A release placed for only some parts ends the job, and the rest waits for a feed or an ask.
**Over:** refusing on every failure after `fetch`.
**Because:** another release cannot fix a title with no year or a full disk. Refusing on those would use up every release before anyone looks.
**Revisit if:** a failure that refuses nothing often turns out to be the release's fault.

### A download's file Bowerbird cannot read is sorted where it is read
**Chose:** Unpack and `verify` sort each read error with `Blame`:

- A file not where the client says, a permission denied or a disk error ends the job and refuses nothing. The step names the path and says to check the path mapping, the mount and the permissions.
- A file cut short, or bytes that do not decode, refuses the release.

Once the cause is gone, the next search takes the same release. The client answers with the download it still holds, and its files are placed.
**Over:** checking before `process` that every listed file opens; trying again each round.
**Because:** one missing mapping would otherwise refuse every release of every want, each one a download. The client also lists files it never downloaded, like one unchecked in it, so checking every listed file would stop a release over a file Bowerbird never reads.
**Revisit if:** a mapping misses only a later RAR volume. Unpack reports that as a missing volume, so the release is refused.

### A refused release sends the job back to search
**Chose:** a refusal returns the job to search at once, for the parts still worth a try. Decide skips releases refused for any part they hold. When nothing acceptable is left the job ends `failed`, and the feeds go on looking. A refused pick ends its job instead, and the profile chooses the next release.
**Over:** keeping the ranked results on the job and taking the next one.
**Because:** one path, `decide`, picks releases, so no second ranking can disagree with it. The cost is one more search per refusal.
**Revisit if:** trackers limit calls so hard that the extra search matters.

### Refusals are keyed by release name
**Chose:** a refusal names the release as trackers list it, plus the client's id (a torrent's info hash) when there was one. Decide compares names and ignores case.
**Over:** a tracker's guid, or the info hash.
**Because:** `Release` carries no guid, and the info hash is often known only after `fetch`. The same name on two trackers is almost always the same upload, so it should be refused on both.
**Revisit if:** different uploads under one name are often refused together.

### A job's refusal reads forgotten from the stored refusals
**Chose:** each `refuse` step of a job is a `JobRefusal`. It is `forgotten` when no refusal of that job names its release any more. A forgotten one still counts as a try, but Activity's Refused table leaves it out.
**Over:** matching each refuse step to a later step that took the same release again.
**Because:** the stored refusal is what `decide` skips, so it is what "refused" means. The cost: when a job refuses a release, has it forgotten, takes it again and refuses it again, both refusals read as kept.

## Cancels and picks

### A canceled download blocks its release
**Chose:** a download cancel removes the download with its files, ends the job and writes a blocked refusal. Its parts go back to `missing`, or stay held. Decide reads a blocked refusal for every part of the title, so a season pack canceled while it brought one episode stays blocked for the others.
**Over:** blocking nothing, so a feed brings the canceled release back within minutes; a mark on each part that held every search back until a person searched or picked.
**Because:** a cancel says "not this one". The want still says whether to look for another. Canceling the want, or a season of it, turns no release down, so it blocks none.
**Revisit if:** people cancel to stop a download for now, and miss the release later.

### Nothing cancels a complete download on its way into the library
**Chose:** these could stop a download: `title_cancel_download`, `title_cancel`, `title_update`, `title_set_profile`, `title_delete`, and a pick over it. Each makes its change, then asks `want::refuse_to_stop_moving` in the same transaction, and is refused with `want::MOVING`. `title_cancel_download` reads the client first, so the refusal starts at the last byte and not at the next round. The worker drops a cancel whose download completed after it was asked.
**Over:** a list of what each operation may do while a job is in `process` or `place`.
**Because:** the whole download is already here, so stopping it only wastes it. Asking after the change uses the worker's own rule (`want::wants_none`), so an operation and the worker never disagree.
**Except:** no media path takes the title. The download then moves nowhere until a person adds one, so it reads No place and can be canceled.

### A job that ended on a cancel stays `failed` and reads Canceled
**Chose:** the job stays `failed`. `job_list` serves `canceled` when its newest step is the refuse step of a person's cancel. That step names who canceled (`StepDetail::Canceled`).
**Over:** ending such a job in state `canceled`.
**Because:** the state `canceled` means no search ran. Pacing skips such a job when it reads when a part was last searched, and the fold reads `failed`.
**Revisit if:** another reader needs to tell such a job from a failed one.

### A pick over a running download rides on its cancel record
**Chose:** a pick of another release over what one running download holds writes `DownloadCancel::pick` on that job. The worker lets the download go and blocks its release. Then the same job goes on at `fetch` with the pick. A pick of part of what it holds takes those parts from it, and it keeps downloading the rest.
**Over:** ending the old job in the pick's transaction and starting a new one; a second kind of stored request.
**Because:** only the worker talks to the client about a job's download, and it already reads the cancel record each round. Ending the job from the pick would race a transition the worker is working out. In the same job, its parts stay held, so no other job takes them in between.
**Revisit if:** a pick should replace several running downloads at once.

## Leaving the client

### A placed download follows its tracker's rule, read every round
**Chose:** each round the seeding sweep asks config for the rule of the tracker behind each placed download (`Plugins::seeding_rules`). A tracker gone from config is unmanaged. A `seed_rule` an older build stored on a job is ignored. Seed time counts from placing. Ratios come from the round's list, and a download missing from it is no longer Bowerbird's.
**Over:** copying the rule onto each job when it places; global `downloads` settings.
**Because:** a saved rule applies from the next round to every download of that tracker, old ones too, with no stored copy to edit. Counting from placing works with any client.
**Revisit if:** a client reports its own seeding time and sites count from completion.

### A complete download nothing was placed from follows its tracker's rule
**Chose:** BEHAVIORS.md 5.8 has the rule, and one function decides (`Engine::let_go`). Seed time counts from the let-go. One under `seed_time: 0s` goes at once. One that is unmanaged, or whose tracker is gone from config, stays.

One that stays is listed in the job's `seeding_out`, and the sweep treats it as a placed one. No path removes a download another hold still has. A hold is a job running with it, one placed from it and still seeding, or one seeding it out. The last hold to go removes it.
**Over:** removing every unplaced download at once; keeping incomplete ones too; a rule of its own for unplaced ones.
**Because:** trackers count a snatch when a download completes, so removing a full one early is a hit-and-run. An incomplete torrent cannot seed what it lacks. The same torrent from two trackers is one download in the client, so each hold keeps its own tracker's rule and no tracker sees a hit-and-run. The cost is disk: an unmanaged one stays until the client's own limits or a person remove it.
**Revisit if:** a site counts a partial download as a snatch.

### A job that fails seeds its download out, and keeps it while its files may still be placed
**Chose:** a job may fail with nothing placed, and not for the release's sake. It then puts its download in `seeding_out` without asking the client, so the download counts as complete. An unfinished one is included: under Managed it keeps downloading until its seed time removes it. A download whose files were not placed (`SeedingOut::unplaced`) stays while a part of the job is wanted and no later job placed it, even under `0s` (`job::Seeding::placeable`). Seed time counts from the job's end.
**Over:** a `needs_help` state that waited for a person; removing at once, as for an incomplete download.
**Because:** there is nothing for a person to answer. The client may be what failed, so it cannot be asked, and removing a complete download early is a hit-and-run. The next search takes the same release again, and would otherwise download it a second time.
**Revisit if:** downloads that never place pile up in the client.

### A removal the client does not answer stays a hold
**Chose:** when the client does not answer the removal of a refused or replaced download, the job records a `seeding_out` entry marked `removal_unanswered`. The sweep removes it in the first round the client answers, whatever the tracker's rule. Like any hold, it removes nothing another hold still has. A person's cancel waits and tries the whole step again.
**Over:** waiting and trying the whole refusal or replacement again, as a cancel does.
**Because:** only the removal needs the client. The refusal and the next release do not. The hold is stored, so a restart keeps it.
**Revisit if:** a refusal ever needs the removal done before the job moves on.

### One query for who holds a download; removal and placed-as read it apart
**Chose:** one query, `job::download_holders`. Removal reads `in_client`, and placed-as reads `placed_as`.
**Over:** two queries, one per caller.
**Because:** the two ask different things. Removal asks whether a copy in the client is still needed. Placed-as asks which title the files went to. A torrent client answers a later add of the same torrent with the same id, so that must outlive the copy. A seeding-out entry placed nothing. One query keeps the set of holds in one place.

## Cross-seeding

### Bowerbird reads the files before the client sees the torrent
**Chose:** a release of another tracker with the same name is looked at once the job's files are placed (`cross_seed.rs`). Its torrent file must list the same names and sizes, and every piece must be in the files, which Bowerbird reads itself. Only then does the client get it: stopped, checked by the client, and started at 100%. [Partial](#partial-cross-seeding) differs.
**Over:** the client's check alone.
**Because:** some clients rename a file that a check finds short of a piece, `film.mkv` to `film.mkv.part`. The first torrent then has no file. Seen in qBittorrent and Transmission: their fixture READMEs say when. Deluge and rTorrent rename nothing. A library file is mostly a hard link to the same bytes, so a client that downloaded into it would damage the library. The cost is that the files are read twice.
**Revisit if:** each client can check without a rename.

### A torrent file that can be read in two ways is refused
**Chose:** `unambiguous_torrent_files` takes no torrent with a slash in a path part, a `path.utf-8` that differs from `path`, a file marked as padding or a link, or a v2 tree that differs from the v1 list.
**Over:** the client's check alone.
**Because:** the client then looks for a file Bowerbird did not compare, finds it missing, and renames the good ones. Seen in qBittorrent and Transmission.

### A check that ends short is made once more
**Chose:** the client checks a second time (`DownloadClient::check_again`) before the cross-seed is removed. One that ends in an error is removed without it.
**Over:** removing it at once.
**Because:** Bowerbird has read every byte, so a short check mostly says that the client was restarted in it. qBittorrent then stays stopped at 99%, with the files renamed when it marks incomplete ones. A second check gives them their names back. After an error, qBittorrent can say `checkingDL` until it is restarted.
**Revisit if:** a client goes on with a check after a restart.

### Releases come from what was already found
**Chose:** the candidates are the kept answers of the title's last search, and what the feeds showed in the last 14 days and bring while the download seeds (table `feed_release`, only for trackers that are cross-seeded to). Those of the search go onto the job when its release is chosen, since its links are dropped after 12 hours and a download can take longer. They stay until tried. A link the tracker refuses is not asked for again, and says nothing of its other links.
**Over:** a search of each tracker once a download completes.
**Because:** the search that found the release asked every tracker. A second one would double the calls for the same answer.
**Revisit if:** many releases reach the second tracker without its feed.

### One that fails waits alone
**Chose:** when the tracker does not answer, or the client answers and does not add the torrent, that one is tried again after 10 minutes, then after twice as long each time, up to a day. The torrent file is kept in memory, so a client's refusal costs the tracker no call.
**Over:** the client's hold on adds (`Engine::client_added`), which stops new downloads for 10 minutes.
**Because:** a cross-seed is an extra. Its failure says nothing of the next film. A tracker that does not answer holds a round for up to `http.request_timeout`, so it is asked for one link a round. Its others wait 10 minutes, then go first, and their own waits do not grow.
**Revisit if:** a client refuses every add over files.

### The extra download is one its job seeds out
**Chose:** a `seeding_out` entry marked `cross_seed`. While `checking`, no rule removes it.
**Over:** a job of its own.
**Because:** its tracker's rule, the Downloads page and the holds already read `seeding_out`. It places nothing, so there is no job to run.
**Revisit if:** one is ever added for a file with no job.

### Files go with the last download that has them
**Chose:** the check every removal makes (`DownloadClient::shares_files`): any other torrent in the client that uses a file keeps them all, a cross-seed or another program's.
**Over:** reading it from the stored jobs.
**Because:** only the client knows every torrent it has, and a wrong delete cannot be undone.

### Partial cross-seeding

With `match` on Partial, a release with the same video and other small files is taken too.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../diagrams/edge-piece-dark.svg">
  <img src="../diagrams/edge-piece-light.svg" alt="A torrent is an nfo that is not held, then a video that is, cut into pieces of one size. The first piece lies in the nfo and is downloaded. The second holds the end of the nfo and the start of the video: it is the edge piece, and it is downloaded and written into both. The other pieces lie in the video alone, and are proved before anything is added.">
</picture>

The steps and limits are in BEHAVIORS.md 5.51. An **edge piece** cannot be proved before the download, since a torrent is checked by the piece. The client writes all of it, the held file's part too, which changes that file's modified time. A small archive part can lie in edge pieces alone.

### Partial links the held files and accepts the write of an edge piece
**Chose:** hard links in a folder of the torrent's own. Every piece but the edge ones is proved first.
**Over:** pointing the client at the held files, and a copy or a clone of them.
**Because:** a client renames, cuts and deletes what it was given, so it gets names of its own. A copy takes the space again, and few disks can clone. The rest of the video is proved by then, so an edge piece writes the bytes that are there already, unless that very part differs.
**Revisit if:** a held file is ever found changed by one.

### Partial has a limit on the size of a piece
**Chose:** a torrent with pieces over `security.max_partial_piece_size` is refused (`partial::past_limit`). 17MB is the default: pieces are powers of 2, so it takes 16 MiB and not 32 MiB. Strict has no such limit, since it proves every piece.
**Over:** `security.max_partial_download` alone, which limits what is downloaded and not what stays unproved.
**Because:** an edge piece is not proved, and it can lie almost whole in a held video. With larger pieces too much of the video stays unproved.
**Cost:** a release with larger pieces is cross-seeded only when all its files are the same.

### Partial's limits are global and stand in Security
**Chose:** `security.max_partial_download` and `security.max_partial_piece_size` hold for every tracker. The page disables both while no tracker cross-seeds with `match` on Partial.
**Over:** a limit on each tracker, beside its `match`.
**Because:** they are limits for safety, and those stand together. What a held video risks does not depend on the tracker.

### Transmission's incomplete folder rules Partial out
**Chose:** nothing is added while it is on (`DownloadClient::refuses_partial`), and the job says to turn it off.
**Over:** adding it, then moving the torrent to its own folder, which takes it out of the incomplete folder.
**Because:** the folder is one setting for every torrent, and a restart of Transmission puts the torrent back under it. Its files are then in two folders, and Transmission does not say which are where, so a failed try cannot be cleaned up.
**Revisit if:** Transmission gets a setting for each torrent.

### rTorrent's move of finished downloads rules Partial out
**Chose:** as above, while a command on `event.download.finished`, or a method it calls, sets the torrent's folder or runs `mv`. Bowerbird reads them with `method.get`.
**Over:** keeping one torrent from being moved; adding it all the same.
**Because:** the event runs for every torrent and asks nothing of one. The move goes to one folder for all, where the first download of that name often is. `mv` then fails, rTorrent looks in the first download's folder all the same, and the torrent never gets whole. A check does not fire the event, so Strict is not affected.
**Cost:** a move inside a script is not seen. That torrent is removed as the next section says.
**Revisit if:** rTorrent can leave a torrent out of an event.

### A release the client's settings refuse stays a candidate
**Chose:** it is marked `client_refused`. Each round asks the client again, and looks at the release once nothing refuses it.
**Over:** forgetting it, as any other refused one.
**Because:** the cause is one setting, which the job tells a person to change. The tracker is not asked meanwhile, so it costs none of its daily limit.

### A cross-seed the client moved goes from where it is
**Chose:** with every file outside its own folder, `Engine::leaving` looks at the disk. The own folder empty and no file a held one: the client deletes them where they are. Files still in the own folder: the move failed, so that folder goes, and at the paths the client names only empty files that it began.
**Over:** leaving them, as for any file outside the own folder.
**Because:** a moved one would keep its small files, and the video's space by its link, for good. The held files are on the record from before the folder was made, so they are known by their paths.

### A small file that is held is downloaded all the same
**Chose:** only videos and archive parts are linked.
**Over:** linking each file of the same size.
**Because:** an nfo often lies in edge pieces alone, so nothing proves that it is the same one. A download of a few kilobytes costs less than writing over the first one.
**Revisit if:** trackers count so small a download.

### The own folder is on record before it is made
**Chose:** the job keeps it in `seed_folders`. One sweep each round, `Engine::clear_seed_folders`, is all that deletes one, once no job has its torrent in the client.
**Over:** deleting it wherever a try fails.
**Because:** a restart at any step then leaves nothing behind, and one place holds every check of what is deleted ([file-safety.md](file-safety.md)).
