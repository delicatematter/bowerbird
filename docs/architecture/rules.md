# Rules

This doc says why each check on a release exists, and why the shipped profiles have the sizes they have. Read it before you add or change a rule, the reading of a name, a shipped profile, or what `release_explain` and `profile_check` answer. Without it, a new check easily refuses good releases, or lets a wrong film through. How the score picks among the releases that pass is in [choosing.md](choosing.md).

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../diagrams/rules-dark.svg">
  <img src="../diagrams/rules-light.svg" alt="The order `decide` reads a release: right title and no extras, the wanted episodes, no earlier refusal, one title of this name, no disc image, a level, the other rules, and better than the held file. The first check it fails is the reason shown. A person's pick overrules the first check, an agent's does not. Every pick overrules the same-name check, the level, the other rules and the comparison. Of earlier refusals it takes only a blocked or unsure one.">
</picture>

Three things judge a release. The rules are fixed and the same for every profile. The profile's levels say which quality and size are wanted. The held file decides if a release is an improvement. Every rule runs even after one fails, so the record holds every verdict. The order only decides which reason is shown. A person's pick overrules some of the checks and never the others ([choosing.md](choosing.md#what-a-pick-overrules)).

## The chain

### A profile is levels, nothing else
**Chose:** a profile lists levels, best first, plus `tolerance`. A level is a resolution with a size range and a target in GB per hour of running time. Title match, seeders, dubs, hardcoded subtitles and refusals are a fixed chain outside the profile.
**Over:** tiers of scripted conditions over `quality` with a cutoff; a free choosing script, predictable only by running it; named presets, which are other numbers in the same settings; score tables, quality bounds, a quality ladder and size rules in every profile.
**Because:** a person reads a profile and predicts what it fetches and what replaces what (BEHAVIORS.md 2.2 to 2.6). Hidden scores could not be predicted. A ladder made every small step an upgrade. A level reads at a glance where a tier's expression had to be run.
**Revisit if:** people need a choice per profile that is not about quality, such as a kept language.

### The chain runs every rule, even after a reject
**Chose:** `ChainDecision::of` asks every rule in `RULE_CHAIN`; one reject rejects.
**Over:** stopping at the first reject.
**Because:** Decide and `release_explain` show every verdict and give the same answer.
**Revisit if:** a rule slow enough to delay a long release list joins the chain.

### The title rules read first
**Chose:** Decide reads `title_match` and `reject_extras` before anything else. Another title's release reads Other title, whatever its episodes, refusals or size, and is never a want's closest. `same_named` and `reject_disc` read after the parts and refusals and before the levels.
**Over:** reading the levels first, so a wrong show of no level read Outside the profile and could be the closest; reading `same_named` first too.
**Because:** a release of another title says nothing about this one, so its quality is no near miss. A pick overrules `same_named`, so reading it before a refusal would make a refused release pickable. A person's pick of what the title rules turn down reads the refusals itself (`unread_refusal`).

### A rule accepts or rejects; it gives no score
**Chose:** a rule's decision is a verdict and a reason. The parsed revision ranks releases equal on score and size.
**Over:** a `revision` rule adding 10 per revision to a score summed across the chain.
**Because:** revision was the only rule that scored, so every other release read "score 0", which explained nothing.

### A PROPER does not replace a file of its level
**Chose:** a PROPER or REPACK only ranks releases. It never replaces a placed file. Nor do seeders.
**Over:** a revision upgrade within the level.
**Because:** only a higher score replaces a file (`scoring`), so a person can predict it.
**Revisit if:** broken first releases that a REPACK fixes are common.

## The right film or show

### An id outranks the name
**Chose:** `title_match` compares the release's external ids with the title's first, and the name and year only when no id is on both (BEHAVIORS.md 4.2).

**Over:** requiring the exact name as well; ignoring the ids.
**Because:** an id is what the tracker knows about the release, which a name cannot say. It ties a romaji or foreign name to the title and refuses a different show of the same name. A wrong grab costs a download.
**Revisit if:** trackers attach wrong ids often enough to refuse good releases.

### An agreeing id still reads the name
**Chose:** a release with an agreeing id is refused when its name is none of the title's, read loosely (`names_the_title`, `matching.refuse_unrelated_name`). It passes when it has the same words in any order as a whole name, or as one part split at a colon or dash, or when it holds a whole name.
**Over:** a fuzzy score; refusing only a name of another known title.
**Because:** trackers have tagged one film with another's id. A fuzzy score has no line a person can read. Another known title cannot stop a film the library never asked for.
**Revisit if:** trackers' own-language names are refused beside an agreeing id. In a check over many releases with an agreeing id, none was.

### Alternative names count by language
**Chose:** a source's alternative titles and translations are stored in every language, each with its language (`Title::language_names`; TMDB's alternative titles by their country's languages). `title_match` counts one only in the title's own language, one on `engine.languages`, or English (`matching.refuse_names_in_other_languages`). A film named by an alias alone, with no id, must also name its year.
**Over:** keeping only the listed languages at fetch.
**Because:** the relay gives every install the same answer, so the filter can only run at match. One wrong alias at a source would otherwise let another film through. A name with no language, and every name of a title whose own language is unknown, still count, so a source with no languages loses nothing.

### A bracketed year or country is optional in a release name
**Chose:** a title the source names "Copper Street (US)" or "Copper Street (2021)" takes `Copper.Street`, `Copper.Street.US` and `Copper.Street.2021`. A year or country the release does give must be the title's. Searches send the name without it.
**Over:** requiring the qualifier as the source writes it.
**Because:** release names leave the country out for the better-known show and write a year as a bare word, so the qualified name finds and accepts nothing. A bare `Copper.Street` may be the other country's show. An id still refuses it, and so does the next entry when both shows are known.
**Revisit if:** bare names take the wrong country's show often enough to cost downloads.

### A release that fits two known titles is taken for neither
**Chose:**
- An id the tracker gives settles which title a release is, then the year or country in its name.
- A release that still fits another known title of the same kind is refused for each by `same_named`: "fits 2 films of this name".
- Removed titles do not count. A title with no year contests only a release that names none, or an unmatched ask would block every release of its same-named titles.
- A pick overrules `same_named`, as it names the title. Only a person's overrules `title_match` too ([choosing.md](choosing.md#what-a-pick-overrules)). A pick of a release another title's running job has chosen is refused at once (`job::other_title_running`).
- At `fetch`, a job refuses a download another title's job placed from (`other_title`). While that job still runs with it, this one waits.

**Over:** taking it for each want, which placed one video as both films; settling it by running time at `verify`, or by publish date.
**Because:** a wrong film placed unseen is the worst choosing fault, and both wants then read done. Running time cannot settle it: `verify` refuses only a file under half the listed time, and a remake often runs as long as the original. Publish date cannot either: a title keeps only a year, and a feed's releases are all new.
**Revisit if:** trackers often strip the year of films that share a name, so they are never taken.

### One download is never placed as two titles
**Chose:** the check at `fetch` above is a second line. A running holder only puts this job off, since it may yet refuse the download as the wrong film. A job that placed from the download stores `placed`, which outlasts its seeding: a client answers a later add of the same torrent with the same id.
**Over:** checking only the names.
**Because:** two releases naming different years can carry one torrent.

### A pack of extras holds no episode
**Chose:** the show parser sets `extras` when a name numbers no episode and the words after its season start with an extras word (`EXTRAS`, `Bonus`, `Featurettes`, `Special Features`, `Behind the Scenes`, `Making Of`, `Deleted Scenes`). Such a release is no season pack, and `reject_extras` refuses it.
**Over:** the word anywhere in the name; leaving it to a level's size floor.
**Because:** `S08.EXTRAS` read as all of season 8, and a profile with no floor took it. `S01-S05 + Extras` and `S01 incl Extras` hold the episodes too. A show's own name may hold the word, and an episode may be named `Bonus`.
**Revisit if:** recorded names show another extras word after a season.

## Language

### A release holds every language its name states, and one list says which are taken
**Chose:** the rule `languages`, which reads a name as BEHAVIORS.md 4.12 and 4.50 say. Two readings they leave out:

- `ENGLISH`, for a title whose own language is not known, is English and not `original`.
- In a show's name, the languages start at its first quality, source or codec word, together with the run of language and tag words just before it. A title that ends in a language word reads as that language, since German scene names put `GERMAN.DL` in that same place.

**Over:** guessing a second track, so `MULTi.VFF` or a lone HD `HUN` carried the original too; a dual-audio setting; a list per profile; the first stated language alone, which turned down `HUN.ENG` for an English film.
**Because:** a name that states only a dub language rarely holds the original too. A name that states two languages settles both. A `MULTi` beside one settles nothing more, except the German `ML` convention. A person who accepts a dub lists its language.
**Revisit if:** a tracker states its releases' audio tracks.

### Each language has its own points, for a done want too
**Chose:** each entry of `engine.languages` is a language with its points, 100 for one added. They are one row of the score, for choosing and replacing alike. The usual upgrade threshold decides for a done want too, even when the better copy's language has fewer points.
**Over:** an ordered list with a penalty per place; a penalty for a second language in the name; a switch for done wants (`engine.upgrade_language_when_done`).
**Because:** one number per language says the preference, and the score already weighs it against everything else. No file wants better for its language: the feed brings a better one in time.
**Revisit if:** people want the extra track of a second language kept out again.

### A language beside a subtitle word is not the audio
**Chose:** a language word next to `sub`, `subs`, `subbed` or `subtitles` names no audio (`ENG.SUB`, `SUBS.ENG`). The word before `Multi-Sub` or `Dual.Sub` is still the audio. A dub word (`HUNDUB`, `2xUkr`) stays audio beside one. `Subbed` alone stays hardcoded subtitles.
**Over:** reading `Ger Ita Multi Subs` as subtitle languages; reading `ESP.Subbed` as a soft subtitle.
**Because:** `FRENCH.Multi-Subs` is a French dub with many subtitles, and the two names differ only in how many languages lead. Scene rules read `SUBBED` as burned in.
**Revisit if:** recorded names show a list of languages before `Multi Subs` is common.

## Formats

### No profile takes 3D
**Chose:** the parser reads 3D (full, side-by-side, over-under) onto `Quality::three_d`, and `reject_3d` refuses it under every profile. A pick still takes it. It is read only after the title. A bare `SBS` or `OU` counts only in capitals and only for a film.
**Over:** a profile or level setting to take 3D; reading 3D only as a disc modifier.
**Because:** a 3D release read as plain was ranked Best for a person who never asked for 3D. Release names write the tag in capitals: `Fou` is a title word, `Piranha 3D` a title, and `SBS` a TV network.
**Revisit if:** people ask for a profile that takes 3D.

### A disc image is refused at `decide` while placement would refuse it
**Chose:** `reject_disc` refuses a name read as `Modifier::Disc` while `storage.allow_unchecked_files` is off. It runs before the level, so a disc of unknown resolution says why. A pick may not overrule it.
**Over:** refusing only at placement; a second setting for `decide`.
**Because:** a 2160p disc scored near the top, was downloaded, and was then refused. Two switches could disagree. The rule reads the name and placement reads the files, so a disc whose name hides it (a BD25 name with x264 in it) is still downloaded and refused at placement.
**Revisit if:** placement learns to read a disc image.

## Levels and sizes

### A placed file is measured as its release was
**Chose:** a media file a job placed is measured by its share of the size its release was judged at (`judged_bytes`), an adopted file by its own bytes. An unread video is placed only if its own bytes meet a level: its share would only repeat `decide`'s check.
**Over:** the file's own bytes. A file whose torrent also held a sample then met no level and was never replaced, or was off target and downloaded again.
**Because:** the release and its file then meet the same level, and a profile change judges both alike.
**Revisit if:** releases are judged on their files' sizes before the download, which a listing seldom gives.

### A held file over a max keeps its level, and one that takes none is below every level
**Chose:** a held file that meets no level is judged again without the max (BEHAVIORS.md 2.2), and the score then decides. One that takes none even so is upgraded like one below the top level. An open want searches for it and takes a release of any level. A done want takes any level from a feed.
**Over:** no level for a file over the max, which let a 1080p release replace a 2160p file with no score compared; a rule that a lower resolution never replaces a higher one, an exception to the score; storing the level a file was taken at, which a change to the profile makes wrong.
**Because:** a file larger than its level allows is a size mismatch, not a worse file, and tuning a max must not open the library to any release. An open want still moves a file below every level toward its target.
**Revisit if:** files over a max are often kept where a smaller one is wanted.

### A remux is read from the name
**Chose:** a level with `remux_only` takes only the parser's `remux` and `disc`. One without it takes both and all else. A held file goes by its stored source, and an unknown one is no remux.
**Over:** size standing in for the name where the switch is on; every `UHD BluRay` as a remux.
**Because:** of 27,497 releases, 18% of the 1080p remuxes are under 10 GB/h, the size of an encode. Most names with `UHD BluRay` and no more are encodes.
One rule for a release and a held file keeps their scores comparable.
**Revisit if:** remuxes are often listed without saying so.

### A level an earlier one covers is warned of
**Chose:** `profile_check` warns of a level that an earlier one takes everything from: the same resolution, or `any`, and a range around it.
**Over:** refusing such a profile.
**Because:** it is legal, only surprising: the later level is never met.

## The shipped profiles

### The shipped levels
**Chose:** one level in each profile, in GB/h. The 2160p levels prefer HDR. None is `remux_only`, so size alone tells two of one resolution apart.

| Level | min | target | max | in |
|---|---|---|---|---|
| 2160p | 20 | 40 | 70 | `2160p-lossless` |
| 2160p | 3 | 9 | 23 | `2160p-compressed` |
| 1080p | 7 | 20 | 30 | `1080p-lossless` |
| 1080p | 0.8 | 3.3 | 12 | `1080p-compressed` |

`any` takes 0 to 200 of any resolution, with no target.
**Over:** lower levels under it by default. Setup asks instead.
**Because:** the ranges come from 27,497 real releases and published disc bitrates. The targets and maxes of the two larger ones are set by choice inside what those show.
**Revisit if:** the sizes of releases taken drift from these.

### `any` takes the largest and does not search again
**Chose:** `any` is one level with no target, so the largest on offer wins. A held file is not searched for again, unless it is a cam. A larger copy scores no more, so size never replaces it. Only a copy that scores the upgrade threshold more on another row, such as one that is no upscale, replaces it.
**Over:** a level per resolution, which replaces a file once a higher one appears.
**Because:** a film added by name alone should get the best on offer, and a person who asked for "any" did not ask for upgrades. A release of unknown size is refused, as under any level with a range.
**Revisit if:** people expect `any` to upgrade, or releases without a size are common.

### Setup saves the shipped profiles once; then each is a profile like any other
**Chose:** the shipped profiles are YAML in the binary. The first start writes them into `config/profiles/`, then a `.set-up` mark there. No later start reads them. `profile_list` serves them as `shipped`, for Add profile to start from.
**Over:** profiles that live in the binary with a config item over one of the same id; writing any that is missing at each start; a Reset to the shipped numbers.
**Because:** a profile that lives in the binary can be neither renamed nor removed. Without the mark a removed one would come back. A Reset would need the shipped numbers served for some profiles and not others.
**Revisit if:** people ask for the shipped numbers back, or an improved one should reach installs already set up.

### A shipped profile also takes the resolution below
**Chose:** the first start writes each profile with its own level and the levels in `profiles/lower/` under it. Setup asks nothing about it: a person edits levels in the tuner. In GB/h, min, target and max:

| Profile | Gets |
|---|---|
| `2160p-compressed` | 1080p: 0.8, 20 and 30 |
| `2160p-lossless` | 2160p: 3, 9 and 23; then 1080p: 7, 20 and 30 |
| `1080p-lossless` | 1080p: 0.8, 3.3 and 12; then 720p: 0.6, 1.7 and 6 |
| `1080p-compressed` | 720p: 0.6, 1.7 and 6 |

**Over:** a setup step that asks about each profile.
**Because:** setup asks for as little as it can. A new person has something to watch sooner, and it is replaced once the better one is out. Under a 2160p profile, a large 1080p copy is worth more than a small one, so 1080p aims at the target and max of `1080p-lossless`. Under `2160p-compressed` it starts from the min of `1080p-compressed`. The 720p min and target are the 5th percentile and the median of 5,190 real 720p releases, 0.56 and 1.65 GB/h. 95% are under 4.1, so the max of 6 leaves out few.
**Revisit if:** many people take the lower levels off.

### An older install is set up at its first start
**Chose:** an install with a user, a title or a saved profile is older. What is saved stays as written.
- `4k-web`, `4k-bluray`, `1080p-web`, `1080p-bluray` and `any`, which older builds held, are added when not saved yet. The new names are not: Add profile offers them, and Organize moves titles.
- `1080p` becomes `1080p-web`: its file, every title, user and queued task on it, and the library. When a `1080p-web` is saved already, nothing moves.
- `1080p` in that case, and `4k` always, is written as it was if a title, a user's default or the library names it.
- The mark is written last and every step can run twice, so the next start finishes one that crashed.

**Over:** moving titles on `4k` to the nearest profile; dropping `4k` where it is used; saving the new names beside the old, or moving `4k-web` to `2160p-compressed`.
**Because:** another profile would change what a title downloads, and a title on a missing one fails at `decide`.
**Revisit if:** no install of an older build is left.

## Explaining a verdict

### A Check judges a stated language only for a title
**Chose:** `profile_check` judges a name by the rules that read it alone, through `release_explain`'s path. Given `title_id`, it reads the stored title, so a language is judged as Choose judges it. Without `title_id` or `own_languages`, a stated language is not judged, nor a plain name when `engine.languages` lacks `original`; `language_judged` says so. The profile page's Check has a title field. Left empty, it reads "language not checked", never Taken.
**Over:** judging against a title with no language tag, which turns down an English film's `ENG` release; assuming an original language, which the Check would then state as if known.
**Because:** a stated language is taken or not by whether it is the film's own, which only the film says.
**Revisit if:** a title's page sends its releases to the Check.

### `release_explain` given a title serves `decide`'s own judging
**Chose:** with `title_id`, the engine runs `decide`'s `judge` on each release as a pick of its name would (`bowerbird_engine::decide_of`). Its size per part, its measure over the stored running time and its comparison come from that; `release_explain` ranks and words the rest. `on_disk_name`, `on_disk`, `running` and a release's `part_count` are refused beside `title_id`. A release's own `published_at` reaches the reading of its name. No tracker is named on its side.
**Over:** comparing held files in `release_explain`, which needed a second copy of `decide`'s refusals, running time and held tracker, and drifted each time `decide` changed.
**Because:** one rule has one place. Judging as a pick by name keeps it equal to `title_list_releases` and Choose. The job's step agrees whenever its job holds the parts the name gives, which a season pack of another order may not.
**Revisit if:** `release_explain` needs a tracker for the release, or a job's own parts.

### A why is a comparison, its line the refused step's reason
**Chose:** `Upgrade` returns a `Comparison`: a `ComparisonReason` constant and both sides' facts. A refused release's step reason is its line; an accepted one's reason drops the `better: …` part. Compare reads `detail.compared`. A step stored by an older build serves none.
**Over:** keeping the sentence beside the data; rewriting stored steps.
**Because:** there is one wording only, and stored steps are never rewritten. Compare reads a week back, so an old step's sentence ages out. Its text still reads in `job_get`.
**Revisit if:** a reader needs an old step's comparison.

### Episodes read as one comparison over a held size range
**Chose:** a pack's parts group on every fact but the held size per hour, unless size decided. The group serves the smallest and largest.
**Over:** a line per episode; one episode's size for all.
**Because:** files of one season differ by a few hundred MB, so exact keys leave a line per episode.
**Revisit if:** another fact varies from file to file the same way.
