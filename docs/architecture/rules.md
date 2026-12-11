# Rules

### The chain runs every Rule, even after a reject
**Chose:** `RuleChain::decide` asks every Rule and sums every score; one reject rejects.
**Over:** stopping at the first reject.
**Because:** an explanation must show every verdict, and the Decide stage and `release_explain` should give the same answer. The rejected Release's score still ranks it among the rejected, which shows how close it came.
**Revisit if:** Script Rules make deciding a long Release list slow.

### Size is judged per Part
**Chose:** the `size` rule judges a Release's size per Part it holds, with separate `film` and `episode` bounds. The built-in numbers and the bitrates behind them are in the Profile files.
**Over:** one bound on the whole Release; bounds per minute of running time.
**Because:** one bound either refused 720p episodes or Blu-ray season packs. Neither TMDB data on hand nor the name gives a runtime, so an episode's floor fits a 22-minute episode and its ceiling a 45 to 60-minute remux.
**Revisit if:** Parts carry a runtime: bounds in Mbps would then judge a 22-minute and a 60-minute episode alike.

### External ids outrank the name
**Chose:** `title_match` compares the Release's External ids with the Title's first: one id that differs refuses, one that agrees accepts with no name or year check. Without a shared id, the name must equal the Title's or an alias.
**Over:** requiring the name as well; ignoring the ids.
**Because:** an id is what the Indexer knows about the Release, which a name cannot say: it ties a romaji or foreign name to the Title and refuses a different show of the same name. A disagreement wins because a wrong grab costs a download.
**Revisit if:** Indexers attach wrong ids often enough to refuse good Releases.

### Unlisted is rejected, unknown is configurable
**Chose:** a resolution, source or codec score table rejects a value it does not list; a value the name does not give is rejected unless the table sets `unknown`. Size, seeders and year pass when unknown.
**Over:** one rule for both.
**Because:** a listed table is the Profile saying what it wants, but names often omit the codec, and Usenet has no seeders.

### A Script Rule carries its source
**Chose:** `rule: script` with `arguments: { source, function }`, compiled when the chain is built.
**Over:** a Rule naming a Script stored elsewhere.
**Because:** Scripts are not a Config kind yet. One Profile file stays self-contained and reviewable in one plan.
**Revisit if:** Scripts become a Config kind; then `source` gives way to a Script id.

### Built-in Profiles are embedded; Config wins
**Chose:** `4k-preferred`, `1080p` and `any` as YAML compiled into the binary, used when Config has no Profile with that id.
**Over:** writing them into `config/profiles/` on first start.
**Because:** nothing on disk to migrate when they improve, and an operator's file of the same id replaces one without a merge.
**Revisit if:** agents need to list built-in Profiles through `config_list`.

### Rule arguments are checked when the chain is built
**Chose:** `Profile::validate` in core checks only shape; the Rules check their arguments in `RuleChain::new`.
**Over:** a catalog of Rules in core.
**Because:** core cannot see the Rules or the Script host. The binary hands `config_plan` the chain check (`validate_profile`), so a bad Profile is refused under `rules.<n>` and one already on disk is skipped at load (#74).

### Dub-only keeps original and English by default
**Chose:** `reject_dub_only` keeps `[original, english]` unless the Profile lists `keep`; `original` is the tag, not the Title's language.
**Over:** matching the Title's original language.
**Because:** the Title carries no language yet. A FRENCH release of a French film is rejected until the Profile adds `french`.
**Revisit if:** Metadata gives the Title its original language.

### Quality bounds run as the first Rule
**Chose:** `minimum` and `maximum` are Profile fields, checked by an implicit Rule `quality` at the head of the chain.
**Over:** a Rule entry agents list, or a check beside the chain.
**Because:** Decide and `release_explain` report the bounds as one more Rule verdict, and as fields they are validated at plan time by name.

### Upgrade is judged beside the chain
**Chose:** `bowerbird_rules::upgrade` runs after the chain, against the Part's live media file; `Upgrade::refusal` words the refusal for Decide and `release_explain` alike.
**Over:** a Rule.
**Because:** a Candidate carries no media file, and an upgrade compares two Releases rather than scoring one.
**Revisit if:** Candidate gains the file on disk.

### A file of unknown Quality is never upgraded
**Chose:** a live media file whose name puts it on no rung is not below the cutoff and no Release upgrades it.
**Over:** treating it as worse than every rung.
**Because:** a scan adopts plainly named files, such as `Dune (2021).mkv`, which may be remuxes; an upgrade deletes the old file.
**Revisit if:** quality is probed from the media rather than read from the name.

### No rung names only a resolution
**Chose:** the built-in ladder puts cam, telesync, telecine, workprint and DVD at the bottom by source alone, then every rung names a source and a resolution. A Quality with no source is on no rung, so a Profile with a minimum refuses it.
**Over:** resolution-only rungs as a floor under each resolution.
**Because:** a rung is a pattern, and `{ resolution: 1080p }` also matches `CAM 1080p`, which would climb above a 720p WEB-DL. The built-in Profiles already reject an unknown source.
**Revisit if:** good releases that name no source turn out common.

### A bound names a span of rungs
**Chose:** a minimum or cutoff starts at the lowest rung it matches; a maximum ends at the highest.
**Over:** bounds that must equal one rung.
**Because:** `maximum: { resolution: 1080p }` then includes the 1080p remux, and `cutoff: { source: blu_ray, resolution: 2160p }` stops at a Blu-ray or a remux, with nothing spelled out.

### A PROPER upgrades up to and including the cutoff
**Chose:** a higher Revision of the file's own rung is an upgrade while the file is at or below the cutoff.
**Over:** stopping at the cutoff as for quality, or taking every PROPER.
**Because:** a PROPER fixes the file the Profile settled on, so the cutoff should not lock in a broken release. Above the cutoff the file is more than was asked for and not worth another download.
