# Engine

### Resume by unit, not by Step
**Chose:** a Job persists at three points: the chosen Release (after Search and Decide), the client's download id (after Fetch), and the end (after Process, Place and Announce). A restart reruns the unit it stopped in.
**Over:** persisting after every Step.
**Because:** searching again is harmless, and a Workspace is rebuilt from the Download the client still holds. Writing a unit's step results in one transaction with the state change means a half-run unit leaves no trace to explain away.
**Revisit if:** a unit gets expensive to repeat, e.g. a long unpack.

### One step result per Release in Decide
**Chose:** each Release gets one `rule chain` step result; every Rule's Decision sits in its `detail`. The chain stops at the first reject.
**Over:** one step result per Rule per Release.
**Because:** a search returns dozens of Releases and a Profile runs several Rules, so per-Rule rows bury `job_get` output. The reason line already names the Rule that lost it.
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
**Chose:** `Plugins` has `Option`s for the download client, the Matcher and the rule chains; a Job without one fails at that Step and says which.
**Over:** refusing to start `serve` until every plugin exists.
**Because:** shadow mode needs only Indexers and Rules, and phase 1 runs in shadow first.
**Revisit if:** the Options outlive the crates that fill them.
