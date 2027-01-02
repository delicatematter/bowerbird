# Config

Config is everything a person can have several of or fills in as one form: trackers, adapters, profiles, the library, media servers. Each kind is one YAML file. Read this before you add a kind, a check on one, or change what Bowerbird ships. Without it, an update could overwrite what a person changed, or a typed-in secret could be shown back.

Keys that exist once per install are settings ([settings.md](settings.md)). How a value is written, and `settings_save`, the one operation that writes both, are described there.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../diagrams/config-dark.svg">
  <img src="../diagrams/config-light.svg" alt="How an item reaches the code that uses it. At start, every file is read and brought through its patches. An error of a start check refuses the start and writes nothing. An item that fails its own check is left out, with a warning. A save checks the changed items and those that name them; an error writes nothing. Items that pass go to their receivers, in the order the kinds were claimed.">
</picture>

A crate describes a kind in [two files](#each-kind-has-two-files-its-description-and-its-patches), and the binary claims it. From then on the crate holds a receiver with the items that passed their checks. A start and a save run the same checks. They differ in what an error does: a start leaves the item out and goes on, unless [a start check](#a-list-of-checks-refuses-a-start) needs it, and a save writes nothing.

## Files

### Config is files, not database rows
**Chose:** YAML files are the source of truth, changed through one checked write (`settings_save`).
**Over:** items edited on a page and stored in the database.
**Because:** agents manage config. They need checks and a history, and people need to be able to read it.

### One file per kind, with the version of its last patch
**Chose:** `config/<name>.yaml`, where `name` is `ConfigKind::FILE`. After a start, all nine are there:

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
**Because:** a version per file lets a backup of one file go back alone, and its patches apply to it alone. A missing file is never read as an empty kind ([What is refused and what is off](#what-is-refused-and-what-is-off)).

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

### A setting is in the file only after a person set it
**Chose:** `settings.yaml` holds no default ([settings.md](settings.md#a-value-is-in-the-file-only-after-a-person-set-it)). One section there is Bowerbird's own ([why](settings.md#a-section-bowerbird-writes-itself-is-on-no-page)). A release that changes one edits no file.

| What the person did | In the file | Once a release turns the default from false to true |
|---|---|---|
| never set it, or reset it | no key | true |
| set it to true | `true` | true |
| set it to true, then to false | `false` | false |

A shipped profile, adapter or automation is in its file whole, since a person can edit and delete it like their own. So an update of one needs a patch.

### A save can say what it read
**Chose:** a change may carry `was`, the item as the caller read it. Then only the caller's own edits are put onto the item as it is now, and an edit to a part someone else changed since is refused by field. Without `was`, the item is replaced whole.
**Over:** the last save wins, always; refusing any save of an item that changed at all.
**Because:** two pages open on one item each keep what they changed. The cost: an agent that sends no `was` overwrites a hand edit made since its `config_list`.

## Updates

### A release changes a file by a patch
**Chose:** each file has its own list of `ConfigPatch`, in [the patches file of its kind](#each-kind-has-two-files-its-description-and-its-patches). A file at version 6 whose list has 7 entries lacks the last one. A new install writes the shipped files at the newest version. No patch reads another file.

```rust
ConfigPatch {
    note: "Larger 2160p films pass",
    changed: &[Changed::Field {
        item: "2160p-compressed",
        field: "levels",
        from: "[{resolution: 2160p, max: 23GB/h}]",
        to: "[{resolution: 2160p, max: 25GB/h}]",
    }],
    migrate: None,
}
```

- `note` is one line for Activity. A changed default of a setting has only this.
- `changed` holds each shipped field that changed, as YAML, and `Changed::NewItem` with the id of each item the release adds. An adapter's `source` is a raw string with the whole block, from its `|`. A field that is not set has an empty text.
- `migrate` is a function that turns an item from the old format into the new one, a person's own item too.

**Over:** storing the shipped items of every version; a table of hashes; a hand-written step per change.
**Because:** the diff of a release shows each old and new value, and a file can lack any number of patches.

### Patches run one after another
**Chose:** each patch a file lacks runs on what the one before it left: first its `changed`, then its `migrate`. New items come last, from the shipped file. At the end each of the person's values that is not what ships gets one warning.
**Over:** one step from the oldest version to the newest.
**Because:** each patch sees the file in the format it was written for. Take a release that changes a value, a second that renames its key, and a third that changes the value again. In one step, the first value has no key to be compared under. Run in order, an install that skips releases ends with the same file as one that took each.

### An update compares each field with what was shipped
**Chose:** the comparison is one level deep, the fields of an item: `levels` of a profile is one field, and so are the `source` of an adapter and the `conditions` of an automation. Values are compared as the kind reads them, so `3GB/h` is `3000MB/h` and the order of keys has no effect. A value that stays is not rewritten.

| The person's field | After the update |
|---|---|
| is `from` | `to` |
| is `to` | as it is |
| is neither | theirs, with an `update_conflict` unless it is what ships at the end |
| is in no patch | theirs |

| The item | After the update |
|---|---|
| new | added |
| new, under an id the person uses | theirs; the new one is not added, and later patches of that id compare with theirs |
| deleted or renamed by the person | stays so |
| the person's own | only `migrate` applies |
| ships no more | stays; a new install does not get it |
| ships under a new id | the new one is added, and the old one stays, since titles and trackers name it |

Bowerbird ships no trackers, lists, servers or media paths, so in those files and in the settings only `migrate` changes anything.
**Over:** merging inside a field; holding back the whole item; never updating an edited item.
**Because:** a line-by-line merge of a script can run and be wrong. A field is either the person's or ours, so nobody has to check a mix.

### An update never stops an item that worked
**Chose:** after the last patch, `hold_back_what_breaks` runs every check on the updated items. An item whose new values would make it fail, or an item that names it, keeps all of the person's values. Each of them that is not what ships gets its `update_conflict`. `migrate` still applies.
**Over:** taking the new values and turning the item off.
**Because:** an update can come at night, with nobody there. A tracker that worked goes on, and the person picks later.

### A conflict keeps the person's value
**Chose:** an `update_conflict` names the item and the field, and shows the two values. A profile's or a script's other fields are updated.

| The person | Result |
|---|---|
| Keep yours | the warning closes |
| Use ours | the field gets the shipped value by an ordinary save, and the warning closes. A value that would fail is refused with its error |
| nothing | theirs stays in use |

A later release that changes the field again asks again.
**Over:** ours first, with a way back.
**Because:** a person's value is there on purpose, and a new profile can replace files.

### `migrate` runs at every start, on every item
**Chose:** the version of a file decides only which `changed` run. Every `migrate` of its list runs at every start, on the parsed YAML, before an item becomes a struct. A start that changes nothing writes nothing and logs nothing. No other code knows an old key.

So a `migrate` has to be safe on an item in any format:

| The item has | `migrate` |
|---|---|
| no old key | changes nothing and succeeds |
| the old and the new key | keeps the new one and removes the old one |
| a value it cannot read | returns an error that names the key and the value. It never panics |

A value never changes its meaning under the same key: that is a new key. The name of a key that is gone is not used again in the same place. Otherwise the next start would convert a value that is already right.

A secret stays in its section: a settings secret's name starts with the key of its section, so one that moves is dropped at the start.

`move_key` does all of this for one key that becomes another, with a conversion. An item whose `migrate` returns an error stays as it was, and has failed its own check with that error. [What is refused and what is off](#what-is-refused-and-what-is-off) then decides.
**Over:** running a `migrate` only on an older file; a mark per item.
**Because:** an item in an old format gets into a new file: pasted from a backup or a forum, or saved by an older Bowerbird. The version of the file says nothing about it.

### A key changes only when a feature needs it
**Chose:** a key gets a new name or form only with a feature that cannot be read or written in the old one.
**Over:** a better name whenever one is found.
**Because:** each change is a `migrate` that stays forever and runs at every start, and a name that no one can use again. Notes, scripts and agents use the old name too.

### Change what ships, step by step
To change a field of a shipped item:

1. Edit the item:

   | Item | Its file | Its patches |
   |---|---|---|
   | a profile | in `bowerbird-profiles/profiles/` | `profile_config_patches.rs` |
   | an adapter | in `bowerbird-trackers/adapters/` | `adapter_config_patches.rs` |
   | an automation | in `bowerbird-automations/shipped/` | `automation_config_patches.rs` |

2. Add a `ConfigPatch` at the end of `PATCHES` in its patches file. `from` is the value before your edit, and `to` the value after it.
3. Add or renew the folder `new-install` under the version of the release that comes ([Samples](#patches-are-tested-on-whole-config-folders)): start this Bowerbird, built with `--features bowerbird-trackers/testing`, on an empty config folder and copy the nine YAML files it writes there. The tests have the made-up adapters of that feature.

To add an item, add its file, its line in the crate's `SHIPPED` and a patch with `Changed::NewItem`. To stop shipping one, delete its file and its line, with no patch.

A shipped automation has more rules, since a person's `conditions` and `enabled` decide what it does to their library:

- A patch does not change `enabled`. One the person turned off would be on again.
- A patch does not switch it between conditions and code. Code runs in place of the conditions, a person's too.
- A patch gives it no new action. The action would run on the person's conditions.
- It does not come back under a new id. The new one would be on beside the one the person turned off.

Ship another automation instead, for something else.

To rename or remove a key, or to give its value a new form:

1. Change the struct in `<kind>_config.rs`, or the section of a setting. Give the key a new name.
2. Change the shipped items to the new format.
3. Add a `ConfigPatch` with a `migrate` at the end of `PATCHES` in `<kind>_config_patches.rs`, with `move_key` where that is enough.
4. Add a whole folder of samples in the new format, under the version of the release that comes.

To drop a choice or tighten a limit, add a `migrate` that gives an item with the old value a new one. Without it, an install that has the value does not start, or its item is off.

To add a config file, add the [two files](#each-kind-has-two-files-its-description-and-its-patches) of its kind, and the kind to `kind_files` in `start.rs`. An older install gets it at its next start, as any missing file.

To add a key, give it a default. To change the default of a setting, add a patch with only a `note` to `settings_config_patches.rs`.

A released patch is never edited, moved or removed, and neither is a sample of a released version. A new patch goes after the released ones, also when git merges two branches.

### Patches are tested on whole config folders
**Chose:** `crates/bowerbird-config/tests/fixtures/config/<version>/` holds config folders with all nine files, in the format of that version. Every test of the patches starts from one.

| Sample | Holds |
|---|---|
| `new-install` | what a new install has, with no edit |
| `full` | every key set |
| `lowest`, `highest` | each limit at its lowest and at its highest value |
| `choices-1` to `choices-3` | every choice of a field that no other sample picks |
| `minimal` | as few keys as possible |
| `tuned` | changed levels, tolerance and points |
| `own-script` | an adapter of the person's own, an edited one, and trackers |
| `own-items` | the person's own profiles and automations |
| `by-hand` | other units, another order of keys, and comments |

`every_older_config_starts_and_keeps_what_the_person_set` starts on each folder of each version, then sets the version of its files back and starts again. It fails when:

- a start is refused, or an item is off;
- a value of the person is gone. One that a `migrate` converts is named in `REPLACED`;
- the second start changes an item;
- `new-install` does not end as what ships: a shipped item edited with no patch, a wrong `from`, a misspelled id;
- a secret of the settings is dropped;
- the schema has a key that no sample sets, a choice that none picks, or a limit that none is at. A limit that only `validate` knows is not in the schema: put both of its ends in `lowest` and `highest` by hand.

`the_newest_version_of_each_file_has_a_new_install_sample` fails when a patch is added without a `new-install` folder. That folder is how a later edit of a released patch, or a change in their order, is found: it then ends with other values than what ships.

**Over:** configs made up in each test; code that still reads an old format.
**Because:** a made-up config has only what its author thought of. The folders are what a person has on disk, and each goes through every patch that comes after it.

### The event comes before the file
**Chose:** a start stores one `config.updated` for each file it changes, by `Bowerbird <version>`, with the versions, the notes, each changed value and each field held back with its warning. Then it writes the files. No file is written before every start check passed.
**Over:** one transaction over the store and the files, which no filesystem gives.
**Because:** a start that stops between the two runs the same patches again at the next. Activity then shows the update twice, and no edit is lost.

## Starting

### What is refused and what is off
**Chose:** one question decides for a missing file, a wrong value and an unknown key: can Bowerbird run safely without it? `REQUIRED` in `file.rs` is the list of the files it cannot, each with its reason. The refused start prints the reason of a missing one.

| File | Without it |
|---|---|
| `settings.yaml` | Bowerbird runs on values that nobody chose |
| `library.yaml` | Bowerbird does not know where the media files are |
| `profiles.yaml` | titles have no rules for the releases they take |

| What is wrong | In one of these three | In any other file |
|---|---|---|
| the file is missing | refused | the file is made as a new install has it. Its `config.updated` says so |
| a wrong value or an unknown key | refused | the item is off, with an `item_off` warning |
| the file cannot be read, or its key is missing | refused | refused |

A new install is one without a database: its start writes all nine files. With a database there, the setup is done and the table holds. All checks run on a file that was made new, so a tracker on an adapter that was only in the lost file refuses the start.

A file that goes missing while Bowerbird runs is not made new: a save of its kind is refused, since it would put one item in the place of all the others.

Across items:

| What is wrong | The start |
|---|---|
| a title names a profile that is not there, or a tracker an adapter | refused |
| a profile with no levels, no media path, a secret that is not set, a server that does not answer | goes on |

**Over:** refusing the start for any error; starting on whatever can be read.
**Because:** a tracker, adapter, list, automation or server that is off or gone does nothing, and the rest works. An update of ours can break such an item at night, and then there has to be a page to fix it on.

### An unknown key is a wrong value
**Chose:** a key that no field names, after every `migrate` ran, is an error of its item like any other. The error names the file, the key and the known key it looks like: `config/settings.yaml: server.mod: unknown key, did you mean server.mode?`. A save refuses it too.
**Over:** leaving the key out and logging it; a rule of its own.
**Because:** a misspelled key is a value the person believes is set. An automation without one of its conditions holds for more titles, and it can delete files.

### A list of checks refuses a start
**Chose:** `START_CHECKS` in `start.rs` is everything about config that refuses a start. Each is a function from the loaded sources to errors. All run, so one start names every fault, and a refused start writes nothing.

| Check | Refuses |
|---|---|
| `files_are_readable` | a required file that is missing, and any file that is empty, not valid YAML or without the key of its kind (`trackers:`). A key with nothing under it holds no items |
| `settings_are_valid` | a wrong value in `settings.yaml`, and `server.mode` missing |
| `required_items_are_valid` | a library or a profile that fails its own check |
| `titles_have_a_profile` | a title on a profile that is not there |
| `trackers_have_an_adapter` | a tracker on an adapter that is not there |

A file that cannot be written ends the start too, with the system's error.
**Over:** a list of config paths that block; a `blocks_start` mark on a kind.
**Because:** a check that reads what is there cannot name a path that moved.

### A file from a newer Bowerbird starts
**Chose:** a file whose version is higher than this build's runs no patch. It is read as it is, and a `newer_file` warning names the Bowerbird that wrote it.
**Over:** refusing the start; patches that run backward.
**Because:** going back a version is how a person gets away from a broken one. A key that only the newer one knows is an unknown key, and [refuses the start or turns its item off](#an-unknown-key-is-a-wrong-value).

## Kinds and their checks

### Each kind has two files: its description and its patches
**Chose:** `<kind>_config.rs` describes the kind, and `<kind>_config_patches.rs` beside it holds its `PATCHES`. `<kind>` is the kind's `KEY`. A kind with no patch yet has an empty list.

| File | Kind | Both are in |
|---|---|---|
| `settings.yaml` | `settings` | `bowerbird/src/` |
| `library.yaml` | `library` | `bowerbird-core/src/` |
| `profiles.yaml` | `profile` | `bowerbird-core/src/` |
| `adapters.yaml` | `adapter` | `bowerbird-trackers/src/` |
| `trackers.yaml` | `tracker` | `bowerbird-trackers/src/` |
| `lists.yaml` | `list` | `bowerbird-lists/src/` |
| `automations.yaml` | `automation` | `bowerbird-automations/src/` |
| `plex_servers.yaml` | `plex_server` | `bowerbird/src/events/` |
| `jellyfin_sinks.yaml` | `jellyfin_sink` | `bowerbird/src/events/` |

The description is the structs of an item with their methods, defaults and checks. It includes the checks [added at claim time](#crates-add-checks-to-a-kind-at-claim-time), except the library's: those look at the disk, and are in `bowerbird-library`. What is done with an item, such as a call to a Plex server, is in other files, and so is the list of what ships (`SHIPPED`).

Each settings section is described in the crate that uses it (`SettingsSection`). `settings_config.rs` holds what a new install has.

**Over:** the library's and the profiles' patches in `bowerbird-library` and `bowerbird-profiles`; a plain `config.rs` in a crate with one kind.
**Because:** many crates use `Library` and `Profile`, so the structs are in core, and a patch belongs beside the struct it changes. One naming finds every pair.

### The kind contract lives in core
**Chose:** `ConfigKind` and `ConfigPatch` are in `bowerbird-core`, the files, the save and what runs the patches in `bowerbird_config::config`. The binary claims each kind with `config.kind::<K>()`.
**Over:** both in `bowerbird_config::config`, as `SettingsSection` is in `bowerbird-config`.
**Because:** profiles, trackers and the library belong to crates that should not depend on the store and config code just to describe a file and its patches. The orphan rule would forbid the binary from joining the two.

### Crates add checks to a kind at claim time
**Chose:** a crate can add a check when its kind is claimed (`kind_validated`).
**Over:** a validate method on `ConfigKind` that sees a context.
**Because:** core cannot see the rules or the script host. A closure carries what its crate needs without core naming it.

### A kind's check sees the kinds claimed before it
**Chose:** kinds load, are checked and reach their receivers in the order the binary claims them.

- A check reads the receivers of kinds claimed earlier, and the items of those kinds in the same save (`SaveItems`). So a tracker and its adapter save in one call.
- A save also checks again every item of each kind claimed after one it changes. It is refused if one would break. An adapter that any tracker in the file names cannot be deleted, whether that tracker is on or off.

**Over:** each kind declaring which kinds it names; checking the save twice; checking again only the items that name a changed one.
**Because:** the claim order in `main.rs` already had to put the named kind first for a load to pass. The cost: a kind claimed in the wrong order is checked against old items, and only a test shows it. The extra pass per save is cheap for items people write.
**Revisit if:** two kinds name each other, or the claim order stops being one list.

### A check of the disk runs only on a save, and only on what changed
**Chose:** `kind_checked` adds a check only a save runs, given the item it replaces. The library's refuses a new or moved media path whose folder is missing, not a folder, or unreadable, naming its `path`. A read-only folder saves, and the probe raises `read_only`.
**Over:** the folder check at claim time, which a load runs too.
**Because:** a drive not mounted at start would then drop the whole library and refuse every later edit of it. The scan already refuses a missing media path (`missing`).

## When something is wrong

### A bad item is skipped, not fatal
**Chose:** an item that fails its check is logged and left out of what receivers see. `config_list` shows it with its errors, and an `item_off` warning stands until it passes. The library and a profile [refuse the start](#what-is-refused-and-what-is-off) instead.
**Over:** failing the start for any error, as a wrong setting does.
**Because:** agents repair config through the running process, and one broken tracker must not stop the others.

### A refused value is never shown back
**Chose:** no error repeats the value it refuses.

- `config_list` answers an item as data, without the value of any field in its errors.
- A secret field that names no set secret says only `Secret is not set`, and hides the field's other errors.
- A YAML error carries no snippet, and no message quotes the value.
- One exception: an adapter's `source` error keeps Rhai's message, because the field is code and the error must point at the wrong token.
- Another: `move_key` quotes the value it cannot convert. Move a secret field without a conversion.

**Over:** the file's text beside the item; a marker in place of the value.
**Because:** a hand-edited file can hold a secret where its name goes, in a URL, or under an unknown key, and every answer, page and log line would repeat it (invariant 6). The field and the reason are what a fix needs. The cost: a comment or an unknown key is seen only on disk, and a real secret name whose value was deleted shows as an empty field.

### An item names its secrets
**Chose:** a secret field holds a secret's name. Config finds these fields from the kind's schema (`$ref` to `SecretName`).

- An item that names a secret that is not set loads as `ignored`.
- A save refuses a field that newly names a secret neither set nor set by the same save, without repeating the name. One already named stays.
- Setting or removing a secret publishes every kind again.

**Over:** the value in the item, withheld from answers; letting a save name a secret to be set later.
**Because:** no file or event can then hold a value ([secrets.md](secrets.md)). Many keys look like a name (a TMDB v3 key is 32 hex characters). So a name no secret answers to is most likely a value typed in the wrong field, and saving it would put it in plain text in the file and every answer.
