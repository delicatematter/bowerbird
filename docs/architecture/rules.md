# Rules

### A Profile is Levels, nothing else
**Chose:** a Profile lists Levels best first, each a resolution with a size range and a target in GB per hour of running time, plus `tolerance`; [choosing.md](choosing.md) has the rule and why. Title match, seeders, dubs, hardcoded subs and Refusals are a fixed rule chain outside the Profile; within a Level, on target, distance from it, size, a higher Revision (PROPER, REPACK) and then the tie-breaks in engine.md pick.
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
**Because:** only a higher Level, or a score at least the upgrade threshold (`scoring`) higher, is better, so the rule stays one a person can predict.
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
**Because:** a product decision. A file the scan adopted under a plain name may be a remux over a Level's max, and replacing deletes it; a person who wants it kept sets the Title to Locked.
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
**Chose:** `title_match` settles which Title a Release is in this order: an id the Tracker gives, then the year or country in its name. A Release that still fits another known Title of the same Kind by name and year is refused for each by the Rule `same_named`: "fits 2 films of this name". A pick overrules `same_named`, never `title_match`: it names the Title (#1564). A pick of a Release another Title's running Job has chosen is refused at once (`job::other_title_running`). Removed Titles do not count. A Title with no year contests only a Release that names none: an unmatched ask would otherwise block every Release of its same-named Titles. And a Job refuses a Download another Title's Job placed from (`other_title`). While that Job still runs with it, this one waits at Fetch: it is put off.
**Over:** taking it for each Want, which placed one video as both films (#1459); settling it by running time at Verify or by publish date.
**Because:** a wrong film placed in silence is the worst choosing fault, and both Wants then read done. Running time cannot settle it: Verify refuses only a file under half the listed running time, so a 2-hour film passes as a 137-minute one, and a remake often runs as long as the original. Publish date cannot either: a Title keeps only a year, and a Feed's Releases are all new. The fetch check is the second line: two Releases naming different years can carry one torrent, and the client answers both adds with one Download. A running holder only puts the Release off, because a Refusal is for good and that Job may yet refuse the Download as the wrong film (#1528). A wait has an end: the waiting Job judges the Download as its holder would (5.2), and the holder keeps it (#1679). A Job that placed from the Download stores `placed`, which outlives its seeding: a torrent client answers a later add of the same torrent with the same id (#1553). A Failed state does not count by itself, because a Job that placed nothing let go of it.
**Revisit if:** Trackers often strip the year of films that have a known same-named Title, so they are never taken.

### The title Rules read first
**Chose:** Decide reads `title_match` before anything else: another title's Release reads Other Title, whatever its episodes, Refusals or size, and is never a Want's closest. `same_named` reads after the Parts and Refusals and before the Levels (#2021).
**Over:** reading the Levels first, so a wrong show of no Level read Outside the Profile and could be the closest; reading `same_named` first too.
**Because:** a Release of another title says nothing about this one: its quality is no near miss. A pick overrules `same_named`, so reading it before a Refusal would make a refused Release pickable.
**Revisit if:** a pick may ever overrule `title_match`.

### A Release holds every language its name states, and one list says which are taken
**Chose:** the Rule `languages` takes a Release whose language is on `engine.languages` (default `original`). A Release holds every language its name states, and is in the listed one with the most points, else the first (#2049). A name that states none takes its Category's language, when the Adapter gives one (#1781, [indexers.md](indexers.md)). It is in `original` when neither states one, or states the Title's own language Tag. A Category's `not_english` is `original` unless the Title's own languages are all English (#1795, [indexers.md](indexers.md)). That language's points are a row of its score (#3135). A bare `MULTi` or `DUAL` (no language named) is `original` (#2135); beside a named language it adds nothing, except German `ML`, which names English too: `GERMAN.ML` holds German and English. A Title with no language Tag has no own language, so a Release that states `ENGLISH` is English, not `original`. A regional variant counts as its language: `PT-BR` for a `portuguese` film (#1449). In a show's name, the languages start at its first quality, source or codec word, together with the run of language and tag words just before it. The episode's own title before them states nothing (#1662). A title that ends in a language word reads as that language, since German scene names put `GERMAN.DL` in that same place.
**Over:** guessing a second track: `MULTi.VFF` or a lone HD `HUN` read as carrying the original too (#1137, #1374); a dual-audio setting; a list per Profile; #1516's first stated language deciding alone, which turned down `HUN.ENG` for an English film.
**Because:** a product decision. Asked whether a name listing the original beside another language counts: "yes when both". A name that names two languages determines both; a `MULTi` beside one determines nothing more, save the German `ML` convention (Radarr reads it the same way). A person who accepts a dub lists its language.
**Revisit if:** a Tracker states its Releases' audio tracks.

### Each language has its own points, for a done Want too
**Chose:** each entry of `engine.languages` is a language with its points, 100 for one added. They are one row of the score, for choosing and replacing alike. A done Want is no exception: a copy replaces its file by the usual upgrade threshold, to a language with more points or fewer.
**Over:** an ordered list with one penalty per place, a penalty for a second language in the name, and a switch, `engine.upgrade_language_when_done`, for done Wants.
**Because:** a product decision. The score alone decides.
**Revisit if:** people want the extra track of a second language kept out again.

### A Check judges a stated language only for a Title
**Chose:** `profile_check` judges a name by the Rules that read it alone, through `release_explain`'s path. Given `title_id`, it reads the stored Title as `release_explain` does, so a language is judged as Pick Release judges it. Without `title_id` or `own_languages`, a name or Category that states a language is not judged by it, nor a plain name when `engine.languages` lacks `original`; the answer says so in `language_judged`. The Profile page's Check has a Title field; left empty, it reads "language not checked", never Taken (#2015, #2439).
**Over:** judging against a Title with no language Tag, which calls an English film's `ENG` Release English and turns it down; assuming an original language, which the Check would then state as if known.
**Because:** a stated language is taken or not by whether it is the film's own, which only the film says. A name that states none is the original of any film. A person asking why a Release was not taken asks about one Title (#2439).
**Revisit if:** a Title's page sends its Releases to the Check.

### `release_explain` given a Title serves Decide's own judging
**Chose:** with `title_id`, the engine runs Decide's `judge` on each Release as a pick of its name would (`bowerbird_engine::decide_of`). Its size per Part, its measure over the stored running time and its comparison come from that; `release_explain` ranks and words the rest. `on_disk_name`, `on_disk`, `running` and a Release's `part_count` are refused beside `title_id`. Its own `published_at` reaches Decide's reading of the name; no Tracker is named on the Release's side (#2541, #2544).
**Over:** reading the held files in the engine and comparing them in `release_explain`, which needed a second copy of Decide's refusals (a pick, Locked, a shared file), its running time and the held file's Tracker, and drifted from it each time Decide changed.
**Because:** one rule has one place. Judging as a pick by name keeps it equal to `release_list` and Pick Release; the Job's step agrees whenever its Job holds the Parts the name gives (#2571 for an other-order season pack).
**Revisit if:** `release_explain` needs a Tracker for the Release, or a Job's own Parts.

### No Profile takes 3D
**Chose:** the parser reads 3D (full, side-by-side, over-under) onto `Quality::three_d`, and the Rule `reject_3d` refuses it under every Profile. A pick still takes it. It reads only after the title; a bare `SBS` or `OU` counts only in capitals and only for a film.
**Over:** a Profile or Level setting to take 3D; reading 3D only as a disc modifier.
**Because:** a 3D Release read as plain was ranked Best and sent to a person who never asked for 3D (#1896). Whether a Profile may opt in is the project's call, so no setting is added. Release names write the tag in capitals; `Fou` is a title word, `Piranha 3D` a title, and `SBS` a TV network.
**Revisit if:** the project wants a Profile to take 3D.

### A disc image is refused at Decide while placement would refuse it
**Chose:** the Rule `reject_disc` refuses a name the parser reads as `Modifier::Disc` while `storage.allow_unchecked_files` is off. It reads that switch through `Candidate::allow_unchecked_files`, and runs before the Level, so a disc of unknown resolution says why. A pick may not overrule it.
**Over:** refusing only at placement; a second setting for Decide.
**Because:** a 2160p disc scored near the top of `4k-bluray`, was fetched, then refused after the download (#2887). Two switches could disagree. The Rule reads the name and placement reads the files, so a disc whose name the parser misses (a BD25 name with x264 in it) is still fetched and then refused at placement.
**Revisit if:** placement learns to read a disc image.

### Names count by language, and an agreeing id still reads the name
**Chose:** a source's alternative titles and translations are stored with their language (`Title::language_names`; TMDB's alternative titles by their country's languages) in every language, and `title_match` counts one only in the Title's own language, one on `engine.languages`, or English (#2916). An agreeing Tracker id is refused when `names_the_title` finds no loose match: the same words in any order as a whole name or one part split at a colon or dash, or a whole name inside the Release's.
**Over:** keeping only the operator's languages at fetch; a fuzzy score; refusing a Release only when it names another known Title.
**Because:** the relay gives every install the same answer, so the filter can only run at match. A score has no line the operator can read. Another known Title cannot stop a film the library never asked for. A name with no language, and a Title whose own language is unknown, count as before, so a stored Title or a source with no tags loses nothing.
**Revisit if:** a Tracker's own-language names are refused with an agreeing id; none was in a check over many Releases.

### A pack of extras holds no episode
**Chose:** the show parser sets `extras` when a name numbers no episode and the words after its season start with an extras word (`EXTRAS`, `Bonus`, `Featurettes`, `Special Features`, `Behind the Scenes`, `Making Of`, `Deleted Scenes`). Such a Release is no season pack, and the Rule `reject_extras` refuses it under every Profile.
**Over:** the word anywhere in the name; leaving it to a Level's size floor.
**Because:** `S08.EXTRAS` read as all of season 8, and a Profile with no floor took it (#2358). `S01-S05 + Extras` and `S01 incl Extras` hold the episodes too, a show's own name may hold the word, and an episode may be named `Bonus`.
**Revisit if:** recorded names show another extras word after a season.

### Setup saves the shipped Profiles once; then each is a Profile like any other
**Chose:** `2160p-lossless`, `2160p-compressed`, `1080p-lossless`, `1080p-compressed` and `any` are YAML in the binary. The first start writes them into `config/profiles/`, then a `.set-up` mark there. No later start reads them; `profile_list` serves them as `shipped`, for Add Profile to start from.
**Over:** Profiles that live in the binary, with a Config item over one of the same id (what ran before); writing any that is missing at each start; a Reset to the shipped numbers.
**Because:** a product decision. One that lived in the binary could be neither renamed nor removed. Without the mark a removed one would come back. A Reset needs the shipped numbers served again, for some Profiles and not others.
**Revisit if:** people ask for the shipped numbers back, or an improved one should reach installs already set up.

### An older install is set up at its first start
**Chose:** an install with a user, a Title or a saved Profile is older. What is saved stays as written, and `4k-web`, `4k-bluray`, `1080p-web`, `1080p-bluray` and `any`, which older builds held, are added when not saved yet. The new names are not: Add Profile offers them, and Organize moves Titles. `1080p` becomes `1080p-web`: its file, every Title, user and queued Task on it, and the Library. When a `1080p-web` is saved already, nothing moves. `1080p` in that case, and `4k` always, is written as it was if a Title, a user's default or the Library names it. The mark is written last and every step can run twice, so the next start finishes one that crashed.
**Over:** moving Titles on `4k` to the nearest Profile; dropping `4k` where it is used; saving the new names beside the old, or moving `4k-web` to `2160p-compressed`.
**Because:** a product decision. Another Profile would change what a Title downloads, and a Title on a missing one fails at Decide.
**Revisit if:** no install of an older build is left.

### `any` takes the largest and keeps it
**Chose:** `any` is one Level of any resolution, 0 to 200 GB/h, with no target: the largest on offer wins (#1005). A Level that can hold nothing on target wants nothing better, so a held file is neither replaced nor searched for again, unless it is a cam.
**Over:** Levels per resolution, which replace a file once a higher one appears.
**Because:** a film added by name alone should get the best on offer (#311), and a person who asked for "any" did not ask for upgrades. A Release of unknown size is refused under it, as under any Level with a range.
**Revisit if:** people expect `any` to upgrade, or Releases without a size are common.

### The shipped Levels
**Chose:** in GB/h, min, target and max:

| Level | min | target | max | in |
|---|---|---|---|---|
| 2160p lossless | 20 | 40 | 70 | `2160p-lossless` |
| 2160p compressed | 3 | 9 | 23 | `2160p-compressed` |
| 1080p lossless | 7 | 20 | 30 | `1080p-lossless` |
| 1080p compressed | 0.8 | 3.3 | 12 | `1080p-compressed` |

`any` takes 0 to 200 with no target. The 2160p Levels prefer HDR.
Each Profile has that one Level.
**Over:** lower Levels under it by default. Setup asks instead.
**Because:** the ranges come from 27,497 real releases and published disc bitrates. A product decision.
**Revisit if:** the sizes of releases taken drift from these.

### Setup asks which Profiles take the resolution below
**Chose:** the first start writes each Profile with its own Level. `onboarding_profiles` adds the Levels in `profiles/lower/` to the ones allowed, or takes them off again, only while the Profile is as setup wrote it. In GB/h, min, target and max: `2160p-compressed` gets 1080p of both kinds, 0.8, 20 and 30; `2160p-lossless` gets 2160p compressed, 3, 9 and 23, then 1080p lossless, 7, 20 and 30; `1080p-lossless` gets 1080p compressed, 0.8, 3.3 and 12, then 720p, 0.6, 1.7 and 6; `1080p-compressed` gets that 720p.
**Over:** waiting for the answers before any Profile is written, which leaves an install nobody walks through setup with none; asking again after an edit.
**Because:** a product decision. The 1080p range runs from the compressed min to the lossless max. Its target is the lossless one. The 720p min and target are the 5th percentile and the median of 5,190 real 720p releases, 0.56 and 1.65 GB/h, 95% of them under 4.1. The max is near Radarr's default for 720p, 100 MB a minute or 6.3 GB/h (Sonarr's is 130, 8.2). Both prefer 95 MB a minute, 6 GB/h, at every resolution, which fewer than 5% of 720p releases reach.
**Revisit if:** people miss the choice at setup and edit Levels to get it.

### Lossless is read from the name
**Chose:** `Level.compression`: `lossless` takes the parser's `remux` and `disc`, `compressed` all else, and a Level without it both. A name that states no source is compressed. A held file goes by the name it is recognized by.
**Over:** size alone; every `UHD BluRay` as lossless.
**Because:** a product decision. 18% of 1080p remuxes are under 10 GB/h, the size of an encode. Most names with `UHD BluRay` and no more are encodes.
**Revisit if:** remuxes are often listed without saying so.

### A Level an earlier one covers is warned of
**Chose:** `profile_check` warns of a Level that an earlier one takes everything from: the same resolution, or `any`, and a range around it.
**Over:** refusing such a Profile.
**Because:** it is legal, only surprising: the later Level is never met.

### A language beside a subtitle word is not the audio
**Chose:** a language word next to `sub`, `subs`, `subbed` or `subtitles` names no audio (`ENG.SUB`, `SUBS.ENG`). The word before `Multi-Sub` or `Dual.Sub` is still the audio. A dub word (`HUNDUB`, `2xUkr`) stays audio beside one. `Subbed` alone stays hardcoded subtitles.
**Over:** the issue's reading of `Ger Ita Multi Subs` as subtitle languages; reading `ESP.Subbed` as a soft subtitle.
**Because:** `FRENCH.Multi-Subs` is a French dub with many subtitles, and the two names differ only in how many languages lead. Scene rules and Radarr read `SUBBED` as burned in (#1663).
**Revisit if:** recorded names show a list of languages before `Multi Subs` is common.

### A why is a Comparison, its line the refused step's reason
**Chose:** `Upgrade` returns a `Comparison` (a `ComparisonReason` constant and both sides' facts); a refused Release's step reason is its line, an accepted one's reason drops the `better: …` part. Compare reads `detail.compared`; a step stored before #2488 serves none.
**Over:** keeping the sentence beside the data, or rewriting stored steps.
**Because:** one wording only (#2488), and the store stays frozen: Compare reads a week back, so an old step's sentence ages out. Its stored text still reads in `job_get`.
**Revisit if:** a reader needs an old step's comparison.

### Episodes read as one comparison over a held size range
**Chose:** a pack's Parts group on every fact but the held size per hour unless the size decided; the group serves the smallest and largest.
**Over:** a line per episode, or one episode's size for all.
**Because:** files of one season differ by a few hundred MB; exact keys leave a line per episode.
**Revisit if:** another fact varies file to file the same way.
