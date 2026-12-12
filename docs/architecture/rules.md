# Rules

The Profile model here (Tiers, Cutoff) is replaced by [choosing.md](choosing.md) when #335 lands.

### A Profile is Tiers and a Cutoff, nothing else
**Chose:** a Profile lists Tiers best first, each a Rhai expression over `quality`, and an optional Cutoff. Better means a higher Tier; two Releases in one Tier never replace each other. Title match, seeders, dubs, hardcoded subs and Refusals are a fixed rule chain outside the Profile; within a Tier a higher Revision (PROPER, REPACK) and then the tie-breaks in engine.md pick.
**Over:** the rule chain with score tables, quality bounds, a quality ladder and size rules (#168) in every Profile.
**Because:** #159 2.2 to 2.6: a person reads a Profile and predicts what it fetches and what replaces what. Scores summed across a chain could not be predicted, and a ladder made every small step an upgrade, so a 23 GB 4K replaced a 22 GB one.
**Revisit if:** people need a per-Profile choice that is not about quality, such as a kept language.

### Revision ranks directly; Rules only accept or reject
**Chose:** Decide and `release_explain` rank by the parsed Revision within a Tier; a Rule's Decision is a Verdict and a reason, no score.
**Over:** a `revision` Rule adding 10 per revision to a score summed across the chain.
**Because:** once Profiles became Tiers the revision was the only Rule that scored, so every other Release read "score 0" and the number explained nothing. Naming the ranking says why a Release won.
**Revisit if:** a ranking needs weights; each is its own rung of `Rank`, never a sum.

### A PROPER does not replace a file of its Tier
**Chose:** a PROPER or REPACK only ranks Releases within a Tier; it never replaces a file already placed. Nor do seeders, the Indexer or the size.
**Over:** a revision upgrade within the Tier.
**Because:** only a higher Tier is better, so the rule stays one a person can predict.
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

### An expression is checked against a full Quality at plan time
**Chose:** compiling a Tier or Cutoff also runs it on a Quality with every field set; failing that, or returning anything but a boolean, refuses the Profile under `tiers.<n>.matches` with the Tier's name.
**Over:** compiling only.
**Because:** Rhai compiles `qualty.size > 1` and fails only when run. With every field set, a failure means the expression is wrong, not that a Release lacked a field.

### A failing expression does not match
**Chose:** at runtime an error is no match, logged once per Profile, Tier and message.
**Over:** failing the Decide stage.
**Because:** a Release whose expression fails is not in that Tier, and the next Tier may take it. One log line says why without one per Release. Rhai compares mismatched types as false rather than failing, so `quality.size > 22GB` with no size is a quiet no match.

### Size is per Part and comes from bytes, never the name
**Chose:** Decide gives `quality.size` as the Release's bytes over the Parts it holds; a media file's is its bytes over the Parts its file holds.
**Over:** the whole Release's size.
**Because:** one bound then fits a film, an episode and a season pack.

### A file of unknown Quality or in no Tier is never upgraded
**Chose:** a media file whose Quality lacks a source or a resolution, or that matches no Tier, is kept.
**Over:** treating it as below every Tier.
**Because:** a scan adopts plainly named files, such as `Dune (2021) 2160p.mkv`, which may be remuxes, and an upgrade deletes the old file. A file in no Tier cannot be shown worse, and changing a Title's Profile must not make its files replaceable. A 720p file under `4k-preferred` stays until a person replaces it or adds a Tier for it.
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

### `any` takes the best and keeps it
**Chose:** `any` ranks each resolution's Blu-ray, web and TV before the next resolution down, ending in a Tier that takes anything, with a Cutoff every source but a cam or the like meets: nothing placed under it is replaced except such a cam.
**Over:** one Tier for every good source, which the tie-break's "smaller file" turned into "the 720p web release every time" (#311); a Cutoff of `true`, which keeps a cam forever.
**Because:** a film added by name alone should get the best on offer, and a person who asked for "any" did not ask for upgrades. A cam is the exception nobody wants to keep. One named without a resolution is still kept, as is any file of unknown quality.
**Revisit if:** people expect `any` to upgrade, or want cams refused outright.

### Mixed resolutions in a Tier are found on a grid
**Chose:** `profile_check` places a fixed grid of usual qualities, 480p and 576p as one, in their first matching Tier, and warns of a Tier that ends up with more than one resolution.
**Over:** reading the expression; refusing such a Profile.
**Because:** an expression is a script, so only running it says what it takes, and some two dozen samples are cheap. A mixed Tier is legal, only surprising, so it warns. Cams are left out of the grid: nobody minds which cam wins.
**Revisit if:** a Tier's surprise comes from a field the grid leaves unset, such as codec.
