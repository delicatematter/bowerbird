# Config

Config is everything a person can have several of or fills in as one form: Trackers, Adapters, Profiles, the Library, media servers. Each item is one YAML file. Read this before you add a kind, a check on one, or a rewrite of old files. Without it, one bad file could stop the start, a typed-in secret could be shown back, or a renamed key could be lost.

Keys that exist once per install are settings ([settings.md](settings.md)). How a value is written, and `settings_save`, the one operation that writes both, are described there.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../diagrams/config-dark.svg">
  <img src="../diagrams/config-light.svg" alt="How an item reaches the code that uses it. At start, old files are rewritten first, then every file is read. A key no field names refuses the start. An item with any other error is left out, and config_list shows why. A save checks the changed items and those that name them; an error writes nothing. Items that pass go to their receivers, in the order the kinds were claimed.">
</picture>

A crate describes a kind, and the binary claims it. From then on the crate holds a receiver with the items that passed their checks. A start and a save run the same checks. They differ in what an error does: a start leaves the item out and goes on, a save writes nothing.

## Files

### Config is files, not database rows
**Chose:** YAML files are the source of truth, changed through one checked write (`settings_save`).
**Over:** items edited on a page and stored in the database.
**Because:** agents manage Config. They need checks and a history, and people need to be able to read it.

### The file name is the id
**Chose:** `config/<folder>/<id>.yaml`, with no `id` field inside.
**Over:** an `id` field.
**Because:** two sources for one id can disagree, and a rename is then a file move.

### Disk is the truth; receivers refresh on a save
**Chose:** `config_list` and a save's check read the files every time. Receivers get new items only after a save or a restart.
**Over:** watching the folder.
**Because:** `settings_save` is the supported way. A hand edit or a `git pull` still shows in `config_list`.
**Revisit if:** Config is managed by GitOps: then a reload operation or a watcher.

### Bowerbird rewrites the whole file
**Chose:** a save writes the item as YAML with sorted keys and multi-line strings as `|` blocks. A comment in the file is lost.
**Over:** a YAML editor that keeps comments; keeping the comment block a file starts with.
**Because:** no maintained pure-Rust YAML library edits a document in place, and Bowerbird writes these files, not people (#746). Sorted keys make a git diff show only what changed.
**Revisit if:** people keep commenting Config files by hand.

### A save can say what it read
**Chose:** a change may carry `was`, the item as the caller read it. Then only the caller's own edits are put onto the item as it is now, and an edit to a part someone else changed since is refused by field. Without `was`, the item is replaced whole.
**Over:** the last save wins, always; refusing any save of an item that changed at all.
**Because:** two pages open on one item each keep what they changed. The cost: an agent that sends no `was` overwrites a hand edit made since its `config_list`.

### A removed key or a renamed kind is rewritten once, before load
**Chose:** a start changes old files before Config loads them, and nothing reads the old name after.

- `rewrite_before_load` rewrites a file into the new shape, atomically.
- `move_before_load` moves a renamed kind's files into its new folder, and the start renames its Secret files to match (`indexer` to `tracker`, #1224). If an old and a new file of one name differ, the start stops.
- Each step is safe to run again, so the next start finishes one that crashed.

**Over:** an alias or `#[serde(alias)]` beside the new key.
**Because:** an alias is a second name for one idea that every reader must know forever. One rewrite leaves one shape. A key with no rewrite refuses the start ([settings.md](settings.md#a-renamed-key-has-no-alias)).
**Revisit if:** Config is managed by GitOps, where a rewritten file fights the source of truth.

## Kinds and their checks

### The kind contract lives in core
**Chose:** `ConfigKind` (and `Library`) are in `bowerbird-core`, the files and the save in `bowerbird_settings::config`. The binary claims each kind with `config.kind::<K>()`.
**Over:** the trait in `bowerbird_settings::config`, as `SettingsSection` is in `bowerbird-settings`.
**Because:** Profiles, Trackers and the Library belong to crates that should not depend on the store and Config code just to describe a file. The orphan rule would forbid the binary from joining the two.

### Crates add checks to a kind at claim time
**Chose:** a crate can add a check when its kind is claimed (`kind_validated`).
**Over:** a validate method on `ConfigKind` that sees a context.
**Because:** core cannot see the Rules or the Script host. A closure carries what its crate needs without core naming it.

### A kind's check sees the kinds claimed before it
**Chose:** kinds load, are checked and reach their receivers in the order the binary claims them.

- A check reads the receivers of kinds claimed earlier, and the items of those kinds in the same save (`SaveItems`). So a Tracker and its Adapter save in one call (#1163).
- A save also checks again every item of each kind claimed after one it changes. It is refused if one would break: an Adapter a saved Tracker needs cannot be deleted (#1177).

**Over:** each kind declaring which kinds it names; checking the save twice; checking again only the items that name a changed one.
**Because:** the claim order in `main.rs` already had to put the named kind first for a load to pass. The cost: a kind claimed in the wrong order is checked against old items, and only a test shows it. The extra pass per save is cheap for items people write.
**Revisit if:** two kinds name each other, or the claim order stops being one list.

### A check of the disk runs only on a save, and only on what changed
**Chose:** `kind_checked` adds a check only a save runs, given the item it replaces. The Library's refuses a new or moved Media path whose folder is missing, not a folder, or unreadable, naming its `path` (#818). A read-only folder saves, and the Probe raises `read_only`.
**Over:** the folder check at claim time, which a load runs too.
**Because:** a drive not mounted at start would then drop the whole Library and refuse every later edit of it. The scan already refuses a missing Media path (`missing`).

## When something is wrong

### A bad file is skipped, not fatal
**Chose:** an item that fails its check, or has a known key of the wrong type, is logged and left out of what receivers see. `config_list` shows it with its errors. A key no field names is the exception: it [refuses the start](settings.md#a-key-no-field-names-refuses-the-start).
**Over:** failing the start for any error, as a bad settings file does; using an item without its unknown key, named only in a log line (#746).
**Because:** agents repair Config through the running process. A misspelled key is worse than a missing item: the item still works, but does something else, and nobody reads the log.
**Revisit if:** a missing item does more harm than a refused start. A Library left out leaves nowhere to put files.

### A refused value is never shown back
**Chose:** no error repeats the value it refuses.

- `config_list` answers an item as data, without the value of any field in its errors (#935).
- A Secret field that names no set Secret says only `Secret is not set`, and hides the field's other errors.
- A YAML error carries no snippet, and no message quotes the value (#984).
- One exception: an Adapter's `source` error keeps Rhai's message, because the field is code and the error must point at the wrong token.

**Over:** the file's text beside the item; a marker in place of the value.
**Because:** a hand-edited file can hold a secret where its name goes, in a URL, or under an unknown key, and every answer, page and log line would repeat it (invariant 6). The field and the reason are what a fix needs. The cost: a comment or an unknown key is seen only on disk, and a real Secret name whose value was deleted shows as an empty field.

### An item names its Secrets
**Chose:** a Secret field holds a Secret's name. Config finds these fields from the kind's schema (`$ref` to `SecretName`).

- An item that names a Secret that is not set loads as `ignored`.
- A save refuses a field that newly names a Secret neither set nor set by the same save, without repeating the name. One already named stays.
- Setting or removing a Secret publishes every kind again.

**Over:** the value in the item, withheld from answers; letting a save name a Secret to be set later.
**Because:** no file or Event can then hold a value ([secrets.md](secrets.md)). Many keys look like a name (a TMDB v3 key is 32 hex characters). So a name no Secret answers to is most likely a value typed in the wrong field, and saving it would put it in plain text in the file and every answer.
