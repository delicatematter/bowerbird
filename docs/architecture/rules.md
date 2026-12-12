# Rules

### A Profile is Levels, nothing else
**Chose:** a Profile lists Levels best first, each a resolution with a size range and a target in GB per hour of running time, plus `choose_after_hours`, `tolerance_percent` and an optional `except`; [choosing.md](choosing.md) has the rule and why. Title match, seeders, dubs, hardcoded subs and Refusals are a fixed rule chain outside the Profile; within a Level, on target, distance from it, size, a higher Revision (PROPER, REPACK) and then the tie-breaks in engine.md pick. The old form, `tiers` and a `cutoff`, is refused with a message on how to write Levels.
**Over:** Tiers of scripted conditions over `quality` with a Cutoff (until #335); before that, the rule chain with score tables, quality bounds, a quality ladder and size rules (#168) in every Profile.
**Because:** #159 2.2 to 2.6: a person reads a Profile and predicts what it fetches and what replaces what. Scores summed across a chain could not be predicted, and a ladder made every small step an upgrade, so a 23 GB 4K replaced a 22 GB one. A Level reads at a glance where a Tier's expression had to be run.
**Revisit if:** people need a per-Profile choice that is not about quality, such as a kept language.

### Revision ranks directly; Rules only accept or reject
**Chose:** Decide and `release_explain` rank by the parsed Revision among Releases equal on Level, on target, distance and size; a Rule's Decision is a Verdict and a reason, no score.
**Over:** a `revision` Rule adding 10 per revision to a score summed across the chain.
**Because:** once Profiles left scoring the revision was the only Rule that scored, so every other Release read "score 0" and the number explained nothing. Naming the ranking says why a Release won.
**Revisit if:** a ranking needs weights; each is its own rung of `Rank`, never a sum.

### A PROPER does not replace a file of its Level
**Chose:** a PROPER or REPACK only ranks Releases; it never replaces a file already placed. Nor do seeders or the Indexer.
**Over:** a revision upgrade within the Level.
**Because:** only a higher Level, or on target where the file is not, is better, so the rule stays one a person can predict.
**Revisit if:** broken first releases that a REPACK fixes are common in practice.

### The chain runs every Rule, even after a reject
**Chose:** `RuleChain::decide` asks every Rule; one reject rejects.
**Over:** stopping at the first reject.
**Because:** Decide and `release_explain` show every verdict and give the same answer.
**Revisit if:** Script Rules make deciding a long Release list slow.

### The project's words are the wire words
**Chose:** `quality.source == "blu_ray"`, the same spelling as the API and the stored Quality.
**Over:** the operator's `quality.src == "blu-ray"`, or aliases for both.
**Because:** one vocabulary: an expression reads the same values `profile_check` and `title_get` show. Two spellings would need a mapping that drifts.

### `22GB` is rewritten before compiling
**Chose:** a number glued to a unit (`22GB`, `1.5 TiB`) becomes `(22 * GB)`; the units are `let`s at the top of every expression. Decimal and binary units both exist.
**Over:** only `22 * GB`.
**Because:** Rhai reads `22GB` as a syntax error, so the rewrite changes no valid expression, and it skips string literals. It is how people write sizes.

### `except` is checked against a full Quality at plan time
**Chose:** compiling `except` also runs it on a Quality with every field set; failing that, or returning anything but a boolean, refuses the Profile under `except`.
**Over:** compiling only.
**Because:** Rhai compiles `qualty.size > 1` and fails only when run. With every field set, a failure means the expression is wrong, not that a Release lacked a field.

### A failing `except` refuses nothing
**Chose:** at runtime an error is no refusal, logged once per Profile and message.
**Over:** failing the Decide stage; refusing the Release.
**Because:** `except` is for odd cases, so a Release it cannot judge is better left to the Levels than lost. One log line says why without one per Release. Rhai compares mismatched types as false rather than failing, so `quality.size > 22GB` with no size is a quiet no match.

### Size is per hour of running time and comes from bytes, never the name
**Chose:** a Level measures a Release's bytes over the running time of the Parts it holds, and a media file's over the Parts its file holds; `quality.size`, which `except` reads, is bytes per Part.
**Over:** the whole Release's size; a size per Part.
**Because:** one range then fits a film, an episode and a season pack, and a three-hour film as well as a 90-minute one.

### A file that meets no Level is never replaced
**Chose:** a media file that meets no Level of its Profile, by resolution or by size, is kept; only a cam or the like is replaced.
**Over:** treating it as below every Level.
**Because:** a scan adopts plainly named files, such as `Dune (2021) 2160p.mkv`, which may be remuxes over a Level's max, and replacing deletes the old file. A file that meets no Level cannot be shown worse, and changing a Title's Profile must not make its files replaceable. A 720p file under `4k-preferred` stays until a person replaces it or adds a Level for it.
**Revisit if:** quality is probed from the media rather than read from the name.

### External ids outrank the name
**Chose:** `title_match` compares the Release's External ids with the Title's first: one id that differs refuses, one that agrees accepts with no name or year check. Without a shared id, the name must equal the Title's or an alias.
**Over:** requiring the name as well; ignoring the ids.
**Because:** an id is what the Indexer knows about the Release, which a name cannot say: it ties a romaji or foreign name to the Title and refuses a different show of the same name. A disagreement wins because a wrong grab costs a download.
**Revisit if:** Indexers attach wrong ids often enough to refuse good Releases.

### Dub-only keeps original and English
**Chose:** `reject_dub_only` keeps `original` and `english`; `original` is the tag, not the Title's language.
**Over:** matching the Title's original language.
**Because:** the Title carries no language yet. A FRENCH release of a French film is rejected.
**Revisit if:** Metadata gives the Title its original language.

### Built-in Profiles are embedded; Config wins
**Chose:** `4k-preferred`, `4k-bluray`, `1080p` and `any` as YAML compiled into the binary, used when Config has no Profile with that id.
**Over:** writing them into `config/profiles/` on first start.
**Because:** nothing on disk to migrate when they improve, and an operator's file of the same id replaces one without a merge.
**Revisit if:** agents need to list built-in Profiles through `config_list`.

### `any` takes the largest and keeps it
**Chose:** `any` is one Level of any resolution, 0 to 200 GB/h, aimed at 1000: the closest to that target is the largest on offer. A target past the max leaves nothing on target, and a Level that can hold nothing on target wants nothing better, so a held file is neither replaced nor searched for again, unless it is a cam. Profiles may set a target outside the range for this.
**Over:** one Level with no target, which picks by seeders and so took the 1080p web release where a remux was on offer; Levels per resolution, which replace a file once a higher one appears.
**Because:** a film added by name alone should get the best on offer (#311), and a person who asked for "any" did not ask for upgrades. A Release of unknown size is refused under it, as under any Level with a range.
**Revisit if:** people expect `any` to upgrade, or Releases without a size are common.

### The built-in Levels
**Chose:** `4k-preferred`: 2160p 4 to 45 GB/h aimed at 9, then 1080p 2.5 to 10 aimed at 5. `4k-bluray`: 2160p 11 to 28 aimed at 16. `1080p`: 1080p 2.5 to 10 aimed at 5, then 720p 0.7 to 8 aimed at 2.
**Because:** 4K web is about 9 GB/h and a 4K remux about 32 (#329), so `4k-preferred` aims at web and still takes a remux when that is all there is; `4k-bluray` keeps about its old range, 22 to 56 GB for a two-hour film. 1080p web is about 4: a target of 5 leans toward a Blu-ray encode where both are out.
**Revisit if:** the sizes of releases taken drift from these.

### A Level an earlier one covers is warned of
**Chose:** `profile_check` warns of a Level that an earlier one takes everything from: the same resolution, or `any`, and a range around it.
**Over:** refusing such a Profile.
**Because:** it is legal, only surprising: the later Level is never met.
**Revisit if:** `except` makes a Level reachable that the warning says is not.
