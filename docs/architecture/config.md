# Config

Config is everything a person can have several of or fills in as one form: trackers, adapters, profiles, the library, media servers. Each kind is one YAML file. Read this before you add a kind, a check on one, or change what Bowerbird ships. Without it, an update could overwrite what a person changed, or a typed-in secret could be shown back.

Keys that exist once per install are settings ([settings.md](settings.md)). How a value is written, and `settings_save`, the one operation that writes both, are described there.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../diagrams/config-dark.svg">
  <img src="../diagrams/config-light.svg" alt="How an item reaches the code that uses it. At start, every file is read and brought through its patches. An error of a start check refuses the start and writes nothing. An item that fails its own check is left out, with a warning. A save checks the changed items and those that name them; an error writes nothing. Items that pass go to their receivers, in the order the kinds were claimed.">
</picture>

A crate describes a kind, and the binary claims it. From then on the crate holds a receiver with the items that passed their checks. A start and a save run the same checks. They differ in what an error does: a start leaves the item out and goes on, unless [a start check](#a-list-of-checks-refuses-a-start) needs it, and a save writes nothing.

## Files

### Config is files, not database rows
**Chose:** YAML files are the source of truth, changed through one checked write (`settings_save`).
**Over:** items edited on a page and stored in the database.
**Because:** agents manage config. They need checks and a history, and people need to be able to read it.

### One file per kind, with the version of its last patch
**Chose:** `config/<name>.yaml`, where `name` is `ConfigKind::FILE`. All nine are always there:

```yaml
version: 1
edited_at: "2027-01-01T09:00:00Z"
trackers:
  harbor:
    name: Harbor
```

- `version` counts the patches applied to the file. The first is 1, and a file without the line is read as 1.
- `edited_at` is when a person or an agent last saved it, for a reader. No code reads it.
- The items are a map, and an item's key is its id. The library is one item, under `library:`. The settings' sections stand at the top.

**Over:** a file per item; an `id` field inside the item; a version for all files together.
**Because:** a version per file lets a backup of one file go back alone, and its patches apply to it alone. A missing file is a fault, never an empty kind.

### Disk is the truth; receivers refresh on a save
**Chose:** `config_list` and a save's check read the files every time. A save changes its own items in the file as it is then. Receivers get new items only after a save or a restart.
**Over:** watching the folder.
**Because:** `settings_save` is the supported way. A hand edit or a `git pull` still shows in `config_list`.
**Revisit if:** config is managed by GitOps: then a reload operation or a watcher.

### Bowerbird rewrites the whole file
**Chose:** a save writes the whole file as YAML with sorted keys and multi-line strings as `|` blocks. A comment in the file is lost.
**Over:** a YAML editor that keeps comments; keeping the comment block a file starts with.
**Because:** no maintained pure-Rust YAML library edits a document in place, and Bowerbird writes these files, not people. Sorted keys make a git diff show only what changed.
**Revisit if:** people keep commenting config files by hand.

### A save can say what it read
**Chose:** a change may carry `was`, the item as the caller read it. Then only the caller's own edits are put onto the item as it is now, and an edit to a part someone else changed since is refused by field. Without `was`, the item is replaced whole.
**Over:** the last save wins, always; refusing any save of an item that changed at all.
**Because:** two pages open on one item each keep what they changed. The cost: an agent that sends no `was` overwrites a hand edit made since its `config_list`.

## Updates

### A release changes a file by a patch
**Chose:** each file has a list of `ConfigPatch`, in the crate of its kind. A file at version 6 whose list has 7 entries runs the last one. To change a shipped item, copy its file to `before/<number>/`, edit the shipped file, and add:

```rust
ConfigPatch {
    note: "Larger 2160p films pass",
    before: &[("2160p-compressed", include_str!("../profiles/before/2/2160p-compressed.yaml"))],
    shape: None,
}
```

- `note` is one line for Activity. A changed default has only this.
- `before` holds each shipped item it changes, as its file was. An item it adds has an empty text there.
- `shape` renames or removes a key, or rewrites a value, in every item of the file, a person's own too.

A released patch is never edited or removed. The settings' patches are in `start.rs`.
**Over:** storing the shipped items of every version; a table of hashes; a hand-written step per change.
**Because:** the old text and the shipped file are all that a comparison needs, and the diff of a release shows both.

### An update compares each field with what was shipped
**Chose:** a shipped item that a patch names is compared once, field by field, from the file's version to this one. `levels` of a profile is one field, and so is the `source` of an adapter.

| The person's field | After the update |
|---|---|
| is as it was shipped | the new one |
| differs, and the release did not change it | theirs |
| is already the new one | as it is |
| differs, and the release changed it | theirs, with an `update_conflict` |

| The item | After the update |
|---|---|
| new | added |
| new, under an id the person uses | theirs; the new one is not added |
| deleted or renamed by the person | stays so |
| the person's own | only `shape` applies |
| ships no more | stays |

An `update_conflict` shows the two values. Keep yours closes it, and Use ours saves the shipped value into that field and closes it, so it has no Dismiss. Until then the person's value is in use. A later release that changes the field again asks again.
**Over:** merging inside a field; holding back the whole item; never updating an edited item.
**Because:** a line-by-line merge of a script can run and be wrong. A field is either the person's or ours, so nobody has to check a mix.

### The event comes before the file
**Chose:** a start stores one `config.updated` for each file it changes, by `Bowerbird <version>`, with the versions, the notes, each changed value and each field held back with its warning. Then it writes the files. No file is written before every start check passed.
**Over:** one transaction over the store and the files, which no filesystem gives.
**Because:** a start that stops between the two runs the same patches again at the next. Activity then shows the update twice, and no edit is lost.

## Starting

### A list of checks refuses a start
**Chose:** `START_CHECKS` in `start.rs` is everything about config that refuses a start. Each is a function from the loaded sources to errors. All run, so one start names every fault, and a refused start writes nothing.

| Check | Refuses |
|---|---|
| `files_are_readable` | a file that is missing, empty, not valid YAML or without the map of its kind (`trackers:`) |
| `settings_are_valid` | a wrong value in `settings.yaml` or the environment |
| `library_is_valid` | a library that fails its own check |
| `profiles_are_valid` | a profile that fails its own check |
| `titles_have_a_profile` | a title on a profile that is not there |
| `trackers_have_an_adapter` | a tracker on an adapter that is not there |

A file that cannot be written ends the start too, with the system's error.
**Over:** a list of config paths that block; a `blocks_start` mark on a kind.
**Because:** a check that reads what is there cannot name a path that moved. Without these the work itself would be wrong: a title with no rules, or a library with nowhere to put files.

### A file from a newer Bowerbird starts
**Chose:** a file whose version is higher than this build's runs no patch. It is read as it is, and a `newer_file` warning names the Bowerbird that wrote it.
**Over:** refusing the start; patches that run backward.
**Because:** going back a version is how a person gets away from a broken one. What this build cannot read is left out, or refuses the start by the checks above.

## Kinds and their checks

### The kind contract lives in core
**Chose:** `ConfigKind` (and `Library`) are in `bowerbird-core`, the files and the save in `bowerbird_settings::config`. The binary claims each kind with `config.kind::<K>()`.
**Over:** the trait in `bowerbird_settings::config`, as `SettingsSection` is in `bowerbird-settings`.
**Because:** profiles, trackers and the library belong to crates that should not depend on the store and config code just to describe a file. The orphan rule would forbid the binary from joining the two.

### Crates add checks to a kind at claim time
**Chose:** a crate can add a check when its kind is claimed (`kind_validated`).
**Over:** a validate method on `ConfigKind` that sees a context.
**Because:** core cannot see the rules or the script host. A closure carries what its crate needs without core naming it.

### A kind's check sees the kinds claimed before it
**Chose:** kinds load, are checked and reach their receivers in the order the binary claims them.

- A check reads the receivers of kinds claimed earlier, and the items of those kinds in the same save (`SaveItems`). So a tracker and its adapter save in one call.
- A save also checks again every item of each kind claimed after one it changes. It is refused if one would break: an adapter a saved tracker needs cannot be deleted.

**Over:** each kind declaring which kinds it names; checking the save twice; checking again only the items that name a changed one.
**Because:** the claim order in `main.rs` already had to put the named kind first for a load to pass. The cost: a kind claimed in the wrong order is checked against old items, and only a test shows it. The extra pass per save is cheap for items people write.
**Revisit if:** two kinds name each other, or the claim order stops being one list.

### A check of the disk runs only on a save, and only on what changed
**Chose:** `kind_checked` adds a check only a save runs, given the item it replaces. The library's refuses a new or moved media path whose folder is missing, not a folder, or unreadable, naming its `path`. A read-only folder saves, and the probe raises `read_only`.
**Over:** the folder check at claim time, which a load runs too.
**Because:** a drive not mounted at start would then drop the whole library and refuse every later edit of it. The scan already refuses a missing media path (`missing`).

## When something is wrong

### A bad item is skipped, not fatal
**Chose:** an item that fails its check, or has a known key of the wrong type, is logged and left out of what receivers see. `config_list` shows it with its errors, and an `item_off` warning stands until it passes. The library and a profile [refuse the start](#a-list-of-checks-refuses-a-start) instead.
**Over:** failing the start for any error, as a wrong setting does.
**Because:** agents repair config through the running process, and one broken tracker must not stop the others.

### A refused value is never shown back
**Chose:** no error repeats the value it refuses.

- `config_list` answers an item as data, without the value of any field in its errors.
- A secret field that names no set secret says only `Secret is not set`, and hides the field's other errors.
- A YAML error carries no snippet, and no message quotes the value.
- One exception: an adapter's `source` error keeps Rhai's message, because the field is code and the error must point at the wrong token.

**Over:** the file's text beside the item; a marker in place of the value.
**Because:** a hand-edited file can hold a secret where its name goes, in a URL, or under an unknown key, and every answer, page and log line would repeat it (invariant 6). The field and the reason are what a fix needs. The cost: a comment or an unknown key is seen only on disk, and a real secret name whose value was deleted shows as an empty field.

### An item names its secrets
**Chose:** a secret field holds a secret's name. Config finds these fields from the kind's schema (`$ref` to `SecretName`).

- An item that names a secret that is not set loads as `ignored`.
- A save refuses a field that newly names a secret neither set nor set by the same save, without repeating the name. One already named stays.
- Setting or removing a secret publishes every kind again.

**Over:** the value in the item, withheld from answers; letting a save name a secret to be set later.
**Because:** no file or event can then hold a value ([secrets.md](secrets.md)). Many keys look like a name (a TMDB v3 key is 32 hex characters). So a name no secret answers to is most likely a value typed in the wrong field, and saving it would put it in plain text in the file and every answer.
