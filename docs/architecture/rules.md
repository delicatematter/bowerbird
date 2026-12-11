# Rules

### The chain runs every Rule, even after a reject
**Chose:** `RuleChain::decide` asks every Rule and sums every score; one reject rejects.
**Over:** stopping at the first reject.
**Because:** an explanation must show every verdict, and the Decide stage and `release_explain` should give the same answer. The rejected Release's score still ranks it among the rejected, which shows how close it came.
**Revisit if:** Script Rules make deciding a long Release list slow.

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
**Because:** core cannot see the Rules or the Script host. A bad Profile passes apply and fails on use, naming the entry (#53).

### Dub-only keeps original and English by default
**Chose:** `reject_dub_only` keeps `[original, english]` unless the Profile lists `keep`; `original` is the tag, not the Title's language.
**Over:** matching the Title's original language.
**Because:** the Title carries no language yet. A FRENCH release of a French film is rejected until the Profile adds `french`.
**Revisit if:** Metadata gives the Title its original language.
