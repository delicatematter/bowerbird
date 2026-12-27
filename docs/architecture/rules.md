# Rules

This doc says why each check on a Release exists, and why the shipped Profiles have the sizes they have. Read it before you add or change a Rule, the reading of a name, a shipped Profile, or what `release_explain` and `profile_check` answer. Without it, a new check easily refuses good Releases, or lets a wrong film through. How the score picks among the Releases that pass is in [choosing.md](choosing.md).

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../diagrams/rules-dark.svg">
  <img src="../diagrams/rules-light.svg" alt="The order Decide reads a Release: right Title and no extras, the wanted episodes, no earlier Refusal, one Title of this name, no disc image, a Level, the other Rules, and better than the held file. The first check it fails is the reason shown. A pick overrules the same-name check, the Level, the other Rules and the comparison. Of earlier Refusals it takes only a Blocked or Unsure one.">
</picture>

Three things judge a Release. The Rules are fixed and the same for every Profile. The Profile's Levels say which quality and size are wanted. The held file decides if a Release is an improvement. Every Rule runs even after one fails, so the record holds every verdict. The order only decides which reason is shown. A person's pick overrules some of the checks and never the others ([choosing.md](choosing.md#what-a-pick-overrules)).

## The chain

### A Profile is Levels, nothing else
**Chose:** a Profile lists Levels, best first, plus `tolerance`. A Level is a resolution with a size range and a target in GB per hour of running time. Title match, seeders, dubs, hardcoded subtitles and Refusals are a fixed chain outside the Profile.
**Over:** Tiers of scripted conditions over `quality` with a Cutoff, as it once was; score tables, quality bounds, a quality ladder and size rules in every Profile.
**Because:** a person reads a Profile and predicts what it fetches and what replaces what (BEHAVIORS.md 2.2 to 2.6). Hidden scores could not be predicted. A ladder made every small step an upgrade. A Level reads at a glance where a Tier's expression had to be run.
**Revisit if:** people need a choice per Profile that is not about quality, such as a kept language.

### The chain runs every Rule, even after a reject
**Chose:** `ChainDecision::of` asks every Rule in `RULE_CHAIN`; one reject rejects.
**Over:** stopping at the first reject.
**Because:** Decide and `release_explain` show every verdict and give the same answer.
**Revisit if:** a Rule slow enough to delay a long Release list joins the chain.

### The title Rules read first
**Chose:** Decide reads `title_match` and `reject_extras` before anything else. Another Title's Release reads Other Title, whatever its episodes, Refusals or size, and is never a Want's closest. `same_named` and `reject_disc` read after the Parts and Refusals and before the Levels.
**Over:** reading the Levels first, so a wrong show of no Level read Outside the Profile and could be the closest; reading `same_named` first too.
**Because:** a Release of another Title says nothing about this one, so its quality is no near miss. A pick overrules `same_named`, so reading it before a Refusal would make a refused Release pickable.
**Revisit if:** a pick may ever overrule `title_match`.

### A Rule accepts or rejects; it gives no score
**Chose:** a Rule's Decision is a Verdict and a reason. The parsed Revision ranks Releases equal on score and size.
**Over:** a `revision` Rule adding 10 per revision to a score summed across the chain.
**Because:** revision was the only Rule that scored, so every other Release read "score 0", which explained nothing.

### A PROPER does not replace a file of its Level
**Chose:** a PROPER or REPACK only ranks Releases. It never replaces a placed file. Nor do seeders.
**Over:** a revision upgrade within the Level.
**Because:** only a higher score replaces a file (`scoring`), so a person can predict it.
**Revisit if:** broken first Releases that a REPACK fixes are common.

## The right film or show

### An id outranks the name
**Chose:** `title_match` compares the Release's External ids with the Title's first.
- One shared id is enough, even when another differs.
- When the ids both carry only differ, the Release is refused.
- With no id on both, the name must equal the Title's or a counted alias, and the year must be one the Title has.

**Over:** requiring the exact name as well; ignoring the ids.
**Because:** an id is what the Tracker knows about the Release, which a name cannot say. It ties a romaji or foreign name to the Title and refuses a different show of the same name. A wrong grab costs a download.
**Revisit if:** Trackers attach wrong ids often enough to refuse good Releases.

### An agreeing id still reads the name
**Chose:** a Release with an agreeing id is refused when its name is none of the Title's, read loosely (`names_the_title`, `matching.refuse_unrelated_name`). It passes when it has the same words in any order as a whole name, or as one part split at a colon or dash, or when it holds a whole name.
**Over:** a fuzzy score; refusing only a name of another known Title.
**Because:** Trackers have tagged one film with another's id. A fuzzy score has no line a person can read. Another known Title cannot stop a film the library never asked for.
**Revisit if:** Trackers' own-language names are refused beside an agreeing id. In a check over many Releases with an agreeing id, none was.

### Alternative names count by language
**Chose:** a source's alternative titles and translations are stored in every language, each with its language (`Title::language_names`; TMDB's alternative titles by their country's languages). `title_match` counts one only in the Title's own language, one on `engine.languages`, or English (`matching.refuse_names_in_other_languages`). A film named by an alias alone, with no id, must also name its year.
**Over:** keeping only the listed languages at fetch.
**Because:** the relay gives every install the same answer, so the filter can only run at match. One wrong alias at a source would otherwise let another film through. A name with no language, and every name of a Title whose own language is unknown, still count, so a source with no tags loses nothing.

### A bracketed year or country is optional in a release name
**Chose:** a Title the source names "Copper Street (US)" or "Copper Street (2021)" takes `Copper.Street`, `Copper.Street.US` and `Copper.Street.2021`. A year or country the Release does give must be the Title's. Searches send the name without it.
**Over:** requiring the qualifier as the source writes it.
**Because:** release names leave the country out for the better-known show and write a year as a bare word, so the qualified name finds and accepts nothing. A bare `Copper.Street` may be the other country's show. An id still refuses it, and so does the next entry when both shows are known.
**Revisit if:** bare names take the wrong country's show often enough to cost downloads.

### A Release that fits two known Titles is taken for neither
**Chose:**
- An id the Tracker gives settles which Title a Release is, then the year or country in its name.
- A Release that still fits another known Title of the same Kind is refused for each by `same_named`: "fits 2 films of this name".
- Removed Titles do not count. A Title with no year contests only a Release that names none, or an unmatched ask would block every Release of its same-named Titles.
- A pick overrules `same_named`, never `title_match`: it names the Title. A pick of a Release another Title's running Job has chosen is refused at once (`job::other_title_running`).
- At Fetch, a Job refuses a Download another Title's Job placed from (`other_title`). While that Job still runs with it, this one waits.

**Over:** taking it for each Want, which placed one video as both films; settling it by running time at Verify, or by publish date.
**Because:** a wrong film placed unseen is the worst choosing fault, and both Wants then read done. Running time cannot settle it: Verify refuses only a file under half the listed time, and a remake often runs as long as the original. Publish date cannot either: a Title keeps only a year, and a Feed's Releases are all new.
**Revisit if:** Trackers often strip the year of films that share a name, so they are never taken.

### One Download is never placed as two Titles
**Chose:** the check at Fetch above is a second line, since two Releases naming different years can carry one torrent, and the client answers both adds with one Download.
- A running holder only puts this Job off. A Refusal is for good, and that Job may yet refuse the Download as the wrong film.
- The wait ends: the waiting Job judges the Download as its holder would (5.2), and the holder keeps it.
- A Job that placed from the Download stores `placed`, which outlasts its seeding. A torrent client answers a later add of the same torrent with the same id.
- A Failed state does not count by itself: a Job that placed nothing let go of the Download.

**Over:** checking only the names.
**Because:** the names can differ while the video is the same.

### A pack of extras holds no episode
**Chose:** the show parser sets `extras` when a name numbers no episode and the words after its season start with an extras word (`EXTRAS`, `Bonus`, `Featurettes`, `Special Features`, `Behind the Scenes`, `Making Of`, `Deleted Scenes`). Such a Release is no season pack, and `reject_extras` refuses it.
**Over:** the word anywhere in the name; leaving it to a Level's size floor.
**Because:** `S08.EXTRAS` read as all of season 8, and a Profile with no floor took it. `S01-S05 + Extras` and `S01 incl Extras` hold the episodes too. A show's own name may hold the word, and an episode may be named `Bonus`.
**Revisit if:** recorded names show another extras word after a season.

## Language

### A Release holds every language its name states, and one list says which are taken
**Chose:** the Rule `languages` takes a Release that holds a language on `engine.languages` (default `original`). It counts as the listed one with the most points, else as its first. Its points are a row of its score. How a name is read:

| The name | Reads as |
|---|---|
| states no language | its Category's language when the Adapter gives one ([indexers.md](indexers.md)), else `original` |
| states the Title's own language Tag | `original` |
| states `ENGLISH`, and the Title has no language Tag | English, not `original`: such a Title has no own language |
| bare `MULTi` or `DUAL` | `original`; beside a named language it adds nothing |
| German `ML`, as in `GERMAN.ML` | German and English |
| a regional variant, `PT-BR` for a `portuguese` film | its language |

- A Category's `not_english` is `original` unless the Title's own languages are all English.
- In a show's name, the languages start at its first quality, source or codec word, together with the run of language and tag words just before it. The episode's own title before them states nothing. A title that ends in a language word reads as that language, since German scene names put `GERMAN.DL` in that same place.

**Over:** guessing a second track, so `MULTi.VFF` or a lone HD `HUN` carried the original too; a dual-audio setting; a list per Profile; the first stated language alone, which turned down `HUN.ENG` for an English film.
**Because:** a name that states only a dub language rarely holds the original too. A name that states two languages settles both. A `MULTi` beside one settles nothing more, except the German `ML` convention, which Radarr reads the same way. A person who accepts a dub lists its language.
**Revisit if:** a Tracker states its Releases' audio tracks.

### Each language has its own points, for a done Want too
**Chose:** each entry of `engine.languages` is a language with its points, 100 for one added. They are one row of the score, for choosing and replacing alike. The usual upgrade threshold decides for a done Want too, even when the better copy's language has fewer points.
**Over:** an ordered list with a penalty per place; a penalty for a second language in the name; a switch for done Wants (`engine.upgrade_language_when_done`).
**Because:** one number per language says the preference, and the score already weighs it against everything else.
**Revisit if:** people want the extra track of a second language kept out again.

### A language beside a subtitle word is not the audio
**Chose:** a language word next to `sub`, `subs`, `subbed` or `subtitles` names no audio (`ENG.SUB`, `SUBS.ENG`). The word before `Multi-Sub` or `Dual.Sub` is still the audio. A dub word (`HUNDUB`, `2xUkr`) stays audio beside one. `Subbed` alone stays hardcoded subtitles.
**Over:** reading `Ger Ita Multi Subs` as subtitle languages; reading `ESP.Subbed` as a soft subtitle.
**Because:** `FRENCH.Multi-Subs` is a French dub with many subtitles, and the two names differ only in how many languages lead. Scene rules and Radarr read `SUBBED` as burned in.
**Revisit if:** recorded names show a list of languages before `Multi Subs` is common.

## Formats

### No Profile takes 3D
**Chose:** the parser reads 3D (full, side-by-side, over-under) onto `Quality::three_d`, and `reject_3d` refuses it under every Profile. A pick still takes it. It is read only after the title. A bare `SBS` or `OU` counts only in capitals and only for a film.
**Over:** a Profile or Level setting to take 3D; reading 3D only as a disc modifier.
**Because:** a 3D Release read as plain was ranked Best for a person who never asked for 3D. Release names write the tag in capitals: `Fou` is a title word, `Piranha 3D` a title, and `SBS` a TV network.
**Revisit if:** people ask for a Profile that takes 3D.

### A disc image is refused at Decide while placement would refuse it
**Chose:** `reject_disc` refuses a name read as `Modifier::Disc` while `storage.allow_unchecked_files` is off. It runs before the Level, so a disc of unknown resolution says why. A pick may not overrule it.
**Over:** refusing only at placement; a second setting for Decide.
**Because:** a 2160p disc scored near the top, was downloaded, and was then refused. Two switches could disagree. The Rule reads the name and placement reads the files, so a disc whose name hides it (a BD25 name with x264 in it) is still downloaded and refused at placement.
**Revisit if:** placement learns to read a disc image.

## Levels and sizes

### Size is per hour of running time and comes from bytes, never the name
**Chose:** a Level measures a Release's bytes over the running time of the Parts it holds, and a media file's over the Parts its file holds.
**Over:** the whole Release's size; a size per Part.
**Because:** one range then fits a film, an episode and a season pack, and a three-hour film as well as a 90-minute one.

### A placed file is measured as its Release was
**Chose:** a media file a Job placed is measured by its share of the size its Release was judged at (`judged_bytes`), an adopted file by its own bytes. An unread video is placed only if its own bytes meet a Level: its share would only repeat Decide's check.
**Over:** the file's own bytes. A file whose torrent also held a sample then met no Level and was never replaced, or was off target and downloaded again.
**Because:** the Release and its file then meet the same Level, and a Profile change judges both alike.
**Revisit if:** Releases are judged on their files' sizes before the download, which a Listing seldom gives.

### A held file over a max keeps its Level, and one that takes none is below every Level
**Chose:** a held file that meets no Level takes the first of its resolution whose min it meets, whatever that Level's max and compression. The score then decides, with its size off target. One that takes none even so, by resolution or under every min, is below every Level. It is upgraded like one below the top Level. An open Want searches for it and takes a Release of any Level. A done Want takes any Level from a Feed. A Release that meets no Level is still never taken.
**Over:** no Level for a file over the max, which let a 1080p Release replace a 2160p file with no score compared; a rule that a lower resolution never replaces a higher one, an exception to the score; storing the Level a file was taken at, which a change to the Profile makes wrong.
**Because:** a file larger than its Level allows is a size mismatch, not a worse file, and tuning a max must not open the Library to any Release. An open Want still moves a file below every Level toward its target.
The cost: a compressed file over the min of a lossless Level counts as that Level, so its size, not its name, ranks it.
**Revisit if:** the quality of every adopted file is read from the media.

### Lossless is read from the name
**Chose:** with `Level.compression`, `lossless` takes the parser's `remux` and `disc`, and `compressed` all else. A Level without it takes both. A name that states no source is compressed. A held file goes by the name it is recognized by, or by its size: one of a Level's resolution within `tolerance` of that Level's target meets it, and one that meets no Level goes by resolution and min alone.
**Over:** size alone; every `UHD BluRay` as lossless.
**Because:** 18% of 1080p remuxes are under 10 GB/h, the size of an encode. Most names with `UHD BluRay` and no more are encodes.
A held file is on disk, so its size can stand in for a name that says nothing (on the owner's word).
**Revisit if:** remuxes are often listed without saying so.

### A Level an earlier one covers is warned of
**Chose:** `profile_check` warns of a Level that an earlier one takes everything from: the same resolution, or `any`, and a range around it.
**Over:** refusing such a Profile.
**Because:** it is legal, only surprising: the later Level is never met.

## The shipped Profiles

### The shipped Levels
**Chose:** one Level in each Profile, in GB/h. The 2160p Levels prefer HDR.

| Level | min | target | max | in |
|---|---|---|---|---|
| 2160p lossless | 20 | 40 | 70 | `2160p-lossless` |
| 2160p compressed | 3 | 9 | 23 | `2160p-compressed` |
| 1080p lossless | 7 | 20 | 30 | `1080p-lossless` |
| 1080p compressed | 0.8 | 3.3 | 12 | `1080p-compressed` |

`any` takes 0 to 200 of any resolution, with no target.
**Over:** lower Levels under it by default. Setup asks instead.
**Because:** the ranges come from 27,497 real Releases and published disc bitrates. The lossless targets and maxes are set by choice inside what those show.
**Revisit if:** the sizes of Releases taken drift from these.

### `any` takes the largest and does not search again
**Chose:** `any` is one Level with no target, so the largest on offer wins. A held file is not searched for again, unless it is a cam. A larger copy scores no more, so size never replaces it. Only a copy that scores the upgrade threshold more on another row, such as one that is no upscale, replaces it.
**Over:** a Level per resolution, which replaces a file once a higher one appears.
**Because:** a film added by name alone should get the best on offer, and a person who asked for "any" did not ask for upgrades. A Release of unknown size is refused, as under any Level with a range.
**Revisit if:** people expect `any` to upgrade, or Releases without a size are common.

### Setup saves the shipped Profiles once; then each is a Profile like any other
**Chose:** the shipped Profiles are YAML in the binary. The first start writes them into `config/profiles/`, then a `.set-up` mark there. No later start reads them. `profile_list` serves them as `shipped`, for Add Profile to start from.
**Over:** Profiles that live in the binary with a Config item over one of the same id; writing any that is missing at each start; a Reset to the shipped numbers.
**Because:** a Profile that lives in the binary can be neither renamed nor removed. Without the mark a removed one would come back. A Reset would need the shipped numbers served for some Profiles and not others.
**Revisit if:** people ask for the shipped numbers back, or an improved one should reach installs already set up.

### A shipped Profile also takes the resolution below
**Chose:** the first start writes each Profile with its own Level and the Levels in `profiles/lower/` under it. Setup asks nothing about it: a person edits Levels in the Tuner. In GB/h, min, target and max:

| Profile | Gets |
|---|---|
| `2160p-compressed` | 1080p of both kinds: 0.8, 20 and 30 |
| `2160p-lossless` | 2160p compressed: 3, 9 and 23; then 1080p lossless: 7, 20 and 30 |
| `1080p-lossless` | 1080p compressed: 0.8, 3.3 and 12; then 720p: 0.6, 1.7 and 6 |
| `1080p-compressed` | 720p: 0.6, 1.7 and 6 |

**Over:** a setup step that asks about each Profile.
**Because:** setup asks for as little as it can. A new person has something to watch sooner, and it is replaced once the better one is out. Under a 2160p Profile, a lossless 1080p copy is worth more than a compressed one, so the 1080p range of both kinds runs from the compressed min to the lossless max and aims at the lossless target. The 720p min and target are the 5th percentile and the median of 5,190 real 720p Releases, 0.56 and 1.65 GB/h; 95% are under 4.1. The 720p max is near Radarr's default, 100 MB a minute or 6.3 GB/h (Sonarr's is 130, 8.2). Both prefer 95 MB a minute, 6 GB/h, at every resolution, which fewer than 5% of 720p Releases reach.
**Revisit if:** many people take the lower Levels off.

### An older install is set up at its first start
**Chose:** an install with a user, a Title or a saved Profile is older. What is saved stays as written.
- `4k-web`, `4k-bluray`, `1080p-web`, `1080p-bluray` and `any`, which older builds held, are added when not saved yet. The new names are not: Add Profile offers them, and Organize moves Titles.
- `1080p` becomes `1080p-web`: its file, every Title, user and queued Task on it, and the Library. When a `1080p-web` is saved already, nothing moves.
- `1080p` in that case, and `4k` always, is written as it was if a Title, a user's default or the Library names it.
- The mark is written last and every step can run twice, so the next start finishes one that crashed.

**Over:** moving Titles on `4k` to the nearest Profile; dropping `4k` where it is used; saving the new names beside the old, or moving `4k-web` to `2160p-compressed`.
**Because:** another Profile would change what a Title downloads, and a Title on a missing one fails at Decide.
**Revisit if:** no install of an older build is left.

## Explaining a verdict

### A Check judges a stated language only for a Title
**Chose:** `profile_check` judges a name by the Rules that read it alone, through `release_explain`'s path. Given `title_id`, it reads the stored Title, so a language is judged as Choose judges it. Without `title_id` or `own_languages`, a stated language is not judged, nor a plain name when `engine.languages` lacks `original`; `language_judged` says so. The Profile page's Check has a Title field. Left empty, it reads "language not checked", never Taken.
**Over:** judging against a Title with no language Tag, which turns down an English film's `ENG` Release; assuming an original language, which the Check would then state as if known.
**Because:** a stated language is taken or not by whether it is the film's own, which only the film says.
**Revisit if:** a Title's page sends its Releases to the Check.

### `release_explain` given a Title serves Decide's own judging
**Chose:** with `title_id`, the engine runs Decide's `judge` on each Release as a pick of its name would (`bowerbird_engine::decide_of`). Its size per Part, its measure over the stored running time and its comparison come from that; `release_explain` ranks and words the rest. `on_disk_name`, `on_disk`, `running` and a Release's `part_count` are refused beside `title_id`. A Release's own `published_at` reaches the reading of its name. No Tracker is named on its side.
**Over:** comparing held files in `release_explain`, which needed a second copy of Decide's refusals, running time and held Tracker, and drifted each time Decide changed.
**Because:** one rule has one place. Judging as a pick by name keeps it equal to `title_list_releases` and Choose. The Job's step agrees whenever its Job holds the Parts the name gives, which a season pack of another order may not.
**Revisit if:** `release_explain` needs a Tracker for the Release, or a Job's own Parts.

### A why is a Comparison, its line the refused step's reason
**Chose:** `Upgrade` returns a `Comparison`: a `ComparisonReason` constant and both sides' facts. A refused Release's step reason is its line; an accepted one's reason drops the `better: …` part. Compare reads `detail.compared`. A step stored by an older build serves none.
**Over:** keeping the sentence beside the data; rewriting stored steps.
**Because:** there is one wording only, and stored steps are never rewritten. Compare reads a week back, so an old step's sentence ages out. Its text still reads in `job_get`.
**Revisit if:** a reader needs an old step's comparison.

### Episodes read as one comparison over a held size range
**Chose:** a pack's Parts group on every fact but the held size per hour, unless size decided. The group serves the smallest and largest.
**Over:** a line per episode; one episode's size for all.
**Because:** files of one season differ by a few hundred MB, so exact keys leave a line per episode.
**Revisit if:** another fact varies from file to file the same way.
