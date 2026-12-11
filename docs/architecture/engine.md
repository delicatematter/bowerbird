# Engine

### Resume by unit, not by Step
**Chose:** a Job persists at three points: the chosen Release (after Search and Decide), the client's download id (after Fetch), and the end (after Process, Place and Announce). A restart reruns the unit it stopped in.
**Over:** persisting after every Step.
**Because:** searching again is harmless, and a Workspace is rebuilt from the Download the client still holds. Writing a unit's step results in one transaction with the state change means a half-run unit leaves no trace to explain away.
**Revisit if:** a unit gets expensive to repeat, e.g. a long unpack.

### One step result per Release in Decide
**Chose:** each Release gets one `rule chain` step result; every Rule's Decision sits in its `detail`, rejects included, since `bowerbird_rules::RuleChain` runs every Rule (rules.md).
**Over:** one step result per Rule per Release.
**Because:** a search returns dozens of Releases and a Profile runs several Rules, so per-Rule rows bury `job_get` output. The reason line already names the Rules that lost it.
**Revisit if:** someone needs to query step results by Rule.

### Shadow mode is fixed when a Job starts
**Chose:** `job.shadow` copies `engine.shadow` at `want_search`.
**Over:** reading the setting at Decide.
**Because:** a settings change during a Job then never strands a grab halfway, and the Job explains itself.
**Revisit if:** someone wants to promote a shadowed decision into a grab; that is a new Job.

### The engine does not match Wants
**Chose:** `want_search` refuses a `pending` Want; matching it to a Title and its Parts belongs to the metadata source's operation (#34).
**Over:** a match Step at the start of every Job.
**Because:** matching writes Titles and Parts, not one Part's attempt, and has its own operation. Two writers of Parts would disagree.
**Revisit if:** agents keep calling `want_search` on pending Wants.

### A missing plugin fails its Step, not the start
**Chose:** the download client is an `Option` in `Plugins`; without one, Fetch fails and says so. No Indexers fails Search the same way.
**Over:** refusing to start `serve` until both exist.
**Because:** shadow mode needs only Indexers and Rules, and phase 1 runs in shadow first. Indexers come from Config, which can be empty at start.
**Revisit if:** shadow mode is no longer how a deployment starts.

### A Workspace never hardlinks
**Chose:** `hardlink` is dropped from whatever order `engine.workspace_storage` gives, and an explicit `placement_methods` that names it is refused at startup.
**Over:** letting `plain` hardlink Workspaces to save space.
**Because:** a hardlinked Workspace file is the seeding file, so a Processor that edits in place changes the Download. On a plain filesystem every Workspace is then a full copy.
**Revisit if:** Processors only ever write new files beside the originals.

### Indexers through a trait, Profiles and Libraries direct
**Chose:** `Plugins.indexers` is the engine's `Indexers` trait, filled by a closure over `bowerbird_torznab::Indexers::indexers`; Profiles (`bowerbird_rules::Profiles`) and media files (`bowerbird_library`) are concrete crates the engine depends on.
**Over:** one pattern for both, either all traits or all direct dependencies.
**Because:** more Indexer protocols are coming, each its own crate, and none should depend on the engine. Rules and the Library have one implementation each, so a trait would only hide it.
**Revisit if:** a second Rules or Library implementation appears.
