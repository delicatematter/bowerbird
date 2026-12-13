# Config

### The kind contract lives in core
**Chose:** `ConfigKind` (and `Library`) in `bowerbird-core`; the files, plan and apply in `bowerbird-config`; the binary claims each kind with `config.kind::<K>()`.
**Over:** the trait in `bowerbird-config`, as `SettingsSection` is in `bowerbird-settings`.
**Because:** Profiles, Indexers and the Library belong to crates that should not depend on the store and config machinery just to describe a file, and the orphan rule would forbid the binary from joining the two.

### Crates add checks to a kind at claim time
**Chose:** a crate can add a check to a kind when it claims it.
**Over:** a validate method on `ConfigKind` that sees a context.
**Because:** core cannot see the Rules or the Script host, and a closure carries whatever its crate needs without core naming it.

### The file name is the id
**Chose:** `config/<folder>/<id>.yaml`, with no `id` field inside.
**Over:** an `id` field, as sketched in issue #1.
**Because:** two sources for one id can disagree, and a rename is then a file move.

### A bad file is skipped, not fatal
**Chose:** at startup and after each apply, an item that fails validation is logged at warn and left out of what receivers see; `config_list` shows it with its errors.
**Over:** failing startup, as a bad settings file does.
**Because:** agents repair Config through the running process. Settings are few and set by the operator.
**Revisit if:** a missing item does more harm than a refused start (e.g. a Library left out leaves Place with nowhere to put files).

### A key no field names is left out, not refused
**Chose:** a key in an item's file that its kind's schema does not name (`additionalProperties: false`) is left out when the item loads and listed in the item's `unknown`; the item loads. A plan keeps one the file already has, matched with list indices left out (`levels.*.old_size`), and refuses one it does not. A known key of the wrong type still keeps the item out, the key named.
**Over:** `deny_unknown_fields` refusing the item, which silently turns off the Library or an Indexer after an upgrade removes or renames a field; a migration per rename.
**Because:** same as Unknown settings ([settings.md](settings.md)): an upgrade must not cost the operator an item, and a misspelt key must still show. Keeping a key the file has lets a save of another field round-trip it; refusing a new one still catches an agent's typo where it is made. Indices are left out because a list item moves when one before it is removed or the list is reordered, and lists of closed objects have no id to match items by; matching by content fails when the item is edited in the same save. The cost: a kept key copied onto another item of the same list is accepted.

### Apply is atomic per file, inside the store's call
**Chose:** plan, write each file by rename, and append `config_applied` in one store transaction while holding the store's connection.
**Over:** a staging directory swapped in whole.
**Because:** applies run one at a time, so the plan cannot go stale between its check and the write. A failure partway leaves earlier files written and no Event; receivers still get what was written, and the next plan shows what remains.
**Revisit if:** applies across many files fail partway in practice.

### Apply takes the plan's base back
**Chose:** `config_plan` returns `base`, a SHA-256 of the files it read (absent ones included); `config_apply` takes the changes and that base, plans again and refuses with `conflict` if the base differs.
**Over:** a stored plan applied by id; a hash of the whole config directory.
**Because:** nothing to keep or expire, and it survives a restart. Hashing only the touched files means a change to an unrelated item does not refuse the plan, even one a `kind_validated` check reads (a Media path a Library names); apply validates again, so that check still holds.

### Bowerbird rewrites the whole file and keeps only its leading comments
**Chose:** render the item as YAML (keys sorted, multi-line strings as `|` blocks), keep the comment block a file starts with, and warn in the plan when an update drops other comments.
**Over:** a comment-preserving YAML editor.
**Because:** no maintained pure-Rust YAML library edits a document in place. Sorted keys make every rewrite the same, so a git diff shows only what changed. A header is where people put comments, and keeping it costs a few lines.
**Revisit if:** operators keep comments beside fields and lose them often.

### An item names its Secrets
**Chose:** a secret field holds a Secret's name; Config finds them from the kind's schema (`$ref` to `SecretName`). An item naming a Secret that is not set loads as `ignored`, `Secret <name> is not set`; plan does not refuse it. A set or delete republishes every kind.
**Over:** the value in the item, withheld from answers.
**Because:** no file, plan or diff can then hold a value, and an Indexer added before its key waits for it rather than failing the save ([secrets.md](secrets.md)).

### Disk is the truth; receivers refresh on apply
**Chose:** plan, list and get read the files every time; receivers get new items only after an apply or a restart.
**Over:** watching the directory.
**Because:** apply is the supported path; a hand edit or `git pull` still shows in plan and list.
**Revisit if:** Config is managed by GitOps (issue #1, unknown 7): then a reload operation or a watcher.
