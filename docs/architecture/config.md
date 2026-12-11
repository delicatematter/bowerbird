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

### Apply is atomic per file, inside the store's call
**Chose:** plan, write each file by rename, and append `config_applied` in one store transaction while holding the store's connection.
**Over:** a staging directory swapped in whole.
**Because:** applies run one at a time, so the plan cannot go stale before the write. A failure partway leaves earlier files written and no Event; receivers still get what was written, and the next plan shows what remains.
**Revisit if:** applies across many files fail partway in practice.

### Disk is the truth; receivers refresh on apply
**Chose:** plan, list and get read the files every time; receivers get new items only after an apply or a restart.
**Over:** watching the directory.
**Because:** apply is the supported path; a hand edit or `git pull` still shows in plan and list. Claiming a kind reads its folder, so `--help` and `--server` read it too; unlike opening the store, that is read-only and cheap.
**Revisit if:** Config is managed by GitOps (issue #1, unknown 7): then a reload operation or a watcher.
