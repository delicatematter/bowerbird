# Config

### The kind contract lives in core
**Chose:** `ConfigKind` (and `Library`) in `bowerbird-core`; the files and the save in `bowerbird_settings::config`; the binary claims each kind with `config.kind::<K>()`.
**Over:** the trait in `bowerbird_settings::config`, as `SettingsSection` is in `bowerbird-settings`.
**Because:** Profiles, Trackers and the Library belong to crates that should not depend on the store and config machinery just to describe a file, and the orphan rule would forbid the binary from joining the two.

### Crates add checks to a kind at claim time
**Chose:** a crate can add a check to a kind when it claims it.
**Over:** a validate method on `ConfigKind` that sees a context.
**Because:** core cannot see the Rules or the Script host, and a closure carries whatever its crate needs without core naming it.

### A check of the disk runs only on a save, and only on what changed
**Chose:** `kind_checked` adds a check only a save runs, given the item it replaces: the Library's refuses a new or moved Media path whose folder is missing, not a folder, or unreadable, by its `path` (#818). A read-only folder saves; the Probe raises `read_only`.
**Over:** the folder check in the claim-time check, which load runs too.
**Because:** a drive not mounted at start would then drop the whole Library, and refuse every later edit of it; the scan already refuses a missing Media path (`missing`).

### The file name is the id
**Chose:** `config/<folder>/<id>.yaml`, with no `id` field inside.
**Over:** an `id` field, as sketched in issue #1.
**Because:** two sources for one id can disagree, and a rename is then a file move.

### A bad file is skipped, not fatal
**Chose:** at startup and after each save, an item that fails validation is logged at warn and left out of what receivers see; `config_list` shows it with its errors.
**Over:** failing startup, as a bad settings file does.
**Because:** agents repair Config through the running process. Settings are few and set by the operator.
**Revisit if:** a missing item does more harm than a refused start (e.g. a Library left out leaves Place with nowhere to put files).

### A refused value is never shown back
**Chose:** `config_list` answers an item as data, without the value of any field in its errors; an unset Secret field's error reads `Secret is not set` and hides the field's other refusals; a YAML error carries no snippet (#935). No error message quotes the value either (#984), except an Adapter's `source` error, which keeps Rhai's message: the field is code, and the error has to point at the wrong token.
**Over:** the file's text beside the item; replacing a refused value with a marker.
**Because:** a hand-edited file can hold a Secret's value where its name goes, in a URL, or under a key no field names, and every answer, page and log line would repeat it (invariant 6). The field and why are what a fix needs. The cost: a real Secret name whose value was deleted is shown as an empty field and must be typed again, and a comment or unknown key in a file is seen only on disk.

### A key no field names is dropped with a warning
**Chose:** a key in an item's file that no Field of its kind names is named in one WARN line (file and key) at each load and left out; `config_list` serves the item without it, so the next save of the item writes the file without it. `settings_save` refuses one by name. A known key of the wrong type still keeps the item out, the key named.
**Over:** `deny_unknown_fields` refusing the item, which silently turns off the Library or a Tracker after an upgrade removes or renames a field; keeping the key in the file, listing it in Settings and following it across list moves.
**Because:** an upgrade must not cost the operator an item, and keeping what this build cannot read is internal machinery nobody asked for (#746). The cost: a misspelled key typed into a file by hand shows only in the log.

### One write: settings_save
**Chose:** `settings_save` is the only write for Config: it checks every change and writes nothing while any is refused, then, holding the store's connection, sets the Secrets, writes each file by rename with `config_applied` in one store transaction, and commits the settings. The check under the connection is the last before any write, Secrets included (#817).
**Over:** separate plan and apply operations beside it, with a hash of the files read (`base`), a field diff and a line diff; a staging directory swapped in whole.
**Because:** no page called plan or apply, and `settings_save` already answers every error by key (#746). Saves run one at a time, so the check cannot go stale before the write. A failure or crash partway leaves what came before it: Secrets set but the Config naming them not written (unused, listed under Settings > Advanced), or earlier files written and no Event; receivers still get what was written. The cost: a hand edit between an agent's `config_list` and its save is overwritten.
**Revisit if:** saves across many files fail partway in practice.

### Bowerbird rewrites the whole file
**Chose:** render the item as YAML (keys sorted, multi-line strings as `|` blocks); a comment in the file is lost.
**Over:** a comment-preserving YAML editor; keeping the comment block a file starts with.
**Because:** no maintained pure-Rust YAML library edits a document in place, and Bowerbird writes these files, not people (#746). Sorted keys make every rewrite the same, so a git diff shows only what changed.
**Revisit if:** operators keep commenting Config files by hand.

### An item names its Secrets
**Chose:** a secret field holds a Secret's name; Config finds them from the kind's schema (`$ref` to `SecretName`). An item naming a Secret that is not set loads as `ignored`, `Secret is not set`. A save refuses a field, in an item or in settings, that newly names a Secret neither set nor set by the same save, without repeating the name; one already named stays. A set or delete republishes every kind.
**Over:** the value in the item, withheld from answers; letting a save name a Secret set later.
**Because:** no file or Event can then hold a value ([secrets.md](secrets.md)). Many keys fit a name's pattern (a TMDB v3 key is 32 hex characters), so a name no Secret answers to is most likely the value typed in the wrong field, and saving it would put it in plain text in the file and every answer.

### Disk is the truth; receivers refresh on a save
**Chose:** `config_list` and a save's check read the files every time; receivers get new items only after a save or a restart.
**Over:** watching the directory.
**Because:** `settings_save` is the supported path; a hand edit or `git pull` still shows in `config_list`.
**Revisit if:** Config is managed by GitOps (issue #1, unknown 7): then a reload operation or a watcher.

### A removed key or a renamed kind is rewritten once, before load
**Chose:** `rewrite_before_load` rewrites an old file into the new shape atomically, once, before Config loads it. `move_before_load` moves a renamed kind's files into its new folder, and the start renames its Secret files to match (`indexer` to `tracker`, #1224). Each step is safe to run again, so the next start finishes a crashed one; an old and a new file of one name that differ stop the start. Nothing reads the old name after.
**Over:** an alias or `#[serde(alias)]` kept beside the new key.
**Because:** an alias is a second name for one idea that every reader of the file and the code must know forever. One rewrite at start leaves one shape.
**Revisit if:** Config is managed by GitOps, where a rewritten file fights the source of truth.

### A kind's check sees the kinds claimed before it
**Chose:** kinds load, are checked in a save, and reach their receivers in the order they are claimed. A kind's extra check reads the receivers of kinds claimed earlier, and in a save the items those kinds hold in it (`SaveItems`), so a Tracker and its Adapter save in one call (#1163). A save also checks again every item in force of each kind claimed after one it changes, and is refused if one of them would break: deleting or changing an Adapter refuses the save while a saved Tracker needs it (#1177).
**Over:** each kind declaring which kinds it names; checking the save twice; checking again only the items that name a changed one, which needs each kind to say what it names.
**Because:** one kind names another today, and the claim order in the binary's `main.rs` already had to put the named one first for a load to pass. The cost: a kind claimed in the wrong order is checked against old items, and only a test shows it. Checking again every item of the later kinds costs one pass per save, cheap at homelab item counts; kinds before the first changed one are skipped only to save that pass, since nothing they read changed.
**Revisit if:** two kinds name each other, or claim order stops being one list.
