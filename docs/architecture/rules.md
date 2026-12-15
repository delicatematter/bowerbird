# Rules

### A Profile is Levels, nothing else
**Chose:** a Profile lists Levels best first, each a resolution with a size range and a target in GB per hour of running time, plus `choose_after` and `tolerance`; [choosing.md](choosing.md) has the rule and why. Title match, seeders, dubs, hardcoded subs and Refusals are a fixed rule chain outside the Profile; within a Level, on target, distance from it, size, a higher Revision (PROPER, REPACK) and then the tie-breaks in engine.md pick.
**Over:** Tiers of scripted conditions over `quality` with a Cutoff (until #335); before that, the rule chain with score tables, quality bounds, a quality ladder and size rules (#168) in every Profile.
**Because:** BEHAVIORS.md 2.2 to 2.6: a person reads a Profile and predicts what it fetches and what replaces what. Scores summed across a chain could not be predicted, and a ladder made every small step an upgrade, so a 23 GB 4K replaced a 22 GB one. A Level reads at a glance where a Tier's expression had to be run.
**Revisit if:** people need a per-Profile choice that is not about quality, such as a kept language.

### Revision ranks directly; Rules only accept or reject
**Chose:** Decide and `release_explain` rank by the parsed Revision among Releases equal on Level, on target, distance and size; a Rule's Decision is a Verdict and a reason, no score.
**Over:** a `revision` Rule adding 10 per revision to a score summed across the chain.
**Because:** once Profiles left scoring the revision was the only Rule that scored, so every other Release read "score 0" and the number explained nothing. Naming the ranking says why a Release won.
**Revisit if:** a ranking needs weights; each is its own rung of `Rank`, never a sum.

### A PROPER does not replace a file of its Level
**Chose:** a PROPER or REPACK only ranks Releases; it never replaces a file already placed. Nor do seeders or the Tracker.
**Over:** a revision upgrade within the Level.
**Because:** only a higher Level, or on target where the file is not, is better, so the rule stays one a person can predict.
**Revisit if:** broken first releases that a REPACK fixes are common in practice.

### The chain runs every Rule, even after a reject
**Chose:** `ChainDecision::of` asks every Rule in `RULE_CHAIN`; one reject rejects.
**Over:** stopping at the first reject.
**Because:** Decide and `release_explain` show every verdict and give the same answer.
**Revisit if:** a Rule costly enough to make deciding a long Release list slow joins the chain.

### Size is per hour of running time and comes from bytes, never the name
**Chose:** a Level measures a Release's bytes over the running time of the Parts it holds, and a media file's over the Parts its file holds.
**Over:** the whole Release's size; a size per Part.
**Because:** one range then fits a film, an episode and a season pack, and a three-hour film as well as a 90-minute one.

### A placed file is measured as its Release was
**Chose:** a media file a Job placed is measured by its share of the size its Release was judged at (`judged_bytes`); an adopted file by its own bytes. An unread video is placed only if its own bytes meet a Level: its share would only repeat Decide's check.
**Over:** the file's own bytes, which left a file whose torrent held a sample below the Level that took it, meeting none and never replaced (#873), or off target and fetched again; the Release judged on the files it will place, which a Listing seldom gives before the fetch.
**Because:** the Release and its file then meet the same Level, and a Profile change judges both alike.
**Revisit if:** Releases are judged on their files' sizes before the fetch.

### A file that meets no Level is below every Level
**Chose:** a media file that meets no Level of its Profile, by resolution or by size, is upgraded like a file below the top Level: an open Want searches for it and takes a Release of any Level, a done one takes any Level from a Feed. A Release that meets no Level is still never taken.
**Over:** keeping such a file and never replacing it.
**Because:** a product decision. A file the scan adopted under a plain name may be a remux over a Level's max, and replacing deletes it; a person who wants it kept sets the Title to never upgrade.
**Revisit if:** quality is probed from the media rather than read from the name.

### External ids outrank the name
**Chose:** `title_match` compares the Release's External ids with the Title's first: one id that differs refuses, one that agrees accepts with no name or year check. Without a shared id, the name must equal the Title's or an alias.
**Over:** requiring the name as well; ignoring the ids.
**Because:** an id is what the Tracker knows about the Release, which a name cannot say: it ties a romaji or foreign name to the Title and refuses a different show of the same name. A disagreement wins because a wrong grab costs a download.
**Revisit if:** Trackers attach wrong ids often enough to refuse good Releases.

### A bracketed year or country is optional in a release name
**Chose:** a Title the source names "Copper Street (US)" or "Copper Street (2021)" takes `Copper.Street`, `Copper.Street.US` and `Copper.Street.2021`; a year or country the release does give must be the Title's. Searches send the name without it.
**Over:** requiring the qualifier, as the source writes it.
**Because:** release names leave the country out for the better-known show and write a year as a bare word, so the qualified name finds and accepts nothing. A bare `Copper.Street` may be the other country's show; ids, when the Tracker sends them, still refuse it, and so does the next entry when both shows are known.
**Revisit if:** bare names grab the wrong country's show often enough to cost downloads.

### A Release that fits two known Titles is taken for neither
**Chose:** `title_match` settles which Title a Release is in this order: an id the Tracker gives, then the year or country in its name. A Release that still fits another known Title of the same Kind by name and year is refused for each: "fits 2 films of this name". Removed Titles do not count. A Title with no year contests only a Release that names none: an unmatched ask would otherwise block every Release of its same-named Titles. And a Job refuses a Download another Title's Job placed from (`other_title`). While that Job still runs with it, this one waits at Fetch: it is put off.
**Over:** taking it for each Want, which placed one video as both films (#1459); settling it by running time at Verify or by publish date.
**Because:** a wrong film placed in silence is the worst choosing fault, and both Wants then read done. Running time cannot settle it: Verify refuses only a file under half the listed running time, so a 2-hour film passes as a 137-minute one, and a remake often runs as long as the original. Publish date cannot either: a Title keeps only a year, and a Feed's Releases are all new. The fetch check is the second line: two Releases naming different years can carry one torrent, and the client answers both adds with one Download. A running holder only puts the Release off, because a Refusal is for good and that Job may yet refuse the Download as the wrong film (#1528).
**Revisit if:** Trackers often strip the year of films that have a known same-named Title, so they are never taken.

### Dub-only keeps the Title's own language and English
**Chose:** `reject_dub_only` keeps `original`, `english` and the Title's own language (#1449). The own language is any Language word among the Title's Tags; the Classifier tags it from the metadata's original language. A regional variant counts as its language: `PT-BR` for a `portuguese` film. Without such a Tag, a lone non-English language is a dub.
**Over:** a new stored field for the original language; reading ISO codes among the Tags.
**Because:** a matched Title already carries the Tag, so the store needs no new field. Country Tags are ISO codes (`de`), so a code Tag would read Germany as German. With no original language known, a lone language tag is far more often a dub than an original.
**Revisit if:** a person's added language Tag lets a dub through, or a foreign film without a language Tag goes unfilled.

### `MULTi` and `DUAL` mean the original is there
**Chose:** the parser reads `MULTi`, `DUAL` and `Dual-Audio` as `original`, so `MULTi.VFF` passes `reject_dub_only` (#1137).
**Over:** reading only the languages a name spells out.
**Because:** scene naming writes `MULTi` for several audio tracks, which almost always include the original, and often names only the dub beside it.
**Revisit if:** a `MULTi` release with only dubs gets taken.

### A lone `HUN` keeps the original in HD only
**Chose:** a name whose only language tag is `HUN` or `Hungarian`, at 720p or above, also reads as `original`. Below 720p, with no resolution, or tagged `HUNDUB`, it stays a dub (#1374).
**Over:** reading the audio from the Tracker; taking every lone `HUN` as a dub.
**Because:** Tracker Three's `_hun` category says nothing of the original, and only the uploader's text or the NFO (one more request per Release) does. Its upload rules ask HD Hungarian films to carry the original as a second track. In NFOs checked, HD films named `HUN` alone carried English too; one SD rip carried Hungarian only.
**Revisit if:** an HD release named `HUN` alone gets taken with Hungarian audio only.

### Built-in Profiles are embedded; Config wins
**Chose:** `4k-preferred`, `4k`, `4k-bluray`, `1080p` and `any` as YAML compiled into the binary, used when Config has no Profile with that id.
**Over:** writing them into `config/profiles/` on first start.
**Because:** nothing on disk to migrate when they improve, and an operator's file of the same id replaces one without a merge.
**Revisit if:** agents need to list built-in Profiles through `config_list`.

### `any` takes the largest and keeps it
**Chose:** `any` is one Level of any resolution, 0 to 200 GB/h, aimed at 1000: the closest to that target is the largest on offer. A target past the max leaves nothing on target, and a Level that can hold nothing on target wants nothing better, so a held file is neither replaced nor searched for again, unless it is a cam. Leaving the target out does the same (#1005).
**Over:** Levels per resolution, which replace a file once a higher one appears.
**Because:** a film added by name alone should get the best on offer (#311), and a person who asked for "any" did not ask for upgrades. A Release of unknown size is refused under it, as under any Level with a range.
**Revisit if:** people expect `any` to upgrade, or Releases without a size are common.

### The built-in Levels
**Chose:** `4k-preferred`: 2160p 4 to 45 GB/h aimed at 9, then 1080p 1.8 to 10 aimed at 5. `4k`: its 2160p Level alone, so nothing below 4K is taken. `4k-bluray`: 2160p 11 to 28 aimed at 16. `1080p`: 1080p 1.8 to 10 aimed at 5, then 720p 0.7 to 8 aimed at 2.
**Because:** 4K web is about 9 GB/h and a 4K remux about 32 (#329), so `4k-preferred` aims at web and still takes a remux when that is all there is; `4k-bluray` keeps about its old range, 22 to 56 GB for a two-hour film. 1080p web episodes run 1.8 to 6 GB/h (5th to 95th percentile): a floor of 2.5 refuses a third of them, leaving `1080p` to take 720p and `4k-preferred` to wait for 4K. A target of 5 leans toward a Blu-ray encode where both are out.
**Revisit if:** the sizes of releases taken drift from these.

### A Level an earlier one covers is warned of
**Chose:** `profile_check` warns of a Level that an earlier one takes everything from: the same resolution, or `any`, and a range around it.
**Over:** refusing such a Profile.
**Because:** it is legal, only surprising: the later Level is never met.
