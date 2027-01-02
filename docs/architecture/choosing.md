# Choosing among releases

This doc gives worked examples of the rule that decides which release Bowerbird takes and when it replaces a held file, and the reason for each number. Read it before you change `decide`, the score, `wait_for_better`, Choose, or how a season and episode number is read. Without it, a small change to one part brings back a fault already fixed here: two downloads where one was enough, or a file replaced for no gain.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../diagrams/choosing-dark.svg">
  <img src="../diagrams/choosing-light.svg" alt="A release passes the rules, must meet a level, and must be better than the held file. A search then chooses at once; a feed collects until wait_for_better has passed. The highest score is taken. A release that fails a check is not taken, and the held file stays.">
</picture>

A profile is a short list of levels, best first. Each level is a resolution with a size range and a target size, in GB per hour of running time. Bowerbird takes only a release that meets a level. Every release that meets one gets a score, and the score alone ranks releases and decides replacements. The rules that run before the levels are in [rules.md](rules.md).

```yaml
4k:
  tolerance: 20%
  levels:                             # first is best
    - {resolution: 2160p, min: 10GB/h, max: 30GB/h, target: 20GB/h}
    - {resolution: 1080p, min: 2.5GB/h, max: 10GB/h, target: 5GB/h}
```

## The rule

The rule is in BEHAVIORS.md: levels in 2.2, replacing in 2.3, the check after a download in 2.6, when a file wants better in 2.9, the score and the ties in 4.3, when Bowerbird chooses in 4.6. A release to replace a held file is judged over that file's running time.

## Examples

Each row is a test in `crates/bowerbird-engine/tests/choosing.rs`, run through the feed and through a search. The level is `{resolution: 2160p, min: 10GB/h, max: 30GB/h, target: 20GB/h}`, the tolerance 20% (the default), the upgrade threshold 100, the film two hours long. So 20 to 60 GB meets the level, the target is 40 GB, and 32 to 48 GB is on target. For a three-hour film the same level means 30 to 90 GB, target 60.

| On offer when it chooses, or held | Taken | Why |
|---|---|---|
| 30 GB and 50 GB | 50 GB | 500 each; the larger wins |
| 32 GB and 50 GB | 32 GB | 600 over 500 |
| 120 GB only | nothing | over the max; keep waiting |
| 120 GB, then 26 GB a week later | 26 GB | the first that meets it |
| 42 GB held; 41 GB appears | nothing | 950 over 900, short of 100 more |
| 26 GB held; 39 GB appears | 39 GB | 950 over 300 |
| 22 GB held; 30 GB appears | 30 GB | 500 over 100 |
| 22 GB held; 23 GB appears | nothing | 150 over 100, short of 100 more |
| 1080p 10 GB held; 2160p 30 GB appears | 2160p 30 GB, once `wait_for_better` has passed | higher level |

The same level without a target takes 20 to 60 GB:

| On offer when it chooses, or held | Taken | Why |
|---|---|---|
| 26, 39, 55 and 61 GB | 55 GB | all score 0; the largest in range; 61 is over the max |
| 26 GB held; 55 GB appears | nothing | both score 0 |

A level of 1080p, 1.8 to 10 GB/h, target 5 GB/h. 4 to 6 GB/h is on target.

| Held | Appears | Taken | Why |
|---|---|---|---|
| 5.3 GB/h | 5.0 GB/h | nothing | 1000 over 940, short of 100 more |
| 2.0 GB/h | 3.5 GB/h | 3.5 GB/h | 531 over 62 |
| 2.0 GB/h | 3.0 GB/h | 3.0 GB/h | 375 over 62 |
| 3.0 GB/h | 3.3 GB/h | nothing | 469 over 375, short of 100 more |
| 9.0 GB/h | 6.0 GB/h | 6.0 GB/h | 800 over 200 |
| 3.0 GB/h, no target | 8.0 GB/h | nothing | both score 0 |

Two levels may share a resolution. This one wants the disc copy and takes the web copy until then:

```yaml
    - {resolution: 2160p, min: 20GB/h, max: 45GB/h, target: 30GB/h}   # remux-sized
    - {resolution: 2160p, min: 6GB/h, max: 15GB/h, target: 9GB/h}     # web-sized, until the disc is out
```

## Why the rule is this shape

The timings and size spreads below were measured on 16 films and 10 seasons: 54 aired episodes, 509 releases. The sample has limits. Only some of the trackers asked answered, and the films came from one alone, whose uploads trail the scene by up to a day. No feed was sampled. Only releases still listed were counted, and publish time is the tracker's upload time.

### Sizes are per hour of running time
**Chose:** a level's sizes are GB per hour, never absolute.
**Over:** absolute sizes, where one target starves a long film and bloats a short one.
**Because:** one profile then serves a 40-minute episode and a three-hour film. Sizes spread less per hour in 4 of 5 classes: the coefficient of variation falls from 0.53 to 0.41 for 4K web and from 0.21 to 0.13 for 4K remux. 1080p web is the exception, 0.35 to 0.38. Per hour also separates 4K episodes of Apple TV (about 11) from those of Amazon (about 7).

### A feed waits an hour, counted from publish time
**Chose:** `scoring.wait_for_better`, `1h`, one number for films and episodes and for every profile.
**Over:** taking the first release; a clock that starts at the air time; waiting until the feed is quiet; a wait per profile or kind.
**Because:**
- Taking the first at once downloads twice when a better one follows minutes later. An hour cuts double downloads from 24 to 12 of 53 episodes. The other 12 are broadcast shows whose 4K comes 1 to 12 days later, which no wait fixes.
- An hour catches most of both kinds. The 1080p and 2160p web copies of a streaming episode land a median 4 minutes apart, 23 of 25 within an hour. For films, the copy worth keeping came at the same moment in 9 of 14 and within 6 hours in 13. One hour catches 4 of the 6 web doubles; 6 hours catches all (28 downloads fall to 22 for 15 films).
- Air time is no clock: the first release came from 14 days before it to 24 hours after.
- A slow trickle would keep "quiet" from ever coming, and a feed polled every 15 minutes makes it coarse.
- How long better copies take to appear is a fact of the trackers, not of a profile.

**Revisit if:** more data moves the default, or the disc release of a film needs its own wait.

### The score is a plain sum
**Chose:** whole points under named keys, added with no cap, each row shown.
**Over:** an ordered list of tie-breaks; hidden weighted factors.
**Because:** an ordered list lets one line outweigh every line below it, however small its gain. A sum weighs them on one scale. `level` is worth 5000, so a higher level wins on points. `on_target` is graded, so 35 GB and 45 GB around a 40 GB target score 750 each and the larger wins, while 36 GB scores 800 and beats both. A hidden "71.3 against 70.9" explains nothing; named rows do.

### A replacement must score the upgrade threshold more
**Chose:** one threshold per kind, 200 by default, inside a level, on target or off, HDR or not.
**Over:** any higher score; keeping every on-target file; an exception for HDR; an upgrade window inside a level.
**Because:** a 23 GB copy is no reason to replace a 22 GB one of the same level. Closeness to the target is already points, so a rule that keeps on-target files would count it twice. 200 is a fifth of what `on_target` gives. Modeled over two years of releases, it replaces a file about 0.4 times per title, and 1 title in 9 ends off target though a closer release came out. 500 replaces 0.15 times and leaves 1 in 5 there; 100 replaces 0.6 times and leaves 1 in 14. Replacing freely for 48 hours cost 21 more downloads (2 films, 19 episodes) for 18 GB more kept. The cost: an on-target file can be replaced by a copy that scores enough more.

### HDR is points, never required
**Chose:** `hdr`, 200 points, on a level with `prefer_hdr`.
**Over:** requiring HDR; ignoring it.
**Because:** HDR copies of one stream run about 15% larger than SDR. With size alone, an SDR copy on target replaces a held HDR file, and an SDR pack beats the HDR and Dolby Vision ones. Points let HDR outweigh a little size and not a lot.

### An upscale keeps its level and loses 1000 points
**Chose:** `upscaled`, −1000, held or offered.
**Over:** refusing it; judging it as its true resolution.
**Because:** a small SDR web copy then beats a large HDR upscale, and the upscale is still taken when there is nothing else.

## Details of choosing and replacing

| Rule | Why |
|---|---|
| Ties: a PROPER or REPACK, then seeders by magnitude, then the lower release id | a PROPER fixes a broken release, and a healthy torrent finishes. 51 seeders against 50 decides nothing. An unknown count ranks above zero: a site may leave seeders out, while zero is a dead torrent. The id gives the same pick whichever tracker answered first |
| Nothing collected is kept past the choice. At most 100 releases per part are kept, the best by `decide`'s rank | a choice needs few, and a feed that floods one title must not grow the store |
| A profile change while collecting judges the collected releases again and takes the best at once. It does not search. A feed's job not yet judged does the same | a change is an ask, and an ask ends the wait. It costs no tracker call. What the old profile turned down was never collected, so if nothing fits, the job fails and the part, missing again, is searched at once |

### Running times
**Chose:** the running time comes from the metadata source, a film's and each episode's. A season pack's is the sum of its episodes. When unknown, a film counts as 120 minutes and an episode as 45, and the reason says it was assumed. A release ruled out for its episodes is measured over the episodes it names, with nothing assumed.
**Because:** sizes are per hour, so a guess is needed. A typical length errs least, and saying so lets a person check. A release already ruled out needs no guess, and a guessed rate there reads as a measurement.

### A file is judged at what `verify` measured
**Chose:** the held file, and the one to replace it, count at what `verify` measured. A file that falls short of what its release claimed is refused.
**Over:** judging by the claim.
**Because:** a file that measures outside its claimed level would be replaced by the next release like it, and that one too, without end. The cost: a part can stay empty that a lower level would fill. A release that misstates its resolution is not trusted with the part.

### A level with no target wants nothing better
**Chose:** such a level has no on-target zone. A file there is not searched for again. A copy that comes replaces it by the score and the threshold alone.
**Because:** there is no target to get closer to, so size alone gives no reason to download again.

### Language and tracker count on both sides
**Chose:** a replacement counts the points of each side's language and tracker, as the first choice does.
- A file's language is its release's, else its own name's. A language off the list has no points.
- A placed file keeps its tracker (`MediaFile::indexer_id`). An adopted file has none until it is recognized, and until then the release's tracker adds nothing either.
- The points come from the config, not from the trackers Bowerbird can call, which leave out one that is off. A switch is no reason to download a file again.
- A done want is judged the same.

**Over:** judging a replacement by size alone.
**Because:** by size alone, an on-target dub replaced the original, and another tracker's copy replaced the liked one's: two downloads where the first choice was right. With one order for choosing and replacing, a replacement never loses the next choice.

## Choose

A person picks one release from the list instead of letting `decide` choose.

| Rule | Why |
|---|---|
| A pick starts its job at `fetch`, as if `decide` had chosen that release | no second way to choose: `fetch`, `verify` and `place` are the same code |
| `title_list_releases`'s answers stay in the engine's memory for 30 minutes, at most 32 lists. A pick in that time asks no tracker | a person reads a list and picks in minutes, and seeders move within the hour. A restart costs only one more search |
| A tracker whose search failed is asked again, and it alone, by any ask without `follow`. An open page sends `follow` when it asks again after a nudge | a failure is no answer, so opening Choose again tries it. Without `follow` an open page would search in a loop |
| Asked with `progress`, a list answers at once and its search goes on in a task of its own. It holds the releases of each tracker that answered, and a pick may take one. The last tracker is named in `asking` until the list is ready | a tracker waiting for its rate limit can take minutes, and it would hold back what the others have. So a late answer is sorted in among the rows, and moves those with a lower score down. A closed page wastes no search |
| Lock does not count in a list or a pick (`subject.title.locked`), and does in Compare's | Lock stops Bowerbird's own upgrades, and here a person asks |
| `PartRecord::picked` marks the file. No feed or judge replaces it until Search, another pick or a profile change | the person overruled Bowerbird once; it must not overrule them back |
| Keep this on one of two files sets the same mark (`job::pick_file`) and takes the file's parts from every running job | it is the same choice, made on a file. Refusing only the release given up needs a stored refusal, and any third release would still undo the choice |
| `start_picked` marks only the parts with no file. A held part is marked when the pick's file is placed | a failed pick keeps the held file, and its mark must stay as it was |
| A pick widens the title's one want to the parts it takes, or makes one. The title's profile and Locked stay. A title with no profile is judged under the caller's new want profile | the want shows the pick's progress. Giving the title a profile would start upgrades the person turned off |
| The held mark comes from `MediaFile::release_name`, written when a job places the file | it survives a restart. An adopted file has none, so its row reads unknown |

### What a pick overrules

BEHAVIORS.md 4.8 has both lists. A pick never overrules what would lose or misfile a part, nor `reject_disc`: placement would refuse it. A blocked release can be picked, since it has no fault.

A refusal stores its cause, and `RefusalCause::overruled_by_pick` says which causes a pick goes past: those whose check it skips, and those that are no fault. For any other cause the pick would download the same file and be refused again.

Decide reads no refusal of a release that `title_match` or `reject_extras` turns down, so `not_pickable` does (`unread_refusal`). After download, `names_another` skips what the person overruled in the release's name (`Overruled`), or the video would be refused for the same reason. Another episode's number is still refused.

A list keeps the season and episode it was opened for, not the parts: one opened before the show was added has no stored parts, and a pick from it is judged like any other.

### A pick that finds nothing

| Rule | Why |
|---|---|
| With nothing to pick, Choose acts as Best: nothing asked for is out, or no tracker lists a release a pick may take | no want waits on a person. Nothing was turned down, so Bowerbird choosing later overrules nobody |
| `title_create` with a `release_name` no tracker lists is refused while others a pick may take are listed | a wrong name is a mistake the caller can fix now. Falling back would take a release the caller never named |
| `title_create` and `title_set_pick` refuse a `release_name` for a season or episode the title lacks, or for a season announced with no episodes. A name is read as `decide` reads it: season pack, air date, episode or absolute number | the source lists episodes before they air, so no part means a mistake. For an announced season, the caller adds on Best |

## Cancel a download

A cancel blocks its release ([why](downloads.md#a-canceled-download-blocks-its-release)), and so does a pick over a running download.

| Rule | Why |
|---|---|
| The block is a refusal with `blocked_by` set and the cause `canceled` | Decide, `title_list_refusals`, `title_clear_refusals` and Compare already handle refusals. A second table would have to be taught to each |
| `title_cancel_download` only stores the ask on the job (`JobRecord::cancel`). The worker removes the download at its next round | the worker owns a running job. Canceling from the operation would race its round. A stored ask survives a restart |
| The ask names its download. The job ignores it once it holds another | a refusal in between moves the job on, and the ask must not cancel the next download |
| The download is removed with its files at once and not seeded out. A complete one is refused ([why](downloads.md#nothing-cancels-a-complete-download-on-its-way-into-the-library)) | the person asked for it gone. The confirm names the tracker and what came down, so they see the cost first |
| Picking a blocked release by hand leaves the block. `title_clear_refusals` lifts it | the block is for Bowerbird's own choice |
| A canceled pick is no longer picked: its job and its parts with no file drop `picked`. A held file keeps its own mark | the person turned that release down, so Best takes over. They did not turn down an earlier pick of the held file |

## Readings

A show can have several episode orders. A **reading** is one order's episode for the season and number in a name. The aired order numbers the parts. The others come from the title's `orders`, joined by episode id.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../diagrams/choosing-readings-dark.svg">
  <img src="../diagrams/choosing-readings-light.svg" alt="How a number such as S01E05 is read. With no other order that differs, or no evidence against it, the aired episode is taken. Evidence can point to another order's episode. When the aired order lacks the number, one agreed regular episode is taken. Anything else is unsure, and a number that no order ties to a part names no part.">
</picture>

| Rule | Why |
|---|---|
| The aired reading stands unless evidence rules it out | nearly every release follows the aired order where orders disagree. Holding every such number would hold many right takes for each wrong one it stops |
| Evidence is the publish time against air dates, and an episode name after the number. A source word such as BluRay is not | disc rips followed the aired order wherever orders differed |
| Too early: published more than a day before the aired episode aired. The day is slack for an air date with no hour or zone | a release cannot be an episode that had not aired. The cost: a copy out two days early, of a show whose orders differ, is read as another episode or held |
| Fresh: published within 3 days after exactly one other reading aired, when the aired episode aired more than 30 days before | web copies come out within days. The 30 days keep a late copy of last week's episode on its aired number |
| Lone: a number the aired order lacks is the one part the other orders agree on. Never a special | specials are where orders and releases disagree most; a special needs time or a name |
| Unsure is a release's outcome, `RuledOut::Unsure`, with a reason that names the readings. It is not a warning | it is no fault, and a pick from one episode's list settles it for that episode |
| Place reads the file's numbers by the reading that names the job's part, or the evidence's when several do | the file carries the release's numbers; the job holds the part its reading chose, a pick's too |
| A fill from a source with no orders keeps the last ones. A rematch clears them | TMDB, or a local fill, says nothing of orders, and wrong placements would come back unseen |
| An order none of whose episodes is a part counts for nothing | after a fill from a source without episode ids, every episode of it would be an orphan |
| `absolute` gives no reading | names write absolute numbers bare; the anime path reads them |

A show with no orders costs nothing: no index is built. A show with orders costs one index per judging and one lookup per number, with no tracker call. The orders come with the reads `decide` and `place` already make.

**Known gap, on purpose:** when releases follow a numbering no source has, the aired reading is taken. Holding an ordinary late single to catch this needs counts first. An old pack that fits inside the aired season, and is whole under no other order, is taken by its aired numbers.

### Search by another order's numbers

| Rule | Why |
|---|---|
| The aired query comes first. Another order's numbers are asked only while nothing found holds the parts, as `decide` judges | most releases follow the aired numbers, so there is usually no extra call |
| One order at a time, in the stored order. A query equal to an earlier one is not repeated | a show whose disc order keeps a season whole asks that season once |
| A season group is asked by each season the order spreads it over | the group stays one aired season, as `search_groups` makes it, so a season stays one search |
| Unsure on the title page comes from the part's last search: every release that held it was unsure | the page shows why a part stays Missing without opening the job |
| A release list asks as a job's search does, through `gather`. A title not added yet passes the orders its source gave | one rule for the list and the job |
| An episode's list asks by episode tags. A tracker that answers with no release is asked for the season too | its season pack is then listed |

### A pack's file list

The rule is in `Orders::read_pack` and BEHAVIORS.md 4.15 and 4.20. Fetch and `place` both read it, so the file list and the placed files never disagree.

| Rule | Why |
|---|---|
| A torrent file's list is read at `fetch`, before the add. A magnet's is read when the download completes, from the list `watch` already reads | no extra tracker or client call. A magnet's list comes from peers after the add, and reading it sooner costs a client call per poll. The cost: an unsure pack behind a magnet downloads whole before it is refused |
| A list read at `fetch` is not read again at completion. The job keeps the download whose list it read (`listed`) | the reading depends on the date and the show's status. A pack taken while its season aired could read Unsure once downloaded |
| A number counts against the aired reading only when another order has it | a bonus or misnumbered file would otherwise hold a pack of a show whose orders agree |
| A whole season of another order is unsure only when its aired season is closed and every episode in it aired | a source lists a running season's later episodes late. By air dates alone, the newest season's half packs would be held |
| Under another order, the job takes the episodes the files hold that are missing or searched for, and lets its own go back to missing. Held, downloading and skipped episodes are left out | Fetch cannot judge an upgrade as `decide` does. Another job searching gives its parts up, as it does to a pack `decide` takes |
| An unsure pack is a refusal with `unsure` set, for the job's parts. Decide reads it as unsure, and a pick may take it | Decide reads no file list. Without the mark it would fetch the same torrent file every round |
| A pick settles an unsure pack as the one reading that holds every picked episode, else the one that holds any | the list shows a pack under its aired reading's episodes, which another reading may hold only in part |

### A pack under another order's season

| Rule | Why |
|---|---|
| Decide judges a pack by its aired season first. Only when that holds none of the job's parts does it take those another order's season of that number holds | a show whose releases follow the aired order is judged as before |
| Fetch knows such a pack from its name and the job's parts: no aired season of the name is the job's. Nothing is stored | the two say it at `fetch`, at completion and at `place` alike |
| A list read as the aired season refuses it, and so does one whose files name no episode. It is never placed on the name's numbers | the name's numbers are not the job's parts; only the files say which these are |
| A pick by name with no list reads a pack by the same rule (`decide::pack_parts`). The parts the want covers stand in for the job's | a pick has no job yet. A season the want leaves out is not unskipped on the name's number alone |
| A pick from a list reads a pack for the parts the list is for, and the list's row judges it for the same parts (`decide::held`) | read against every missing part, a row could refuse what its pick takes, or pick an aired season the person never looked at |

| Cost | |
|---|---|
| A disc season that spans aired seasons | every aired pack of its number is let through for the later seasons' jobs: one torrent file each, once |
| A pick by name of a pack that is its skipped aired season, while another order's season of that number is covered | refused at `fetch`, after one torrent file. A pick from that aired season's list takes it |
