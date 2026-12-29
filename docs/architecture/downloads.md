# Downloads

This doc exists so that a Download is never thrown away for the wrong reason. Read it before you change how a running Download is watched, when a Release is refused, what a cancel does, or when anything is removed from the download client. Without it, the likely mistakes are a hit-and-run on a private Tracker, good Releases refused for a full disk, and a Download removed while something else still needs it.

How a Release is chosen is in [engine.md](engine.md) and [choosing.md](choosing.md). What only one client does is in [qbittorrent.md](qbittorrent.md), [transmission.md](transmission.md), [deluge.md](deluge.md) and [rtorrent.md](rtorrent.md).

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../diagrams/downloads-dark.svg">
  <img src="../diagrams/downloads-light.svg" alt="A Release is added to the client. If the client is down or at fault, the Job waits and refuses nothing. A stuck Download is removed and its Release refused. One ruled out by its Profile is removed only once another Release fits, and its Release is not refused. A canceled one is removed and its Release is not refused. A complete one cannot be canceled. It is placed, or its Release is refused and the next one tried. Either way it then seeds until its Tracker's rule removes it.">
</picture>

Three questions settle most cases:

1. **Whose fault is it?** Only a fault of the Release refuses it. A fault of the client, the disk or a path does not.
2. **Is the Download complete?** An incomplete one can be removed at once. A complete one follows its Tracker's seeding rule, whether or not it was placed.
3. **Does anything else hold it?** The client keeps one Download per info hash, so several Jobs may share it. The last one to let go removes it.

## What every client does alike

### One client at a time, each a settings section
**Chose:** `downloads.client` names the program, and new Downloads go to it alone. Every other part of Bowerbird sees a `DownloadClient` and never asks which.
**Over:** a Config kind for Download clients.
**Because:** a Config kind would need the engine to pick among several. With a section each, the other client's address and Secret are still there when a person goes back.
**Revisit if:** two clients at once are wanted.

### A mark says which Downloads are Bowerbird's
**Chose:** each carries Bowerbird's category, label or `d.custom1`. A list keeps only those, and a remove is refused for one without it. An add that finds the torrent there claims it only with the mark, else the Release is refused.
**Over:** the download folder as the mark; claiming any torrent with that hash.
**Because:** a folder can hold another program's torrents, and a remove with files would delete them.

### Only a fault of the torrent refuses the Release
**Chose:** a torrent the client cannot read, or takes none that large, refuses it. Any other failed add makes the Job wait. Later, only the client's own file error, such as a full disk, reads `error`, and the Job waits. A Tracker's words change no state. They show once the Download is Stuck (`DownloadClient::why_stuck`), asked once a poll for each Stuck one.
**Over:** reading the Trackers of every Download; asking from `download_list` or the Live read.
**Because:** another Release would meet the same disk, and a download may go on from other peers after a Tracker failed. Asked in the poll, it is one call per Stuck Download, however many pages are open. A Tracker's URL carries the passkey, so only its message is passed on.

### A Media path names its own download folder
**Chose:** a required `download_folder` on the Media path, as Bowerbird sees it. The path mappings turn it into the save path. A folder no mapping covers, or none, holds the Download back and refuses no Release. The Media path is chosen before the add as at placement, by [`media_path_choice::choose`](../../crates/bowerbird-library/src/media_path_choice.rs).
**Over:** the client's own default folder, which can change or lie inside the Library without a save here; a category or a save path per Kind.
**Because:** files share space only within one filesystem, and each Media path can be on its own.
**Revisit if:** Titles often change Media path between the add and the placement: the file is then a full copy again.

### `client_unavailable` comes from the worker's own calls
**Chose:** a call of the worker that fails as unavailable raises it, and any answer closes it. One marked `error` is closed only by the round's `list`, which sees every Download, and not while a Job waits to try [a turned-down add](#a-job-fetches-nothing-while-the-client-is-down-or-turning-down-adds) again. A start never closes it, since nothing was asked yet. `download_list` writes nothing.
**Over:** a poll only for the Warning; raising it when the Downloads page reads.
**Because:** a Warning is raised by the state it describes, never by a read. The round lists even when nothing downloads, so a client that is down shows within one poll.

### The worker waits for the client at start
**Chose:** before its first round it lists the client until it answers, with 5, 10, 20 and 40 seconds between.
**Over:** letting the first round raise the Warning; holding the Warning back while rounds run, which needs a second state.
**Because:** when a host starts, the network or the client comes up a moment after Bowerbird, and the next round would close the Warning again. The cost: the first searches and asks may wait 75 seconds.
**Revisit if:** work that needs no client must start the moment Bowerbird does.

### A refused sign-in is `unavailable`, marked `refused`
**Chose:** `ErrorKind::Unavailable` with `client_state` `refused`, or `off` when its Secret is not set. Pages read the state, never the message.
**Over:** `unauthenticated` or `forbidden`.
**Because:** `unavailable` keeps a Job waiting; other kinds fail its Step. `unauthenticated` would also tell a browser that its own Session ended.

### The Downloads page reads the category in one call, through the engine
**Chose:** `download_list` makes one `list` call and joins it to the running and seeding Jobs by Client download id. A failed call shows as the client's `down` state.
**Over:** a call per held Download; the page joining the list to `job_list`.
**Because:** only the engine knows which Job and Title hold a Download. `ClientDownload` names its fields, so the client's own record, with its tracker URL and paths, never reaches a page.

## Adding

### A Job fetches nothing while the client is down or turning down adds
**Chose:** a Job with a Release it has not added fetches no torrent file in two cases:

- while `client_unavailable` is open for any state but `error`
- for ten minutes after the client turned down an add; then the Job tries once

The Warning for turned-down adds stays open through those tries. It closes when an add gets another answer, or when no Job waits to add. The turned-down add is kept in memory only, so after a restart the first waiting Job tries at once.
**Over:** fetching every round; waiting on any open `client_unavailable`; keeping the fetched file between rounds; closing the Warning after ten minutes; storing the turned-down add.
**Because:** each fetch is a call to the Tracker for a file the client cannot take yet. Only an add tells whether adds work again. `error` means one torrent the client stopped, and that must not hold back every other Job. A Warning that closes between tries makes one fault look like many.
**Revisit if:** a client turns down adds one torrent at a time, so that one must not hold back every Job.

### A Download in progress is removed from the client left for another
**Chose:** the Job removes its Download from the client it was added to, with its files, before it fetches the Release again (`Engine::leave_client`). It reaches that client by the kind and address stored on the Job and the sign-in in its settings. A finished Download stays. So does one the client does not answer for, one outside Bowerbird's category, and one whose files Bowerbird may not delete. When another torrent there uses its files, or the client does not say, only the Download goes and the files stay. The Release is fetched again 250 ms after the files are gone from the disk, or after 5 seconds: a client in a container on a Mac sees a deleted folder a moment longer, and Deluge then ends in error.
**Over:** leaving every Download there; removing them inside the save.
**Because:** both clients save to the same folder, and two programs writing one file spoil it. A Job's step survives a restart and also covers a save by an agent. Deluge answers a removal up to 22 ms before it deletes the files. Given the Release by then, rTorrent counted on the old file and ended in error.

### A Download no Job holds is added anew
**Chose:** before an add, a Download of the same torrent in Bowerbird's category that no Job holds is removed with its files kept, then added again (`Engine::clear_given_up`).
**Over:** taking it over as it stands.
**Because:** the client calls it finished from what it once wrote. Another client can have written over those files since. A fresh add makes the client check them, and keeps what is good.

## Progress

### One request per round for every running Download
**Chose:** a round asks the client once (`DownloadClient::downloads`) for every Download its Jobs watch in Fetch. A Job that adds its Download during the round asks for that one alone. Files (`DownloadClient::files`) are read only once a Download completes, and in Process.
**Over:** a status call per Download, with its files, every round.
**Because:** each request waits on the per-host gap, so two per Download made a round of 50 Downloads take 50 s.

A Download missing from the answer is gone. The exception is one just added that the client has never listed, which gets 60 seconds. An error in the answer applies to every Job it covers.
**Revisit if:** a client cannot read many Downloads in one call.

### Open pages read running Downloads every 2 s, apart from the round
**Chose:** while a Live stream is open, a task of its own reads every Download in Fetch with one `downloads` call every 2 s, and sends one `downloads` Nudge for all of them. It logs no Event and stores a read only when its state is new (next entry). The round keeps the stall clock and makes every move. The task gets its ids from memory the round fills. It waits on the stream count and that map, and polls neither.
**Over:** a shorter round; a Nudge per Download.
**Because:** a page wants figures as fresh as the client has them, about every 1.5 s, but only while someone watches. A shorter round would write the Parts and run every Job each time. A stream queues 32 messages and drops Nudges past that, so 50 Nudges for 50 Downloads would lose most.
**Revisit if:** another client charges per request, or an open stream stops meaning that someone is watching. A hidden tab holds one open too.

### Every read of the client stores a new state
**Chose:** the Live read and `download_list` store a running Download's state on its Parts when it differs from the stored one (`keep_states`). A Stuck mark is kept only while the client says it downloads. The Live read stores through one task that takes only the newest read, so a slow store never slows the reads, and writes stay in order.
**Over:** `download_list` serving the stored state; the Want reading the client.
**Because:** the Want's state comes from the store, while pages and `download_list` show what the client says. Without this, one Download read Downloading in one place and Queued in another for up to a round. A state changes seldom, so the writes are few.
**Revisit if:** a state change must reach a Want with no page open and no `download_list` read before the next round.

### Download progress lives on the Part rows, written when it changed
**Chose:** while a Job waits in Fetch, a poll whose figures differ from the stored ones writes them to each of its Parts (`part.download`). Those Parts are `downloading`, or `available` under an upgrade. Any other state set on the Part clears them. The client's `queued` stays in the progress and is no Part state. `reported_at` is when the client first gave the stored figures.
**Over:** the engine's memory; a `job` column; a `queued` Part state.
**Because:** the Library card is read by the store's `want::titles`, which can reach neither the engine's memory nor the `job` table. A held film's card must read "Downloading 42%" while its upgrade downloads. The cost is one UPDATE per poll for each Download that moved. A `queued` Part state would need every reader of Part states to treat it as `downloading`.

### Choosing and Queued come from the Job at read, not from the Part state
**Chose:** `PartActivity` reads a Part's running Job at every read. A Job choosing reads `choosing`. A Job with a Release the client does not have yet, or a Download in the client's queue, reads `queued`. Want progress counts by it, and `title_read` serves it on each Part, so a Part's word and its Want's count agree. The stored Part stays `searching` until the client has the Release.
**Over:** setting the Part `downloading` when Decide takes a Release.
**Because:** other readers use `searching` to ask whether a Part still waits on a search, like the `still_wanted` Warning. Moving it earlier changes them for one round. The cost: a Job waiting in Fetch on a read-only Media path reads `queued`, not `read_only`.
**Revisit if:** the read-only case shows up, or the Part needs the word stored.

### One list of the category every round
**Chose:** each round ends with one `list` of the client's category, after the Jobs moved. `/metrics` reads the client's answer, speeds, bytes and complete Downloads from it ([metrics.md](../metrics.md)). The seeding sweep reads its ratios from it.
**Over:** metrics from the running Downloads alone; a list of the sweep's own every 10 minutes.
**Because:** seeding Downloads are most of the upload and are not in the running read. A round with nothing running asks the client nothing else, so nothing would say it is down. One request to a local client every 30 s is cheap. Read after the Jobs, the list holds a Download added and placed in the same round.

## Stuck or ruled out

### Stall clocks live in memory, their start in the stored progress
**Chose:** the worker keeps each running Download's last progress, and when it last moved, in memory. The clock runs only while the client says `downloading`. After 10 minutes without a byte, its kind and start go into the stored `DownloadProgress.stuck`. The day it is measured over, and since when it gains too little, go into `DownloadProgress.slow`. A restart resumes both clocks from there.
**Over:** a column per Download; starting the clock again at each start.
**Because:** a limit counted in days would never be reached on a server restarted weekly. A Download queued or paused in the client waits on the client, not on its peers. The 10 minutes keep the word off a Download that pauses between pieces.
**Revisit if:** a client reports `downloading` for a torrent it is not trying to fetch.

### A stuck Download is canceled by a Schedule
**Chose:** BEHAVIORS.md 5.2 has the rule. Each day is measured on its own, and the day not over yet by its pace so far. The `stuck_downloads` Schedule marks each stuck one in memory (`Engine::give_up_stuck`). At its next look the worker removes it and refuses its Release with `blocked_by: bowerbird`. Past the Tracker's `hit_and_run_threshold` it goes on and reads Stalled. There is no cap on refusals.
**Over:** keeping it until another Release is found; a limit for each kind of stuck; two checks in a row before a cancel; canceling at any poll of the worker.
**Because:** a week under the least is not a slow torrent but a dead one, and one rule for every Download is easy to say. A trickle of bytes would reset a clock that waits for no byte at all.
**Revisit if:** outages of the network, with the client up, cancel healthy Downloads.

### A Download the Profile rules out is searched for once
**Chose:** a Download that no longer fits its Profile is replaced by another fitting one, and its Release is not refused. A Profile change, or a saved edit to its Levels, marks the Job (`profile_check`). The worker's next look judges the Release, then looks at the Job's alternatives, then searches once. With nothing found the Download goes on and its Parts are flagged `search_again`, like one that must finish. A Feed's Release can still replace it. A season pack is replaced only by Releases that cover every Part it still owes. A save counts what its edit rules out with the same Decide, before the write.
**Over:** stopping it at once; a daily search of its own; judging at every poll or start; keying on the whole Profile.
**Because:** stopping it at once can leave the Part with nothing. The Release does not change, so judging at every poll repeats the same Decide. Judged again at a start, a season pack that a pick shrank to one episode reads as a pack for one episode, and is ruled out with no Profile change. The flag's daily run already searches for what a Download left short, so a second timer would do the same work. Only Levels decide what a Profile takes. Its other fields rank.
**Revisit if:** Profile fields other than Levels start ruling Releases out.

### A better Release replaces a running Download, unless its Tracker makes it finish
**Chose:** the worker judges the Releases offered to a Job since its choice (`JobRecord::newly_offered`) against the one downloading. A better one that holds every Part replaces it, with cause `bettered` and no Refusal. Past the Tracker's `hit_and_run_threshold`, a share of the whole torrent, nothing Bowerbird chose stops it. The Parts are flagged `search_again`, and the Schedule of that name searches for them once no Job holds them. The flag goes once every Tracker asked has answered, so one that was down costs a second search, not the upgrade.
**Over:** keeping every better Release until the running one is placed; keeping the found Release and fetching it afterwards.
**Because:** a Download just begun costs little to drop, and one a site counts as a hit and run costs the person's account. By the time the Download is done, a new search knows more than the Release kept.

## Refusals

### Refuse only what the Release is to blame for
**Chose:** what happens depends on the cause:

| Cause | Result |
|---|---|
| **The Release.** The client cannot read it, or holds it outside the category. It vanished. It came out under a quarter of its listed size. It held no video for a Part, or one named for another episode or show. A Processor or Verify refused the file. It was stuck. | The Release is refused and the next is tried. |
| **The Title or the disk.** A naming, Placer, Guard or Processor error. | The Job ends and nothing is refused. The Part is `missing` again, or keeps its file, and waits for a Feed or an ask. |
| **The client.** No answer, a refused login, an add it would not take though it read the file, or a Download it stopped on its own error: a full disk, a save path it cannot write, files gone. | The Job waits, the client's Warning says why, and work goes on once the client does. Nothing is refused. |
| **Another client is chosen, or it has another address.** The Download is still in the one before. | The Job removes it there if it is in progress, lets go of it and fetches the same Release again. Nothing is refused. With no client set, it waits for one. A plan of the save says what is removed, what stays and what is finished but not placed (`left_behind` of `settings_save`), and the page asks. |

A Release placed for only some Parts ends the Job, and the rest waits for a Feed or an ask.
**Over:** refusing on every failure after Fetch.
**Because:** another Release cannot fix a Title with no year or a full disk. Refusing on those would use up every Release before anyone looks.
**Revisit if:** a failure that refuses nothing often turns out to be the Release's fault.

### A Download's file Bowerbird cannot read is sorted where it is read
**Chose:** Unpack and Verify sort each read error with `Blame`:

- A file not where the client says, a permission denied or a disk error ends the Job and refuses nothing. The step names the path and says to check the path mapping, the mount and the permissions.
- A file cut short, or bytes that do not decode, refuses the Release.

Once the cause is gone, the next search takes the same Release. The client answers with the Download it still holds, and its files are placed.
**Over:** checking before Process that every listed file opens; trying again each round.
**Because:** one missing mapping would otherwise refuse every Release of every Want, each one a download. The client also lists files it never downloaded, like one unchecked in it, so checking every listed file would stop a Release over a file Bowerbird never reads.
**Revisit if:** a mapping misses only a later RAR volume. Unpack reports that as a missing volume, so the Release is refused.

### A refused Release sends the Job back to Search
**Chose:** a Refusal returns the Job to Search at once, for the Parts still worth a try. Decide skips Releases refused for any Part they hold. When nothing acceptable is left the Job ends `failed`, and the Feeds go on looking. A refused pick ends its Job instead, and the Profile chooses the next Release.
**Over:** keeping the ranked results on the Job and taking the next one.
**Because:** one path, Decide, picks Releases, so no second ranking can disagree with it. The cost is one more search per Refusal.
**Revisit if:** Trackers limit calls so hard that the extra search matters.

### Refusals are keyed by Release name
**Chose:** a Refusal names the Release as Trackers list it, plus the client's id (a torrent's info hash) when there was one. Decide compares names and ignores case.
**Over:** a Tracker's guid, or the info hash.
**Because:** `Release` carries no guid, and the info hash is often known only after Fetch. The same name on two Trackers is almost always the same upload, so it should be refused on both.
**Revisit if:** different uploads under one name are often refused together.

### A Job's refusal reads forgotten from the stored Refusals
**Chose:** each `refuse` step of a Job is a `JobRefusal`. It is `forgotten` when no Refusal of that Job names its Release any more. A forgotten one still counts as a try, but Activity's Refused table leaves it out.
**Over:** matching each refuse step to a later step that took the same Release again.
**Because:** the stored Refusal is what Decide skips, so it is what "refused" means. The cost: when a Job refuses a Release, has it forgotten, takes it again and refuses it again, both refusals read as kept.

## Cancels and picks

### A canceled Download blocks its Release
**Chose:** a download cancel removes the Download with its files, ends the Job and writes a Blocked Refusal. Its Parts go back to `missing`, or stay held. Decide reads a Blocked Refusal for every Part of the Title, so a season pack canceled while it brought one episode stays blocked for the others.
**Over:** blocking nothing, so a Feed brings the canceled Release back within minutes; a mark on each Part that held every search back until a person searched or picked.
**Because:** a cancel says "not this one". The Want still says whether to look for another. Canceling the Want, or a season of it, turns no Release down, so it blocks none.
**Revisit if:** people cancel to stop a Download for now, and miss the Release later.

### Nothing cancels a complete Download on its way into the Library
**Chose:** these could stop a Download: `title_cancel_download`, `title_cancel`, `title_update`, `title_set_profile`, `title_delete`, and a pick over it. Each makes its change, then asks `want::refuse_to_stop_moving` in the same transaction, and is refused with `want::MOVING`. `title_cancel_download` reads the client first, so the refusal starts at the last byte and not at the next round. The worker drops a cancel whose Download completed after it was asked.
**Over:** a list of what each operation may do while a Job is in Process or Place.
**Because:** the whole Download is already here, so stopping it only wastes it. Asking after the change uses the worker's own rule (`want::wants_none`), so an operation and the worker never disagree.
**Except:** no Media path takes the Title. The Download then moves nowhere until a person adds one, so it reads No place and can be canceled.

### A Job that ended on a cancel stays `failed` and reads Canceled
**Chose:** the Job stays `failed`. `job_list` serves `canceled` when its newest step is the refuse step of a person's cancel. That step names who canceled (`StepDetail::Canceled`).
**Over:** ending such a Job in state `canceled`.
**Because:** the state `canceled` means no search ran. Pacing skips such a Job when it reads when a Part was last searched, and the fold reads `failed`.
**Revisit if:** another reader needs to tell such a Job from a failed one.

### A pick over a running Download rides on its cancel record
**Chose:** a pick of another Release over what one running Download holds writes `DownloadCancel::pick` on that Job. The worker lets the Download go and blocks its Release. Then the same Job goes on at Fetch with the pick. A pick of part of what it holds takes those Parts from it, and it keeps downloading the rest.
**Over:** ending the old Job in the pick's transaction and starting a new one; a second kind of stored request.
**Because:** only the worker talks to the client about a Job's Download, and it already reads the cancel record each round. Ending the Job from the pick would race a transition the worker is working out. In the same Job, its Parts stay held, so no other Job takes them in between.
**Revisit if:** a pick should replace several running Downloads at once.

## Leaving the client

### A placed Download follows its Tracker's rule, read every round
**Chose:** each round the seeding sweep asks Config for the rule of the Tracker behind each placed Download (`Plugins::seeding_rules`). A Tracker gone from Config is Unmanaged. A `seed_rule` an older build stored on a Job is ignored. Seed time counts from placing. Ratios come from the round's list, and a Download missing from it is no longer Bowerbird's.
**Over:** copying the rule onto each Job when it places; global `downloads` settings.
**Because:** a saved rule applies from the next round to every Download of that Tracker, old ones too, with no stored copy to edit. Counting from placing works with any client.
**Revisit if:** a client reports its own seeding time and sites count from completion.

### A complete Download nothing was placed from follows its Tracker's rule
**Chose:** BEHAVIORS.md 5.8 has the rule, and one function decides (`Engine::let_go`). Seed time counts from the let-go. One under `seed_time: 0s` goes at once. One that is Unmanaged, or whose Tracker is gone from Config, stays.

One that stays is listed in the Job's `seeding_out`, and the sweep treats it as a placed one. No path removes a Download another hold still has. A hold is a Job running with it, one placed from it and still seeding, or one seeding it out. The last hold to go removes it.
**Over:** removing every unplaced Download at once; keeping incomplete ones too; a rule of its own for unplaced ones.
**Because:** Trackers count a snatch when a download completes, so removing a full one early is a hit-and-run. An incomplete torrent cannot seed what it lacks. The same torrent from two Trackers is one Download in the client, so each hold keeps its own Tracker's rule and no Tracker sees a hit-and-run. The cost is disk: an Unmanaged one stays until the client's own limits or a person remove it.
**Revisit if:** a site counts a partial download as a snatch.

### A Job that fails seeds its Download out, and keeps it while its files may still be placed
**Chose:** a Job may fail with nothing placed, and not for the Release's sake. It then puts its Download in `seeding_out` without asking the client, so the Download counts as complete. An unfinished one is included: under Managed it keeps downloading until its seed time removes it. A Download whose files were not placed (`SeedingOut::unplaced`) stays while a Part of the Job is wanted and no later Job placed it, even under `0s` (`job::Seeding::placeable`). Seed time counts from the Job's end.
**Over:** a `needs_help` state that waited for a person; removing at once, as for an incomplete Download.
**Because:** there is nothing for a person to answer. The client may be what failed, so it cannot be asked, and removing a complete Download early is a hit-and-run. The next search takes the same Release again, and would otherwise download it a second time.
**Revisit if:** Downloads that never place pile up in the client.

### A removal the client does not answer stays a hold
**Chose:** when the client does not answer the removal of a refused or replaced Download, the Job records a `seeding_out` entry marked `removal_unanswered`. The sweep removes it in the first round the client answers, whatever the Tracker's rule. Like any hold, it removes nothing another hold still has. A person's cancel waits and tries the whole step again.
**Over:** waiting and trying the whole refusal or replacement again, as a cancel does.
**Because:** only the removal needs the client. The Refusal and the next Release do not. The hold is stored, so a restart keeps it.
**Revisit if:** a refusal ever needs the removal done before the Job moves on.

### One query for who holds a Download; removal and placed-as read it apart
**Chose:** one query, `job::download_holders`. Removal reads `in_client`, and placed-as reads `placed_as`.
**Over:** two queries, one per caller.
**Because:** the two ask different things. Removal asks whether a copy in the client is still needed. Placed-as asks which Title the files went to. A torrent client answers a later add of the same torrent with the same id, so that must outlive the copy. A seeding-out entry placed nothing. One query keeps the set of holds in one place.

## Cross-seeding

### Bowerbird reads the files before the client sees the torrent
**Chose:** a Release of another Tracker with the same name is looked at once the Job's files are placed (`cross_seed.rs`). Its torrent file must list the same names and sizes, and every piece must be in the files, which Bowerbird reads itself. Only then does the client get it: stopped, checked by the client, and started at 100%. [Partial](#partial-cross-seeding) differs.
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
**Chose:** the candidates are the kept answers of the Title's last search, and what the Feeds showed in the last 14 days and bring while the Download seeds (table `feed_release`, only for Trackers that are cross-seeded to). Those of the search go onto the Job when its Release is chosen, since its links are dropped after 12 hours and a Download can take longer. They stay until tried. A link the Tracker refuses is not asked for again, and says nothing of its other links.
**Over:** a search of each Tracker once a Download completes.
**Because:** the search that found the Release asked every Tracker. A second one would double the calls for the same answer.
**Revisit if:** many Releases reach the second Tracker without its Feed.

### One that fails waits alone
**Chose:** when the Tracker does not answer, or the client answers and does not add the torrent, that one is tried again after 10 minutes, then after twice as long each time, up to a day. The torrent file is kept in memory, so a client's refusal costs the Tracker no call.
**Over:** the client's hold on adds (`Engine::client_added`), which stops new downloads for 10 minutes.
**Because:** a cross-seed is an extra. Its failure says nothing of the next film. A Tracker that does not answer holds a round for up to 30 seconds, so it is asked for one link a round. Its others wait 10 minutes, then go first, and their own waits do not grow.
**Revisit if:** a client refuses every add over files.

### The extra Download is one its Job seeds out
**Chose:** a `seeding_out` entry marked `cross_seed`. While `checking`, no rule removes it.
**Over:** a Job of its own.
**Because:** its Tracker's rule, the Downloads page and the holds already read `seeding_out`. It places nothing, so there is no Job to run.
**Revisit if:** one is ever added for a file with no Job.

### Files go with the last Download that has them
**Chose:** the check every removal makes (`DownloadClient::shares_files`): any other torrent in the client that uses a file keeps them all, a cross-seed or another program's.
**Over:** reading it from the stored Jobs.
**Because:** only the client knows every torrent it has, and a wrong delete cannot be undone.

### Partial cross-seeding

With `match` on Partial, a Release with the same video and other small files is taken too.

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

### Transmission's incomplete folder rules Partial out
**Chose:** nothing is added while it is on (`DownloadClient::refuses_partial`), and the Job says to turn it off.
**Over:** adding it, then moving the torrent to its own folder, which takes it out of the incomplete folder.
**Because:** the folder is one setting for every torrent, and a restart of Transmission puts the torrent back under it. Its files are then in two folders, and Transmission does not say which are where, so a failed try cannot be cleaned up.
**Revisit if:** Transmission gets a setting for each torrent.

### rTorrent's move of finished downloads rules Partial out
**Chose:** as above, while a command on `event.download.finished`, or a method it calls, sets the torrent's folder or runs `mv`. Bowerbird reads them with `method.get`.
**Over:** keeping one torrent from being moved; adding it all the same.
**Because:** the event runs for every torrent and asks nothing of one. The move goes to one folder for all, where the first Download of that name often is. `mv` then fails, rTorrent looks in the first Download's folder all the same, and the torrent never gets whole. A check does not fire the event, so Strict is not affected.
**Cost:** a move inside a script is not seen. That torrent is removed as the next section says.
**Revisit if:** rTorrent can leave a torrent out of an event.

### A Release the client's settings refuse stays a candidate
**Chose:** it is marked `client_refused`. Each round asks the client again, and looks at the Release once nothing refuses it.
**Over:** forgetting it, as any other refused one.
**Because:** the cause is one setting, which the Job tells a person to change. The Tracker is not asked meanwhile, so it costs none of its daily limit.

### A cross-seed the client moved goes from where it is
**Chose:** with every file outside its own folder, `Engine::leaving` looks at the disk. The own folder empty and no file a held one: the client deletes them where they are. Files still in the own folder: the move failed, so that folder goes, and at the paths the client names only empty files that it began.
**Over:** leaving them, as for any file outside the own folder.
**Because:** a moved one would keep its small files, and the video's space by its link, for good. The held files are on the record from before the folder was made, so they are known by their paths.

### A small file that is held is downloaded all the same
**Chose:** only videos and archive parts are linked.
**Over:** linking each file of the same size.
**Because:** an nfo often lies in edge pieces alone, so nothing proves that it is the same one. A download of a few kilobytes costs less than writing over the first one.
**Revisit if:** Trackers count so small a download.

### The own folder is on record before it is made
**Chose:** the Job keeps it in `seed_folders`. One sweep each round, `Engine::clear_seed_folders`, is all that deletes one, once no Job has its torrent in the client.
**Over:** deleting it wherever a try fails.
**Because:** a restart at any step then leaves nothing behind, and one place holds every check of what is deleted ([file-safety.md](file-safety.md)).
