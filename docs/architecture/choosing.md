# Choosing among releases

A Profile is a short list of levels, best first, each a resolution with a size range and a target size in GB per hour of running time. Bowerbird takes only a release that meets a level, and once a Feed brings something better than what is held, it waits `scoring.wait_for_better` from that release's publish time and takes the highest level on offer, on target first, then closest to target. A search chooses at once.

**Status:** decided ([#329](https://github.com/delicatematter/bowerbird/issues/329)); built in [#335](https://github.com/delicatematter/bowerbird/issues/335).

```yaml
4k:
  tolerance: 20%
  levels:                             # first is best
    - {resolution: 2160p, min: 10GB/h, max: 30GB/h, target: 20GB/h}
    - {resolution: 1080p, min: 2.5GB/h, max: 10GB/h, target: 5GB/h}
```

## The rule

1. A release **meets** a level when it has that resolution, is lossless or compressed as the level asks, and its size is between that level's min and max. A release that meets none is not taken, however long nothing else appears.
2. A release or file is **on target** when its size is within `tolerance` of `target`. On target decides when a Want is done, never whether a file is replaced.
3. A release ranks by its **score**: a plain sum of the points in `scoring` (BEHAVIORS 4.3). `level` gives 5000 for each level above the lowest. `on_target` gives 1000 at the target, falling in a straight line to 0 at the level's min and max. HDR, Dolby Vision, a capture, an upscale, its language's points on `engine.languages`, a whole season and the Tracker's number for the Kind each add their own row. A release is **better** than what is held when it scores at least the Kind's upgrade threshold (`scoring.films_upgrade_threshold`, `scoring.shows_upgrade_threshold`, 500 unless set) above the held file, or any higher from a higher level. The held file is scored from what it measures; its HDR from its headers once read, else its name. It keeps the Tracker it came from. `full_season` never counts in replacing. On target or off, at a level with a target or without, HDR or not, the score alone decides (#2756). A Feed judges every held file; a search looks only for files that want better.
4. When a Feed first brings a better release, Bowerbird does not take it at once. It collects what else appears and chooses `wait_for_better` later, counted from when that release was published. A search takes the best it found at once.
5. It takes the highest score on offer, then the larger.
6. A file held is **measured** over its own running time when its container gives one, a placed one at the resolution Verify read. A placed file that measures below the level its release claimed, or no better than the file it would replace, is refused for that Part, and its release is never taken again. A release to replace a held file is judged over that file's running time.

At equal scores the larger wins, then a proper, then the better seeded.
```mermaid
flowchart TD
  seen["A release for something wanted"] --> fits{"Meets a level?"}
  fits -- "no" --> skip["Not taken; the Want says why"]
  fits -- "yes" --> higher{"Better than what is held?"}
  higher -- "no" --> keep["Not taken; what is held stays"]
  higher -- "yes" --> wait["Collect until wait_for_better has passed since it was published"]
  wait --> pick["Take the highest level on offer, then the highest score"]
```

## Examples

Each row is a test in `crates/bowerbird-engine/tests/choosing.rs`, through the Feed and through a search. Level `{resolution: 2160p, min: 10GB/h, max: 30GB/h, target: 20GB/h}`, tolerance 20 % (the default), an upgrade threshold of 100, a two-hour film: 20 to 60 GB meets it, the target is 40 GB, and 32 to 48 GB is on target. For a three-hour film the same level means 30 to 90 GB, target 60.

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

Without a target, the same level is 20 to 60 GB:

| On offer when it chooses, or held | Taken | Why |
|---|---|---|
| 26, 39, 55 and 61 GB | 55 GB | all score 0; the largest in range; 61 is over the max |
| 26 GB held; 55 GB appears | nothing | both score 0 |

A Level of 1080p, 1.8 to 10 GB/h, target 5 GB/h ([#2106](https://github.com/delicatematter/bowerbird/issues/2106)). The band is 4 to 6 GB/h.

| Held | Appears | Taken | Why |
|---|---|---|---|
| 5.3 GB/h | 5.0 GB/h | nothing | 1000 over 940, short of 100 more |
| 2.0 GB/h | 3.5 GB/h | 3.5 GB/h | 531 over 62 |
| 2.0 GB/h | 3.0 GB/h | 3.0 GB/h | 375 over 62 |
| 3.0 GB/h | 3.3 GB/h | nothing | 469 over 375, short of 100 more |
| 9.0 GB/h | 6.0 GB/h | 6.0 GB/h | 800 over 200 |
| 3.0 GB/h, no target | 8.0 GB/h | nothing | both score 0 |

Two levels may share a resolution. Wanting the disc copy but taking the web copy meanwhile:

```yaml
    - {resolution: 2160p, min: 20GB/h, max: 45GB/h, target: 30GB/h}   # remux-sized
    - {resolution: 2160p, min: 6GB/h, max: 15GB/h, target: 9GB/h}     # web-sized, until the disc is out
```

## Fields

| Field | On | Meaning | When left out |
|---|---|---|---|
| `resolution` | level | `2160p`, `1080p`, `720p`, `sd`, or `any` | required |
| `compression` | level | `lossless` (a remux or a full disc, by its name) or `compressed` (all else) | both |
| `min`, `max` | level | the sizes per hour that meet it | half and double of `target`; no limit when that is also left out |
| `target` | level | the sweet spot | the largest in range wins; the score alone decides a replacement, by the upgrade threshold |
| `prefer_hdr` | level | HDR first, among releases in range; not required | off; on for the shipped 4K levels |
| `levels` | Profile | the levels, first is best | |
| `scoring.wait_for_better` | setting | how long to collect before choosing; `0s` takes the first release that meets a level | `1h` |
| `tolerance` | Profile | how far from `target` still counts as on target | `20%` |

Plain YAML; a size per hour is a Rate (`1.8GB/h`), a share a Percent and a length of time a Span (settings.md). A season pack is measured against the running time of the episodes it holds. The UI shows the per-hour numbers and what they come to for the title in hand.

## Why

Numbers are from the [measured timings](https://github.com/delicatematter/bowerbird/issues/329#issuecomment-7652374615): 16 films and 10 seasons (54 aired episodes, 509 releases), from two private Trackers only.

| Choice | Reason | Evidence |
|---|---|---|
| Sizes in GB per hour of running time, never absolute | one Profile serves a 40-minute episode and a three-hour film | the spread of sizes is tighter per hour in 4 of 5 classes (coefficient of variation, 4K web 0.53 → 0.41, 4K remux 0.21 → 0.13; 1080p web 0.35 → 0.38 is the exception), and per hour separates ATV (about 11) from AMZN (about 7) 4K episodes |
| A level says lossless or compressed, read from the name; its size range does the rest | a product decision Size alone does not tell a 1080p remux from an encode, and no other source needs telling | of 27,497 releases, 18% of 1080p remuxes are under 10 GB/h, inside the range of encodes. `UHD BluRay` alone names mostly encodes, so it counts as compressed (sizes in [rules.md](rules.md#the-shipped-levels)). Cams and telesyncs are always refused |
| `wait_for_better`, counted from publish time | taking the first release at once downloads twice when a better one follows minutes later | double downloads fall from 24 to 12 of 53 episodes after 1 h; the 12 left are broadcast shows whose 4K comes 1 to 12 days later, which no wait fixes. Air time is no clock: the first release ranged from 14 days before it to 24 h after |
| Default 1 hour, films and episodes alike | catches most of both | streaming 1080p and 2160p web episodes land a median 4 min apart, 23 of 25 within 1 h. Films: the copy worth keeping came at the same moment in 9 of 14, within 6 h in 13; 1 h catches 4 of the 6 web doubles, 6 h all of them (28 downloads fall to 22 for 15 films) |
| Inside a level a replacement must score the upgrade threshold more, one number per Kind, 500 by default (100 before), on target or off and HDR or not (#2657, #2756) | a product decision Closeness to the target is already points, so an on-target keep counted it twice. The cost: a file on target can now be replaced by a copy 100 points better, so a little more downloading inside a level. The band is the tolerance, default 20% ([#2378](https://github.com/delicatematter/bowerbird/issues/2378)); it decides only when a Want is done | 500 is half of what `on_target` gives, recommended with the measured sizes in [rules.md](rules.md#the-shipped-levels). Re-downloading freely within a level (a 48 h upgrade window) cost 21 more downloads (2 films, 19 episodes) for 18 GB more kept |
| An upscaled Release keeps its level and scores `upscaled` −1000, held or offered (#2650, #2657) | a product decision | a small SDR web copy beats a large HDR upscale |
| HDR is a level's option worth `hdr` +200, never required (#2252, #2657) | a product decision HDR copies of one stream run about 15 % larger than SDR, so with size alone an SDR copy on target replaced the HDR file held. Points let HDR outweigh a little size and not a lot | an SDR pack was chosen over the HDR and Dolby Vision packs over the HDR and Dolby Vision packs |
| Nothing outside every level's range is taken, however long the wait | a person reads a Profile and predicts what it fetches (BEHAVIORS.md, rules.md) | the 120 GB rows above |
| A plain sum of points, `level` 5000 a step and no cap; `on_target` graded from 1000 at the target to 0 at the level's ends, the larger at equal scores (#2657). The language is points too: each on `engine.languages` has its own number, 100 for one added (#3135) | an ordered list let one line outweigh every line below, however small its gain; a sum weighs them on one scale, and each part is shown.  | 35 and 45 GB score 750 each, so the larger wins; 36 GB scores 800 |

## Considered and dropped

Earlier versions: [the long first brainstorm](https://github.com/delicatematter/bowerbird/issues/329#issuecomment-7652221802) and [the concise second](https://github.com/delicatematter/bowerbird/issues/329#issuecomment-7652403741). The project found them too complicated.

| Dropped | Why |
|---|---|
| Tiers as scripted conditions over seven quality fields, and a Cutoff | a level is a resolution and a size range; upgrading stops at the top level |
| A score of weighted, hidden factors | unpredictable on sight: "score 71.3 vs 70.9" explains nothing; removed in #168. The #2657 score differs: whole points under named keys, each part shown |
| A free-form choosing script | predictable only by running it, and needs list fixtures to test |
| Named presets (soon, balanced, quality, space) | different numbers in the same three settings do the same |
| Waiting until the Feed is quiet | a slow trickle hits the cap every time, and a 15-minute Feed makes "quiet" coarse |
| An upgrade window inside a level | most downloads for least gain: 21 more downloads for 18 GB more kept |
| Absolute sizes | one target starves a long film and bloats a short one |
| Natural-language strings in YAML (`sweet_spot: 10GB/h`, `patience: { film: 6h, episode: 1h }`) | a number with the unit in the key, as elsewhere in config, needs no rewrite before use (unlike `22GB`, rules.md) |

## Left open

- **The sample.** Two of four trackers answered (two were down), films came from one alone, whose re-uploads trail the scene by up to a day, and the Feed itself was not sampled. Only releases still listed were counted, and publish time is the tracker's upload time, not the scene's. Revisit the default `wait_for_better` with more data; whether disc day needs its own wait was not shown.

## Settled in #335



| Settled | Why |
|---|---|
| `scoring.wait_for_better` is one setting, `1h` for films and episodes alike | the evidence above; how long better copies take to appear is a fact of the Trackers, not of a Profile; one number to read |
| A Want added after release chooses at once | the clock runs from the publish time, which is long past |
| After the score and size: a proper or repack, then seeders by magnitude, then the Release id | a proper fixes a broken release; seeders in magnitudes (10 against 12 is no difference) decide speed; the id makes the order the same every run. A proper is never a reason to download again: it changes no level and no target |
| A running time comes from the metadata source, a film's and each episode's; a season pack's is the sum of its episodes. Unknown, a film is taken as 120 minutes and an episode as 45, and the reason says it was assumed. A release ruled out for its episodes is measured over the episodes it names, with no assumed running time ([#1423](https://github.com/delicatematter/bowerbird/issues/1423)) | sizes are per hour, so a guess is needed; a typical length errs least, and saying so lets a person check. A release already ruled out needs no guess, and a guessed rate there reads as a measurement |
| A file is held, and its replacement judged, at what Verify measured, and a file short of what its release claimed is refused ([#1210](https://github.com/delicatematter/bowerbird/issues/1210)) | judged on what it claimed, a file that measures outside its level is replaced by the next release like it, and that one too, without end. Refusing a file one level below its claim can leave a Part empty that the lower level would fill; a release that misstates its resolution is not trusted with the Part |
| A level with no target has no on-target zone: a file there wants nothing better, and a copy that comes replaces it by the score and the upgrade threshold alone (#2657, #2756) | there is no sweet spot to get closer to, so size alone gives no reason to download again |
| An upgrade judges language as the ranking does: its language's points count on both sides. A file's language is its release's, else its own name's; one off the list has none ([#1565](https://github.com/delicatematter/bowerbird/issues/1565)) | judged by size alone, an on-target dub replaced the original, and the original never came back for a dub. One order for choosing and replacing means a replacement never loses the next choice. A file in a language the list does not take is no better than having none in it. A done Want is judged the same: a higher level, or a Release scoring at least the upgrade threshold more (`scoring`, [#2756](https://github.com/delicatematter/bowerbird/issues/2756)) |
| An upgrade judges the Tracker as the ranking does: each side's Tracker adds its number to that side's score. A placed file keeps its Tracker (`MediaFile::indexer_id`); an adopted file has none until it is Recognized, and until then the Release's Tracker adds nothing either ([#1664](https://github.com/delicatematter/bowerbird/issues/1664), [#2657](https://github.com/delicatematter/bowerbird/issues/2657)) | judged by size alone, the other Tracker's on-target copy replaced the liked one's: two downloads where the first choice was right. A number on both sides keeps the liking without a rung no other point can outweigh |
| A file is good enough only at the top level and in the language with the most points on `engine.languages`. A file in one with fewer wants better, so the backlog search looks for it while the Want is open, and a done Want takes one with more points from a Feed when its score is high enough. A file in a language off the list is not searched for ([#1585](https://github.com/delicatematter/bowerbird/issues/1585)) | language counts toward good enough as level does; one order for a first choice, an upgrade and done. Off the list is left alone so the default `[original]` searches nothing new: such a file came in by hand or from an import, or its language was dropped from `engine.languages`, and a name that states a language is a weak sign on a Title with no language Tag. It costs one backlog search per file in a language with fewer points |
| Season packs are judged per episode: a pack is taken when the episodes it fills or betters number more than one, and replaces only those | a full season still wins for a missing season, but not for one missing episode; an episode already good enough is not downloaded again |
| Nothing collected is kept past the choice, and at most 100 per Part, the best by Decide's rank | a choice needs few, and a Feed that floods one title must not grow the store |
| A Profile change while collecting judges what was collected again with the new levels and takes the best at once; it does not search again ([#370](https://github.com/delicatematter/bowerbird/issues/370), [#1386](https://github.com/delicatematter/bowerbird/issues/1386)). A Feed's Job not yet judged judges what it was offered the same way ([#1670](https://github.com/delicatematter/bowerbird/issues/1670)) | a change is an ask, and an ask ends the wait. It costs no Tracker call. What the old Profile turned down was never collected, so if nothing collected fits the new one the Job fails and the Part, missing again, is searched at once |

## Pick Release, settled in #1499

This is as Radarr and Sonarr have it.

| Settled | Why |
|---|---|
| A pick starts its Job at Fetch with the picked Release, as if Decide had chosen it | no second way to choose: Fetch, Verify and Place are the same code |
| A pick overrules the Profile's levels and size ranges and the Rules `same_named`, `min_seeders`, `languages`, `reject_hardcoded_subs` and `reject_3d`. It never overrules `title_match`, `reject_disc`, other episodes, a Refusal, or a shared file. A Blocked Release is the exception among Refusals | the person chose that file, and naming the Title settles which same-named one it is for (#1564). Another Title's Release is never this one, and the last three would lose or misfile a Part. A Blocked Release has no fault; the person only picked another over it |
| `release_list`'s answers are kept in the Engine's memory for 30 minutes, at most 32 lists; a pick in that time asks no Tracker | seeders move within the hour, and a person reads a list and picks in minutes. Not stored: a restart only costs one more search |
| Stale or missing answers: the pick searches once more; a name no Tracker lists then is refused before anything is written | a pick never takes a Release no Tracker offers now |
| `PartRecord::picked` holds the file: no Feed, backlog search or judge bettering it until Search now, another pick or a Profile change | the person overruled Bowerbird once; it must not overrule them back |
| A refused pick ends its Job, and its Parts with no file are searched again at once, no longer picked | a product decision |
| `start_picked` marks only the Parts with no file; a held Part is marked when the pick's file is placed ([#1666](https://github.com/delicatematter/bowerbird/issues/1666)) | a failed pick keeps the held file, and its mark must stay as it was. Bowerbird's choice stays open to upgrades; an earlier pick stays the person's. A Part with no file needs the mark at once, until the pick fails |
| A pick for a held Part retires the held file once the new one is placed, with or without a Profile ([#1533](https://github.com/delicatematter/bowerbird/issues/1533)) | the person asked for that file in place of the held one. Retiring stays after Verify and Place, so a failed pick never costs the held file |
| A pick widens the Title's one Want to the Parts it takes, or makes one; the Title's Profile and Locked stay. A Title with no Profile is judged under the caller's New Want Profile | a pick is an ask, so the Want shows its progress. Giving the Title a Profile would start upgrades the person turned off |
| The held mark comes from `MediaFile::release_name`, written when a Job places the file | stored with the file it names, it survives a restart; an adopted file or one placed before has none, so its row reads unknown |
| With nothing to pick, Pick Release is Best Release: nothing asked for is out, or no Tracker lists a Release a pick may take ([#1532](https://github.com/delicatematter/bowerbird/issues/1532)) | the project: no Want waits on a person. Nothing was turned down, so Bowerbird choosing later overrules nobody |
| `want_add` with a `release_name` no Tracker lists is refused while others a pick may take are listed; it falls back only when nothing is pickable | a wrong name is a mistake the caller can fix now. Falling back would take a Release the caller never named |
| A `release_name` for a season or episode the Title lacks is refused, by `want_add` and `want_search` alike ([#1576](https://github.com/delicatematter/bowerbird/issues/1576)). A name is read as Decide reads it: by season pack, air date, episode or Absolute number ([#1613](https://github.com/delicatematter/bowerbird/issues/1613)) | not out yet needs a Part with a date. The source lists a new season's episodes before they air, so no Part means a mistake. A season announced with no episodes listed is refused too, and the caller adds on Best Release |

## Cancel a download, settled in #1517

A cancel blocks nothing ([why](engine.md#a-canceled-download-refuses-nothing)). A pick over a running Download blocks the Release it replaces.

| Settled | Why |
|---|---|
| The block is a Refusal with `blocked_by` set; its cause is `canceled` | Decide, the stuck-Download replacement, `refusal_list`, `refusal_clear` and Compare already skip or show Refusals. A second table would need each of them taught again |
| `download_cancel` only stores the ask on the Job (`JobRecord::cancel`); the worker removes the Download at its next round | the worker owns a running Job. Canceling from the operation would race its round and the file work. Stored, the ask survives a restart |
| The ask names its Download; the Job ignores it once it holds another | a refusal between the ask and the round moves the Job on. The ask must not cancel the next Download |
| The Download is removed with its files at once and not seeded out. A complete one is refused ([why](engine.md#nothing-cancels-a-complete-download-on-its-way-into-the-library)) | the person asked for it gone. The confirm names the Tracker and what came down, so they see the cost first |
| Picking a Blocked Release by hand leaves the block | the issue says the block for Bowerbird's own choice stays. `refusal_clear` lifts it |
| A canceled pick is no longer picked: its Job and its Parts with no file drop `picked`. A held file keeps its own mark (#1666) | the person turned it down. Best Release takes over, and its file must not read as their choice. An earlier pick of the held file was not turned down |

## Readings, settled in #1733

The design is [#1518's comment](https://github.com/delicatematter/bowerbird/issues/1518) "Design for piece 2", and the comment under it wins where they differ. A **reading** is one Episode order's episode for a name's season and number. The aired order numbers the Parts; the others come from the Title's `orders`, joined by Episode id.

```mermaid
flowchart TD
  N[A single names SaEb] --> O{Another order reads it as another episode}
  O -- no --> T0[As before: the aired numbers]
  O -- yes --> A{An aired episode has SaEb}
  A -- no --> L{Evidence picks one, or one Part that is no special}
  L -- yes --> T1[That episode]
  L -- "only orphans" --> R[Names no Part]
  L -- no --> U[Unsure]
  A -- yes --> E{Evidence rules the aired reading out, or picks another}
  E -- no --> T2[The aired reading]
  E -- "one other" --> T3[That episode]
  E -- "two ways, or none left" --> U
```

| Settled | Why |
|---|---|
| The aired reading stands unless evidence rules it out | measured: of many aired numbers another order gives to another episode, about 822 Releases follow the aired order. Holding every number the orders disagree on would hold about forty right takes for each wrong one it stops |
| Evidence is the publish time against air dates, and an episode name after the number. A source word such as BluRay is not | disc rips followed the aired order wherever orders differed |
| The time rule: published more than a day before the aired episode aired. The day is slack for an air date with no hour or zone | a Release cannot be an episode that had not aired. Its cost: a copy out two days early, of a show whose orders differ, is read as another episode or held |
| Fresh: within 3 days after exactly one other reading aired, and the aired episode aired more than 30 days before | a streaming drop and a WEB single come out within days. The 30 days keep a late copy of last week's episode, on a show with a disc swap, on its aired numbers |
| Lone: a number the aired order lacks is the one Part the other orders agree on. Never a special | specials are where orders and Releases disagree most; a special needs time or a name |
| Unsure is a Release's outcome, `RuledOut::Unsure`, with a reason naming the readings. Not a Warning | it is no fault, and a person settles it with a pick from one episode's list |
| A hand pick settles an Unsure Release for the episode it was picked for | it names a Release, not a map;  |
| Place reads the file's numbers by the reading that names the Job's Part, the evidence's when several do | the file carries the Release's numbers; the Job holds the Part its reading chose, a pick's too |
| A fill from a source with no orders keeps the last; a rematch clears them | TMDB, or a local fill, says nothing of orders, and wrong placements would come back silently (D3) |
| An order none of whose episodes is a Part counts for nothing | after a fill from a source without Episode ids, every episode of it would be an orphan |
| `absolute` gives no reading | names write absolute numbers bare; the anime path reads them |

| Cost | |
|---|---|
| A show with no orders | none: no index is built, and each Release reads as before |
| A show with orders | one index per judging, built from the orders; per Release, one lookup per number. No Tracker call. The orders come with the Title read Decide already makes, and with the Parts Place already reads |

**Known gap, on purpose:** when Releases follow a numbering no source has, the aired reading is taken, as before. Holding an ordinary late single to catch it (D1) is not built: it needs counts first. An old pack that fits inside the aired season and is whole under no other order is taken by its aired numbers.

A season pack is read by its file list (#1734, below).

### Search by another order's numbers, settled in #1735

| Settled | Why |
|---|---|
| The aired query comes first. Another order's numbers are asked only while nothing found holds the Parts, judged as Decide judges | most Releases follow the aired numbers, so a show whose orders differ costs no extra call when its Releases are found |
| One order at a time, in the stored order; a query the same as an earlier one is not repeated | a show whose disc order keeps a season whole asks that season once |
| A season group is asked by each season the order spreads it over | the group stays one aired season, as `search_groups` makes it, so the backlog search's spacing is unchanged |
| Unsure on the Title page comes from the Part's last search: every Release that held it was Unsure | the page shows why a Part stays Missing without opening the Job |
| A Release list asks as a Job's search does, through `gather`. A Title not added yet passes the orders its source gave ([#1753](https://github.com/delicatematter/bowerbird/issues/1753)) | one rule for the list and the Job. An episode's list asks by episode tags, as a Job for one episode does. A Tracker that answers that with no Release is asked for the season too, so its season pack is listed ([#2784](https://github.com/delicatematter/bowerbird/issues/2784)) |

| Cost | Calls per Tracker |
|---|---|
| No orders, or orders that agree | 1; an episode the Tracker answers with no Release: 2, the second its season |
| Orders that differ, the aired query finds it | 1 |
| An episode three orders number three ways, nothing found | 4: the three, then the aired season; anime: 3, plus `SxxEyy` |

### A pack's file list, settled in #1734

The rule is in `Orders::read_pack` and BEHAVIORS.md 4.15 and 4.31 to 4.40. Fetch and Place both read it, so the file list and the files placed never disagree.

| Settled | Why |
|---|---|
| A torrent file's list is read at Fetch, before the add. A magnet's is read when the Download completes, from the list `watch` reads there already | no extra Tracker or client call. A magnet's list comes from peers after the add, and reading it sooner costs a client call per poll. The cost: an Unsure pack behind a magnet downloads whole before it is refused |
| A list read at Fetch is not read again when the Download completes. The Job keeps the Download whose list it read (`listed`) | the reading depends on the date and the show's status. A pack taken while its season was airing could read Unsure after it downloaded whole. The Job's Parts already hold Fetch's reading, and Place settles by them |
| A number counts against the aired reading only when another order has it | a bonus or misnumbered file would otherwise hold a pack of a show whose orders agree |
| A whole season of another order is Unsure only when its aired season is Closed and every episode in it aired | a source lists a running season's later episodes late. By air dates alone, the newest season's half packs would be held |
| Under another order, the Job takes the episodes the files hold that are missing or searched for, and lets its own go back to missing. Held, downloading and skipped episodes are left out | Fetch cannot judge an upgrade as Decide does. Another Job searching gives its Parts up, as it does to a pack Decide takes |
| An Unsure pack is a Refusal with `unsure` set, for the Job's Parts. Decide reads it as Unsure, and a pick may take it, like a Blocked Release | Decide reads no file list. Without the mark it would fetch the same torrent file every round |
| A pick settles an Unsure pack as the one reading that holds every picked episode, else the one that holds any | the episode list shows a pack under its aired reading's episodes, which another reading may hold only in part |

### A pack under another order's season, settled in #1743

| Settled | Why |
|---|---|
| Decide judges a pack by its aired season first. Only when that holds none of the Job's Parts does it take the Job's Parts another order's season of that number holds | a show whose disc order differs while its Releases follow the aired order is judged as before |
| Fetch knows such a pack from its name and the Job's Parts: no aired season of the name is the Job's. Nothing is stored | the Job's Parts and the name say it at Fetch, at completion and at Place alike |
| A list read as the aired season refuses it, and so does one whose files name no episode. It is never placed on the name's numbers | the name's numbers are not the Job's Parts; only the files say which these are |
| A magnet is Unsure before the add, unless picked | its list is known only after the whole season downloads |
| A pick by name with no list reads a pack by the same rule (`decide::pack_parts`). The Parts the Want covers stand in for the Job's ([#1754](https://github.com/delicatematter/bowerbird/issues/1754)) | a pick has no Job yet. A season the Want leaves out is not unskipped on the name's number alone |
| That pick is searched by the name's own number | the Tracker lists the pack under it. Asking the Parts' aired season first could find something else and never ask it |
| A pick from a list reads a pack for the Parts the list is for ([#1758](https://github.com/delicatematter/bowerbird/issues/1758)) | another season's missing Parts are not the list's. Read against them, an aired season would be picked that the person never looked at |
| The list's row judges a pack for the same Parts. `decide::held` takes the Parts a pack is read for, so the row and its pick read it once ([#1762](https://github.com/delicatematter/bowerbird/issues/1762)) | a row read against every missing Part could refuse or rank what its pick takes. A pack whose number no aired season has is read as Decide reads it, so the row and the pick agree on it too. A pick by name still refuses such a pack |

| Cost | |
|---|---|
| A pack let through and refused at Fetch | one torrent file fetched, no download. Its Refusal stops a later round fetching it again |
| A disc season that spans aired seasons | every aired pack of its number is let through for the later seasons' Jobs: one torrent file each, once |
| A pick by name of a pack that is its skipped aired season, while another order's season of that number is covered | the pick is refused at Fetch, after one torrent file. A pick from that aired season's list takes it |
