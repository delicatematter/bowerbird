# Choosing among Releases

This doc holds the rule that decides which Release Bowerbird takes and when it replaces a held file, with worked examples and the reasons for each number. Read it before you change Decide, the score, `wait_for_better`, Pick Release, or how a season and episode number is read. Without it, a small change to one part brings back a fault already fixed here: two downloads where one was enough, or a file replaced for no gain.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../diagrams/choosing-dark.svg">
  <img src="../diagrams/choosing-light.svg" alt="A Release passes the Rules, must meet a Level, and must be better than the held file. A search then chooses at once; a Feed collects until wait_for_better has passed. The highest score is taken. A Release that fails a check is not taken, and the held file stays.">
</picture>

A Profile is a short list of Levels, best first. Each Level is a resolution with a size range and a target size, in GB per hour of running time. Bowerbird takes only a Release that meets a Level. Every Release that meets one gets a score, and the score alone ranks Releases and decides replacements. The Rules that run before the Levels are in [rules.md](rules.md).

```yaml
4k:
  tolerance: 20%
  levels:                             # first is best
    - {resolution: 2160p, min: 10GB/h, max: 30GB/h, target: 20GB/h}
    - {resolution: 1080p, min: 2.5GB/h, max: 10GB/h, target: 5GB/h}
```

## The rule

1. **Meets.** A Release meets a Level when it has that resolution, is lossless or compressed as the Level asks, and its size is between min and max. A Release that meets none is not taken, however long nothing else appears.
2. **On target.** A Release or file is on target when its size is within `tolerance` of `target`. This decides when a Want is done. It never decides if a file is replaced.
3. **Score.** A plain sum of the points in `scoring` (all rows: BEHAVIORS 4.3).
   - `level`: 5000 for each Level above the lowest.
   - `on_target`: 1000 at the target, falling in a straight line to 0 at the Level's min and max.
   - One row each for HDR, Dolby Vision, a TV recording, an upscale, the language's points on `engine.languages`, a whole season, and the Tracker's number for the Kind.
4. **Better.** A Release is better than the held file when it scores higher from a higher Level, or when it scores at least the Kind's upgrade threshold more (`scoring.films_upgrade_threshold`, `scoring.shows_upgrade_threshold`, 500 unless set). Nothing else counts: on target or off, target or none, HDR or not ([#2756](https://github.com/delicatematter/bowerbird/issues/2756)).
   - The held file is scored from what it measures. Its HDR comes from its headers once read, else from its name. It keeps the Tracker it came from.
   - `full_season` never counts in replacing.
   - A Feed judges every held file. A search looks only for files that want better.
5. **When.** A search takes the best it found at once. A better Release from a Feed waits: Bowerbird collects what else appears and chooses `scoring.wait_for_better` after that first Release was published.
6. **Which.** The highest score wins. At equal scores the larger wins, then a PROPER or REPACK, then the better seeded.
7. **After the download.** A file is measured over its own running time when its container gives one, and a placed one at the resolution Verify read. It is refused for a Part when it measures below the Level its Release claimed, or no better than the file it would replace. That Release is never taken again. A Release to replace a held file is judged over that file's running time.

## Examples

Each row is a test in `crates/bowerbird-engine/tests/choosing.rs`, run through the Feed and through a search. The Level is `{resolution: 2160p, min: 10GB/h, max: 30GB/h, target: 20GB/h}`, the tolerance 20% (the default), the upgrade threshold 100, the film two hours long. So 20 to 60 GB meets the Level, the target is 40 GB, and 32 to 48 GB is on target. For a three-hour film the same Level means 30 to 90 GB, target 60.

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
| 1080p 10 GB held; 2160p 30 GB appears | 2160p 30 GB, once `wait_for_better` has passed | higher Level |

The same Level without a target takes 20 to 60 GB:

| On offer when it chooses, or held | Taken | Why |
|---|---|---|
| 26, 39, 55 and 61 GB | 55 GB | all score 0; the largest in range; 61 is over the max |
| 26 GB held; 55 GB appears | nothing | both score 0 |

A Level of 1080p, 1.8 to 10 GB/h, target 5 GB/h ([#2106](https://github.com/delicatematter/bowerbird/issues/2106)). 4 to 6 GB/h is on target.

| Held | Appears | Taken | Why |
|---|---|---|---|
| 5.3 GB/h | 5.0 GB/h | nothing | 1000 over 940, short of 100 more |
| 2.0 GB/h | 3.5 GB/h | 3.5 GB/h | 531 over 62 |
| 2.0 GB/h | 3.0 GB/h | 3.0 GB/h | 375 over 62 |
| 3.0 GB/h | 3.3 GB/h | nothing | 469 over 375, short of 100 more |
| 9.0 GB/h | 6.0 GB/h | 6.0 GB/h | 800 over 200 |
| 3.0 GB/h, no target | 8.0 GB/h | nothing | both score 0 |

Two Levels may share a resolution. This one wants the disc copy and takes the web copy until then:

```yaml
    - {resolution: 2160p, min: 20GB/h, max: 45GB/h, target: 30GB/h}   # remux-sized
    - {resolution: 2160p, min: 6GB/h, max: 15GB/h, target: 9GB/h}     # web-sized, until the disc is out
```

## Fields

| Field | On | Meaning | When left out |
|---|---|---|---|
| `resolution` | Level | `2160p`, `1080p`, `720p`, `sd`, or `any` | required |
| `compression` | Level | `lossless` (a remux or a full disc, by its name) or `compressed` (all else) | both |
| `min`, `max` | Level | the sizes per hour that meet it | half and double of `target`; no limit when that is also left out |
| `target` | Level | the size to aim for | the largest in range wins |
| `prefer_hdr` | Level | HDR adds points; never required | off; on for the shipped 2160p Levels |
| `levels` | Profile | the Levels, first is best | |
| `tolerance` | Profile | how far from `target` still counts as on target | `20%` |
| `scoring.wait_for_better` | setting | how long to collect before choosing; `0s` takes the first Release that meets a Level | `1h` |

A size per hour is a Rate (`1.8GB/h`), a share a Percent, a length of time a Span ([settings.md](settings.md)). A season pack is measured over the running time of the episodes it holds. The pages show the per-hour numbers and what they come to for the Title in hand.

## Why the rule is this shape

The timings and size spreads below are [measured](https://github.com/delicatematter/bowerbird/issues/329#issuecomment-7652374615) on 16 films and 10 seasons: 54 aired episodes, 509 Releases. The sample has limits. Only some of the Trackers asked answered, and the films came from one alone, whose uploads trail the scene by up to a day. No Feed was sampled. Only Releases still listed were counted, and publish time is the Tracker's upload time.

### Sizes are per hour of running time
**Chose:** a Level's sizes are GB per hour, never absolute.
**Over:** absolute sizes, where one target starves a long film and bloats a short one.
**Because:** one Profile then serves a 40-minute episode and a three-hour film. Sizes spread less per hour in 4 of 5 classes: the coefficient of variation falls from 0.53 to 0.41 for 4K web and from 0.21 to 0.13 for 4K remux. 1080p web is the exception, 0.35 to 0.38. Per hour also separates 4K episodes of Apple TV (about 11) from those of Amazon (about 7).

### A Level says lossless or compressed; its size range does the rest
**Chose:** lossless or compressed is read from the name. No other source is told apart, but cams and telesyncs are always refused.
**Over:** size alone; a field for each source.
**Because:** of 27,497 Releases, 18% of the 1080p remuxes are under 10 GB/h, inside the range of encodes. `UHD BluRay` alone names mostly encodes, so it counts as compressed ([rules.md](rules.md#lossless-is-read-from-the-name)).

### A Feed waits an hour, counted from publish time
**Chose:** `scoring.wait_for_better`, `1h`, one number for films and episodes and for every Profile.
**Over:** taking the first Release; a clock that starts at the air time; waiting until the Feed is quiet; a wait per Profile or Kind.
**Because:**
- Taking the first at once downloads twice when a better one follows minutes later. An hour cuts double downloads from 24 to 12 of 53 episodes. The other 12 are broadcast shows whose 4K comes 1 to 12 days later, which no wait fixes.
- An hour catches most of both Kinds. The 1080p and 2160p web copies of a streaming episode land a median 4 minutes apart, 23 of 25 within an hour. For films, the copy worth keeping came at the same moment in 9 of 14 and within 6 hours in 13. One hour catches 4 of the 6 web doubles; 6 hours catches all (28 downloads fall to 22 for 15 films).
- Air time is no clock: the first Release came from 14 days before it to 24 hours after.
- A slow trickle would keep "quiet" from ever coming, and a Feed polled every 15 minutes makes it coarse.
- How long better copies take to appear is a fact of the Trackers, not of a Profile.

A Want added after release chooses at once, since its publish time is long past.
**Revisit if:** more data moves the default, or the disc release of a film needs its own wait.

### The score is a plain sum
**Chose:** whole points under named keys, added with no cap, each row shown.
**Over:** an ordered list of tie-breaks; hidden weighted factors (removed in #168).
**Because:** an ordered list lets one line outweigh every line below it, however small its gain. A sum weighs them on one scale. `level` is worth 5000, so a higher Level wins on points. `on_target` is graded, so 35 GB and 45 GB around a 40 GB target score 750 each and the larger wins, while 36 GB scores 800 and beats both. A hidden "71.3 against 70.9" explains nothing; named rows do (#2657).

### A replacement must score the upgrade threshold more
**Chose:** one threshold per Kind, 500 by default, inside a Level, on target or off, HDR or not (#2657, #2756).
**Over:** any higher score; keeping every on-target file; an exception for HDR; an upgrade window inside a Level.
**Because:** a 23 GB copy is no reason to replace a 22 GB one of the same Level. Closeness to the target is already points, so a rule that keeps on-target files would count it twice. 500 is half of what `on_target` gives. Replacing freely for 48 hours cost 21 more downloads (2 films, 19 episodes) for 18 GB more kept. The cost: an on-target file can be replaced by a copy that scores enough more.

### HDR is points, never required
**Chose:** `hdr`, 200 points, on a Level with `prefer_hdr` (#2252, #2657).
**Over:** requiring HDR; ignoring it.
**Because:** HDR copies of one stream run about 15% larger than SDR. With size alone, an SDR copy on target replaces a held HDR file, and an SDR pack beats the HDR and Dolby Vision ones. Points let HDR outweigh a little size and not a lot.

### An upscale keeps its Level and loses 1000 points
**Chose:** `upscaled`, −1000, held or offered (#2650, #2657).
**Over:** refusing it; judging it as its true resolution.
**Because:** a small SDR web copy then beats a large HDR upscale, and the upscale is still taken when there is nothing else.

### Considered and dropped

| Dropped | Why |
|---|---|
| Tiers of scripted conditions over seven quality fields, and a Cutoff | a Level is a resolution and a size range; upgrading stops at the top Level |
| A free choosing script | predictable only by running it, and it needs list fixtures to test |
| Named presets (soon, balanced, quality, space) | different numbers in the same settings do the same |
| Sentences in YAML (`sweet_spot`, `patience: { film: 6h, episode: 1h }`) | a number with its unit, as elsewhere in Config, says the same |

## Details of choosing and replacing

| Rule | Why |
|---|---|
| Seeders count by magnitude: 10 against 12 is no difference. The Release id is the last tie-break | seeders only decide speed; the id makes the order the same every run |
| A PROPER or REPACK is never a reason to download again | it changes no Level and no target |
| Nothing collected is kept past the choice. At most 100 Releases per Part are kept, the best by Decide's rank | a choice needs few, and a Feed that floods one Title must not grow the store |
| A Profile change while collecting judges the collected Releases again and takes the best at once. It does not search ([#370](https://github.com/delicatematter/bowerbird/issues/370), [#1386](https://github.com/delicatematter/bowerbird/issues/1386)). A Feed's Job not yet judged does the same ([#1670](https://github.com/delicatematter/bowerbird/issues/1670)) | a change is an ask, and an ask ends the wait. It costs no Tracker call. What the old Profile turned down was never collected, so if nothing fits, the Job fails and the Part, missing again, is searched at once |
| A season pack is judged per episode. It is taken when one of its seasons has at least two episodes it fills or betters, and it replaces only those | a full season wins for a missing season, not for one missing episode. An episode already good enough is not downloaded again |

### Running times
**Chose:** the running time comes from the metadata source, a film's and each episode's. A season pack's is the sum of its episodes. When unknown, a film counts as 120 minutes and an episode as 45, and the reason says it was assumed. A Release ruled out for its episodes is measured over the episodes it names, with nothing assumed ([#1423](https://github.com/delicatematter/bowerbird/issues/1423)).
**Because:** sizes are per hour, so a guess is needed. A typical length errs least, and saying so lets a person check. A Release already ruled out needs no guess, and a guessed rate there reads as a measurement.

### A file is judged at what Verify measured
**Chose:** the held file, and the one to replace it, count at what Verify measured. A file that falls short of what its Release claimed is refused ([#1210](https://github.com/delicatematter/bowerbird/issues/1210)).
**Over:** judging by the claim.
**Because:** a file that measures outside its claimed Level would be replaced by the next Release like it, and that one too, without end. The cost: a Part can stay empty that a lower Level would fill. A Release that misstates its resolution is not trusted with the Part.

### A Level with no target wants nothing better
**Chose:** such a Level has no on-target zone. A file there is not searched for again. A copy that comes replaces it by the score and the threshold alone (#2657, #2756).
**Because:** there is no target to get closer to, so size alone gives no reason to download again.

### Language and Tracker count on both sides
**Chose:** a replacement counts the points of each side's language and Tracker, as the first choice does.
- A file's language is its Release's, else its own name's. A language off the list has no points ([#1565](https://github.com/delicatematter/bowerbird/issues/1565)).
- A placed file keeps its Tracker (`MediaFile::indexer_id`). An adopted file has none until it is Recognized, and until then the Release's Tracker adds nothing either ([#1664](https://github.com/delicatematter/bowerbird/issues/1664)).
- A done Want is judged the same.

**Over:** judging a replacement by size alone.
**Because:** by size alone, an on-target dub replaced the original, and another Tracker's copy replaced the liked one's: two downloads where the first choice was right. With one order for choosing and replacing, a replacement never loses the next choice.

### Good enough includes the language
**Chose:** a file is good enough only at the top Level and in the language with the most points on `engine.languages`. One in a language with fewer points wants better: the backlog search looks for it while the Want is open, and a done Want takes a better one from a Feed when its score is high enough. A file in a language off the list is not searched for ([#1585](https://github.com/delicatematter/bowerbird/issues/1585)).
**Because:** language counts as Level does, for a first choice, an upgrade and done. A file off the list came in by hand or by an Import, or its language was dropped from the setting, and a stated language is a weak sign on a Title with no language Tag. So the default `[original]` searches nothing new. The cost: one backlog search per file in a language with fewer points.

## Pick Release, settled in #1499

A person picks one Release from the list instead of letting Decide choose.

| Rule | Why |
|---|---|
| A pick starts its Job at Fetch, as if Decide had chosen that Release | no second way to choose: Fetch, Verify and Place are the same code |
| `release_list`'s answers stay in the Engine's memory for 30 minutes, at most 32 lists. A pick in that time asks no Tracker | a person reads a list and picks in minutes, and seeders move within the hour. A restart costs only one more search |
| With stale or missing answers the pick searches once more. A name no Tracker lists then is refused before anything is written | a pick never takes a Release no Tracker offers now |
| `PartRecord::picked` marks the file. No Feed, backlog search or judge replaces it until Search now, another pick or a Profile change | the person overruled Bowerbird once; it must not overrule them back |
| A refused pick ends its Job. Its Parts with no file are searched again at once, no longer picked | a failed download needs nothing from the person |
| `start_picked` marks only the Parts with no file. A held Part is marked when the pick's file is placed ([#1666](https://github.com/delicatematter/bowerbird/issues/1666)) | a failed pick keeps the held file, and its mark must stay as it was |
| A pick for a held Part retires the held file once the new one is placed, with or without a Profile ([#1533](https://github.com/delicatematter/bowerbird/issues/1533)) | the person asked for that file in its place. Retiring comes after Verify and Place, so a failed pick never costs the held file |
| A pick widens the Title's one Want to the Parts it takes, or makes one. The Title's Profile and Locked stay. A Title with no Profile is judged under the caller's New Want Profile | the Want shows the pick's progress. Giving the Title a Profile would start upgrades the person turned off |
| The held mark comes from `MediaFile::release_name`, written when a Job places the file | it survives a restart. An adopted file has none, so its row reads unknown |

### What a pick overrules

| Overruled | Never overruled |
|---|---|
| the Profile's Levels and sizes | `title_match` and `reject_extras`: it holds nothing of this Title |
| `same_named`: the pick names the Title (#1564) | `reject_disc`: placement would refuse it |
| `min_seeders`, `languages`, `reject_hardcoded_subs`, `reject_3d` | other episodes, a Refusal, or a file shared with an episode it lacks: the pick would lose or misfile a Part |

A Blocked Release can be picked though it is a Refusal. It has no fault: a person only picked another over it. So can an Unsure one.

### A pick that finds nothing

| Rule | Why |
|---|---|
| With nothing to pick, Pick Release acts as Best Release: nothing asked for is out, or no Tracker lists a Release a pick may take ([#1532](https://github.com/delicatematter/bowerbird/issues/1532)) | no Want waits on a person. Nothing was turned down, so Bowerbird choosing later overrules nobody |
| `want_add` with a `release_name` no Tracker lists is refused while others a pick may take are listed | a wrong name is a mistake the caller can fix now. Falling back would take a Release the caller never named |
| `want_add` and `want_search` refuse a `release_name` for a season or episode the Title lacks ([#1576](https://github.com/delicatematter/bowerbird/issues/1576)), or for a season announced with no episodes. A name is read as Decide reads it: season pack, air date, episode or Absolute number ([#1613](https://github.com/delicatematter/bowerbird/issues/1613)) | the source lists episodes before they air, so no Part means a mistake. For an announced season, the caller adds on Best Release |

## Cancel a download, settled in #1517

A cancel blocks nothing ([why](downloads.md#a-canceled-download-refuses-nothing)). A pick over a running Download blocks the Release it replaces.

| Rule | Why |
|---|---|
| The block is a Refusal with `blocked_by` set and the cause `canceled` | Decide, the stuck-Download replacement, `refusal_list`, `refusal_clear` and Compare already handle Refusals. A second table would have to be taught to each |
| `download_cancel` only stores the ask on the Job (`JobRecord::cancel`). The worker removes the Download at its next round | the worker owns a running Job. Canceling from the operation would race its round. A stored ask survives a restart |
| The ask names its Download. The Job ignores it once it holds another | a refusal in between moves the Job on, and the ask must not cancel the next Download |
| The Download is removed with its files at once and not seeded out. A complete one is refused ([why](downloads.md#nothing-cancels-a-complete-download-on-its-way-into-the-library)) | the person asked for it gone. The confirm names the Tracker and what came down, so they see the cost first |
| Picking a Blocked Release by hand leaves the block. `refusal_clear` lifts it | the block is for Bowerbird's own choice |
| A canceled pick is no longer picked: its Job and its Parts with no file drop `picked`. A held file keeps its own mark (#1666) | the person turned that Release down, so Best Release takes over. They did not turn down an earlier pick of the held file |

## Readings, settled in #1733

A show can have several Episode orders. A **reading** is one order's episode for the season and number in a name. The aired order numbers the Parts. The others come from the Title's `orders`, joined by Episode id.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../diagrams/choosing-readings-dark.svg">
  <img src="../diagrams/choosing-readings-light.svg" alt="How a number such as S01E05 is read. With no other order that differs, or no evidence against it, the aired episode is taken. Evidence can point to another order's episode. When the aired order lacks the number, one agreed regular episode is taken. Anything else is Unsure, and a number that no order ties to a Part names no Part.">
</picture>

| Rule | Why |
|---|---|
| The aired reading stands unless evidence rules it out | nearly every Release follows the aired order where orders disagree. Holding every such number would hold many right takes for each wrong one it stops |
| Evidence is the publish time against air dates, and an episode name after the number. A source word such as BluRay is not | disc rips followed the aired order wherever orders differed |
| Too early: published more than a day before the aired episode aired. The day is slack for an air date with no hour or zone | a Release cannot be an episode that had not aired. The cost: a copy out two days early, of a show whose orders differ, is read as another episode or held |
| Fresh: published within 3 days after exactly one other reading aired, when the aired episode aired more than 30 days before | web copies come out within days. The 30 days keep a late copy of last week's episode on its aired number |
| Lone: a number the aired order lacks is the one Part the other orders agree on. Never a special | specials are where orders and Releases disagree most; a special needs time or a name |
| Unsure is a Release's outcome, `RuledOut::Unsure`, with a reason that names the readings. It is not a Warning | it is no fault, and a pick from one episode's list settles it for that episode |
| Place reads the file's numbers by the reading that names the Job's Part, or the evidence's when several do | the file carries the Release's numbers; the Job holds the Part its reading chose, a pick's too |
| A fill from a source with no orders keeps the last ones. A rematch clears them | TMDB, or a local fill, says nothing of orders, and wrong placements would come back unseen |
| An order none of whose episodes is a Part counts for nothing | after a fill from a source without Episode ids, every episode of it would be an orphan |
| `absolute` gives no reading | names write absolute numbers bare; the anime path reads them |

A show with no orders costs nothing: no index is built. A show with orders costs one index per judging and one lookup per number, with no Tracker call. The orders come with the reads Decide and Place already make.

**Known gap, on purpose:** when Releases follow a numbering no source has, the aired reading is taken. Holding an ordinary late single to catch this needs counts first. An old pack that fits inside the aired season, and is whole under no other order, is taken by its aired numbers.

### Search by another order's numbers, settled in #1735

| Rule | Why |
|---|---|
| The aired query comes first. Another order's numbers are asked only while nothing found holds the Parts, as Decide judges | most Releases follow the aired numbers, so there is usually no extra call |
| One order at a time, in the stored order. A query equal to an earlier one is not repeated | a show whose disc order keeps a season whole asks that season once |
| A season group is asked by each season the order spreads it over | the group stays one aired season, as `search_groups` makes it, so the backlog search's spacing does not change |
| Unsure on the Title page comes from the Part's last search: every Release that held it was Unsure | the page shows why a Part stays Missing without opening the Job |
| A Release list asks as a Job's search does, through `gather`. A Title not added yet passes the orders its source gave ([#1753](https://github.com/delicatematter/bowerbird/issues/1753)) | one rule for the list and the Job |
| An episode's list asks by episode tags. A Tracker that answers with no Release is asked for the season too ([#2784](https://github.com/delicatematter/bowerbird/issues/2784)) | its season pack is then listed |

| Case | Calls per Tracker |
|---|---|
| No orders, or orders that agree | 1; 2 for an episode the Tracker answers with no Release, the second for its season |
| Orders that differ, the aired query finds it | 1 |
| An episode three orders number three ways, nothing found | 4: the three, then the aired season; for anime 3, plus `SxxEyy` |

### A pack's file list, settled in #1734

The rule is in `Orders::read_pack` and BEHAVIORS.md 4.15 and 4.20. Fetch and Place both read it, so the file list and the placed files never disagree.

| Rule | Why |
|---|---|
| A torrent file's list is read at Fetch, before the add. A magnet's is read when the Download completes, from the list `watch` already reads | no extra Tracker or client call. A magnet's list comes from peers after the add, and reading it sooner costs a client call per poll. The cost: an Unsure pack behind a magnet downloads whole before it is refused |
| A list read at Fetch is not read again at completion. The Job keeps the Download whose list it read (`listed`) | the reading depends on the date and the show's status. A pack taken while its season aired could read Unsure once downloaded |
| A number counts against the aired reading only when another order has it | a bonus or misnumbered file would otherwise hold a pack of a show whose orders agree |
| A whole season of another order is Unsure only when its aired season is Closed and every episode in it aired | a source lists a running season's later episodes late. By air dates alone, the newest season's half packs would be held |
| Under another order, the Job takes the episodes the files hold that are missing or searched for, and lets its own go back to missing. Held, downloading and skipped episodes are left out | Fetch cannot judge an upgrade as Decide does. Another Job searching gives its Parts up, as it does to a pack Decide takes |
| An Unsure pack is a Refusal with `unsure` set, for the Job's Parts. Decide reads it as Unsure, and a pick may take it | Decide reads no file list. Without the mark it would fetch the same torrent file every round |
| A pick settles an Unsure pack as the one reading that holds every picked episode, else the one that holds any | the list shows a pack under its aired reading's episodes, which another reading may hold only in part |

### A pack under another order's season, settled in #1743

| Rule | Why |
|---|---|
| Decide judges a pack by its aired season first. Only when that holds none of the Job's Parts does it take those another order's season of that number holds | a show whose Releases follow the aired order is judged as before |
| Fetch knows such a pack from its name and the Job's Parts: no aired season of the name is the Job's. Nothing is stored | the two say it at Fetch, at completion and at Place alike |
| A list read as the aired season refuses it, and so does one whose files name no episode. It is never placed on the name's numbers | the name's numbers are not the Job's Parts; only the files say which these are |
| A magnet is Unsure before the add, unless picked | its list is known only after the whole season downloads |
| A pick by name with no list reads a pack by the same rule (`decide::pack_parts`). The Parts the Want covers stand in for the Job's ([#1754](https://github.com/delicatematter/bowerbird/issues/1754)) | a pick has no Job yet. A season the Want leaves out is not unskipped on the name's number alone |
| That pick is searched by the name's own number | the Tracker lists the pack under it |
| A pick from a list reads a pack for the Parts the list is for ([#1758](https://github.com/delicatematter/bowerbird/issues/1758)), and the list's row judges it for the same Parts (`decide::held`, [#1762](https://github.com/delicatematter/bowerbird/issues/1762)) | read against every missing Part, a row could refuse what its pick takes, or pick an aired season the person never looked at |

| Cost | |
|---|---|
| A pack let through and refused at Fetch | one torrent file, no download. Its Refusal stops a second fetch |
| A disc season that spans aired seasons | every aired pack of its number is let through for the later seasons' Jobs: one torrent file each, once |
| A pick by name of a pack that is its skipped aired season, while another order's season of that number is covered | refused at Fetch, after one torrent file. A pick from that aired season's list takes it |
