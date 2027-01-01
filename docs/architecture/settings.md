# Settings

Settings are the keys that exist once per install, like `server.mode`, and they are kept in one file, `config/settings.yaml`. Read this before you add, rename or remove a key, change how a value is written, or touch what a save does. A key that is misread can delete files or start in the wrong mode, so a wrong value refuses the start.

A tracker, a profile and the library are not settings: each is a config item ([config.md](config.md)). `settings.yaml` is updated like the files of those, by patches. Two things here hold for both: how a value is written, and the one operation that saves, `settings_save`.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../diagrams/settings-dark.svg">
  <img src="../diagrams/settings-light.svg" alt="At start a flag wins over an environment variable, which wins over settings.yaml, which wins over the default. The result is checked: a wrong value refuses the start, and a key no field names is left out and named in the log. A save builds the same check from the changed file. An error writes nothing. A save that passes is written, then applies at once, or restarts Bowerbird in place after 3 seconds when a changed key needs it.">
</picture>

A start merges the sources and builds each crate's section from them. A save does the same with the changed file, so a save can never write what the next start would refuse. Most keys then apply at once. The few that need a restart are [in a table below](#a-save-applies-live-a-restart-is-declared-per-key).

## Where a value comes from

### Each crate claims its own section
**Chose:** a crate defines `<Area>Settings: SettingsSection`, and the binary claims it with `settings.section()?`. `Settings::finish` puts the schema together and names each key no section has.
**Over:** one `Settings` struct with a field per crate.
**Because:** the same reasons as [explicit registration](operations.md#explicit-registration-one-line-per-crate). The cost: a file that fails to load must be repaired from its error alone, since `settings_get` answers only once Bowerbird runs.

### One settings file, which Bowerbird rewrites
**Chose:** `config/settings.yaml` in the state folder is the only file. A save reads it, changes its own keys, checks the result and writes the file whole. A reset removes the key, so it takes its default. The running settings come from the last start or save, so a hand edit made while Bowerbird runs takes effect at the next of either. A save is refused (`conflict`) if another came after it was checked, and refused while the file cannot be read.
**Over:** a second file of saved values on top of it; a `--set` flag; a table in the store; writing the file from memory, which loses a hand edit.
**Because:** one file gives one answer to "where is this set". With two, a reset had to save the default over the file's value, and one such reset turned the download client off. The cost: comments are lost at the first save. A read-only file (a ConfigMap) makes every save fail, so such an install sets its keys by environment.
**Revisit if:** an install needs `settings.yaml` read-only and saves from the page.

### A value is in the file only after a person set it
**Chose:** `settings.yaml` holds what was saved, and no default. A new install has only `server.mode: shadow`. A new default applies at the next start. Its patch has only a note, which Activity shows.
**Over:** writing every default into the file; a table of old defaults.
**Because:** a file that holds only choices says which are the person's, so an update never has to guess.

### Environment keys nest with `__`
**Chose:** `BOWERBIRD_<SECTION>__<KEY>` sets a key, wins over the file and pins the key. The section's schema gives the value its type, so a string field keeps `"5"`. `--log-level` is the one setting with a flag, and wins over both.
**Over:** a single `_`.
**Because:** keys contain `_` themselves.

### A key no field names is left out and named in the log
**Chose:** a field is one key as `settings_get` and `config_schema` serve it. A start goes on without these, one WARN line each, with the file or variable and the known key it resembles: the nearest by letters changed, at most a third of them.

- a key in a config file that no field names;
- a `BOWERBIRD_*` variable with `__` that sets no key;
- a setting's name typed with one `_` where `__` belongs.

`settings_save` refuses such a key in its input. One in `settings.yaml` stays there through a save. One in a config item goes when that item is saved.
**Over:** refusing the start; naming every `BOWERBIRD_*` variable, since Kubernetes sets `BOWERBIRD_SERVICE_HOST` and `BOWERBIRD_PORT` for a Service named `bowerbird`.
**Because:** a file from a newer Bowerbird holds keys this one does not know, and a release never stops a working install. A key a release renames or removes is carried by [its patch](config.md#a-release-changes-a-file-by-a-patch).

### A setting that is only missing never stops the start
**Chose:** `SettingsSection::needs` lists what each feature that is on lacks. A start goes on with the feature off, and a `setting_needed` warning names each key. A save that adds a need is refused; one there before refuses no save about something else. `validate` holds only what a value may be, and still stops a start.
**Over:** refusing the start, as `validate` does.
**Because:** a save is checked with the environment. Once the environment that set `auth.oidc.issuer` is gone, the file alone lacks it, and no page is up to fix it on. The cost: whatever reads a section must keep a feature with a need off. `Auth::password_sign_in` lets a password in while the sign-in provider does not run, and `Prowlarr::refresh` removes no tracker over half a connection.

### The environment sets no secret field
**Chose:** a variable for a secret field, alone or inside a group set whole, is left out at start. It gives one WARN line and an `unknown_key` warning, both naming only the key (`environment: <key>`). A secret field is never pinned, even inside a pinned group, so the page can always fill it.
**Over:** a pinned secret field that only `bowerbird secret set` can fill.
**Because:** a secret must not sit in plain text in the environment. It is typed on the page and sealed before it is stored ([secrets.md](secrets.md)).

### A secret field holding no name is left out at start
**Chose:** a secret field holds a secret's name ([secrets.md](secrets.md#a-field-holds-a-name)). When `settings.yaml` holds something else there, the start goes on without the field. Nothing says so, since nobody edits the file by hand. The next save removes the field from the file. A required one (`auth.oidc.client_secret`) then names its own place and reads Not set until the secret is filled.
**Over:** stopping the start, as a known key of the wrong type does.
**Because:** such a value is most likely a secret typed in by hand (invariant 6). The start must not serve, log or repeat it, and it must still start. The cost: the setting runs at its default until the name is fixed.

### Pinned keys are the section's to name
**Chose:** `SettingsSection::PINNED` lists the keys no operation may change, each with a reason. A key set by the environment or a flag is pinned too, since a saved value would not apply. A page shows a pinned key's value as text, and a pinned group says so once.
**Over:** one list in the settings crate.
**Because:** the crate knows which of its keys could lock a person out.

### YAML through serde-saphyr
**Chose:** `serde-saphyr`: pure safe Rust, actively maintained, and its syntax errors carry line and column.
**Over:**

| Crate | Why not |
|---|---|
| `serde_yaml` | deprecated |
| `serde_yml` | unsound, abandoned |
| `serde_yaml_ng`, `serde_norway` | forks still on `unsafe-libyaml`, a C-to-Rust translation |
| `yaml_serde` | the same translation, one author |
| `noyalib` | one author, new |
| `saphyr` | a team, but no serde support yet |

**Because:** it is the only one of these that is safe, maintained and works with serde.
**Revisit if:** `saphyr` gains serde support ([#153](https://github.com/saphyr-rs/saphyr/pull/153)), since `serde-saphyr` is one person; or it stops being maintained.

## Which keys exist, and their names

### Internal limits are constants, not settings
**Chose:** a limit nobody would change is a `#[serde(skip)]` field whose `Default` is the constant, or a struct that is no section at all. A test sets it on the struct. Examples: the time to connect, cache sizes and ages, the metadata sources' addresses, how the worker paces itself, the log format.
**Over:** a key, a form field, a tooltip and an environment variable for each.
**Because:** every key is a name a release must keep and a field a person reads past. The cost: changing one takes a build.
**Revisit if:** people ask to change one: then it becomes a key.

### Every key is `section.name`
**Chose:** a key sits under the section the page shows it in, and pages show it whole.

- A setting is under its section in `settings.yaml`.
- A tracker's key is plain under `tracker.` (`tracker.url`, `tracker.search_for`). Only `rate_limit`, `remove_seeded` and `cross_seeding` are groups. The page's headings are not in the keys.
- A tracker's sign-in values are plain keys too (`api_key`, `username`), named by its adapter's `access`. An adapter may not name one a tracker already has. `config_schema` serves them as one field, `*`. A switch, a list or a group there is an unknown key.
- The library, a profile, an adapter, a Jellyfin server and a Plex server are each edited as one form. Their keys are bare.

**Over:** bare keys on a page beside prefixed ones; a middle level named after the page's heading (`tracker.access.api_key`).
**Because:** one rule for every key is easy to guess from.

### A key's first word is a page or a group a person knows
**Chose:** a key says what it does, under a word the pages use: `scoring.wait_for_better`, `pruning.keep_activity`, `storage.allow_unchecked_files`.
**Over:** a key named after the area of the code that reads it (`engine.choose_after`).
**Because:** a person looks for a setting by where it is shown and what it does.

### An on/off setting that names a feature is `enabled`
**Chose:** `tracker.enabled`, `server.metrics.enabled`, `auth.password.enabled`, and `enabled` on a schedule. A key that itself says what is done stays as it is: `tracker.check_new_releases`, `storage.allow_unchecked_files`.
**Over:** `on`; the feature's bare name as the switch.
**Because:** a person who learned one switch knows them all.

### A renamed key has no alias
**Chose:** a key has one name. A release that renames one gives the file a patch whose `shape` moves the value ([config.md](config.md#a-release-changes-a-file-by-a-patch)). Stored records are read by `was` in `text_enum!` and `#[serde(alias)]`.
**Over:** aliases in config; a table of old names.
**Because:** an alias is a second name everyone must know forever. A patch runs once and keeps the values a person set.
**Revisit if:** a release renames a setting that the environment sets. No patch reaches a variable.

### Fields come from the JSON Schema, on the server
**Chose:** a `Field` is read from the schemars schema, with defaults from the section's `Default`. `settings_get` and `config_schema` serve them. What cannot be told as a field (one of several objects) is `any`, edited as JSON.
**Over:** the page reading JSON Schema itself; a list written by hand.
**Because:** a new key appears on its page without a UI change, and agents read the same description.

## How a value is written

No key names its unit; the value does. Each form refuses a bare number, and its error shows the right form.

| Form | Is | Like | Used for |
|---|---|---|---|
| `Span` | a length of time | `15m`, `7d`, `1w2d` | waits, and how often something runs |
| `Size` | bytes, in powers of 1,000 | `700MB`, `1.5TB` | sizes |
| `Rate` | a size per hour of running time | `1.8GB/h` | a profile's levels |
| `Percent` | a share | `20%` | tolerance |
| `Frequency` | a count per span | `6/m`, `1/2h` | limits on calls |

### A length of time is a span; no key names its unit
**Chose:** how often something runs is a span too, the time between two runs; a frequency is only a limit on calls. A `Span` is whole numbers with units, largest first (`1w2d`, `5d12h`, `2h15s`, `0s`). A week is 7 days and a day 24 hours. It keeps its parts as written, so `7d` reads back `7d`. Two spans are equal by length. A bare number, a fraction, a negative or an unknown letter is refused.
**Over:** one fixed form (`7d` shown as `1w`, `90d` as `12w6d`); the unit in the key; seconds as a bare number.
**Because:** one time format everywhere: Go's duration, extended with days and weeks. Only keeping the parts lets both `7d` and `1w2d` read back as written.

### A size, a size per hour and a share name no unit in the key
**Chose:** a `Size` or `Rate` is written in the largest unit it fills, so `1500GB` reads back `1.5TB` and `0.7GB/h` reads back `700MB/h`. A space, a lowercase or binary unit (`GiB`) and anything finer than a byte are refused.
**Over:** keeping the parts as written, as a span does; binary units; a number of bytes.
**Because:** people and pages count in powers of 1,000. Whole bytes, not a float of GB, keep a rate exact, and writing it in the largest unit leaves one form per value.

### A count per time is a frequency, and a quota counts a day
**Chose:** a `Frequency` is a whole count, `/` and a span, without the `1` of a one-unit span: `6/m`, `1000/d`, `1/2h`. A rate limit's `daily` takes only a day (`1000/d`).
**Over:** a quota over any span; `daily: 1000` with the day implied; keys like `calls_per_minute`.
**Because:** the stored rate limit counts a UTC day (`quota_day`), and a quota over another span would need a new stored window. Writing the day keeps one form for every count per time.

### A measured size is a `Size` to three significant digits
**Chose:** a measured size is a `Size` rounded half up to three significant digits: 1,374,191,851 bytes is `1.37GB`. A measured rate rounds the same way, unless an end of its level has more places. Text already stored in events and jobs keeps its old form (`65.8 GB`).
**Over:** one decimal in the unit, which writes `658.2MB` but `1.4GB`; two sizes in the unit of the larger; rewriting stored reasons.
**Because:** a measured size is never a round number. Three digits are as close in every unit, and it is the form a setting uses.

### A reason writes a rate as `Rate` writes itself
**Chose:** a reason or a job step writes a level's end and a measured size per hour as a `Rate`: `818MB/h, min 1.5GB/h`.
**Over:** a float of GB with its own writer; rewriting stored reasons.
**Because:** a reason and the profile editor then show one value in one form.

### A level's two-hour sizes are exact
**Chose:** `profile_list` serves a level's `two_hours` as sizes, each exactly twice its rate.
**Over:** `Size::measured`, which rounds to three digits.
**Because:** these are not measured. The page halves them back into the rates it saves, so `2.123456789GB/h` must not come back as `2.125GB/h`.

### A served measured value names no unit; a stored record served whole keeps its name
**Chose:** a measured value in a type that is only served is a `Size`, `Span` or `Rate` under a plain key: `ttl`, `rate`, `free`. It is exact, and a page rounds it. Three stored records are served whole and keep their stored names:

- `DownloadFigures`: `bytes_per_second`, `upload_bytes_per_second`
- `MediaFile`: `declared_bytes`, `running_seconds`
- `PartMetadata`: `running_minutes`

**Over:** a served copy of each record under new names; renaming them in the store.
**Because:** a stored key is not renamed lightly ([rust.md](../conventions/rust.md#stored-records)), and a second type per record would be two shapes of one thing to keep in step.

## Saving

### One write for settings, config and secrets
**Chose:** `settings_save` is the only operation that sets a setting, a config item or a secret. `secret_remove` removes a secret. Saves run one at a time, inside the store's call:

1. Check every change: a setting against the last save, a config item against its file as it is now. Any error, and nothing is written.
2. Set the secrets, before the items that name them.
3. Write each config file that changes, by rename, with `config.updated` in one store transaction.
4. Write `settings.yaml`, then its `config.updated`.
5. Remove the secrets nothing names any more.

**Over:** a plan and an apply operation beside it, with a hash of the files read; a separate operation to set a secret; a staging folder swapped in whole.
**Because:** one page can hold all three (trackers: the items and the `trackers` settings) and its Save is one action. An agent learns one way to change anything, and every error comes back by key. A failure or crash partway leaves what came before it: a secret nothing names yet (listed under Settings > Advanced), or some files written and no event. Since everything was checked first, only an I/O failure can do that.
**Revisit if:** saves across many files fail partway in practice.

### A save checks by building every section again
**Chose:** a save builds every section from the changed file under the same environment, with the code a start runs, `SettingsSection::validate` included. It also refuses each new one of `SettingsSection::needs`.
**Over:** checking the changed keys against the JSON Schema.
**Because:** a start that refuses the file is the failure to prevent, and only the start's own code knows every rule.

### A save of one key writes a group without a default whole
**Chose:** when a key is inside a group whose type has no default (a rate limit), the save writes the whole group. It keeps the file's group, or fills one from the defaults if the file has none.
**Over:** writing only that key; giving every such type a default.
**Because:** the page saves each key on its own, and the type refuses a group with a key missing. The cost: the group's other keys stay at the defaults of the day it was saved.
**Revisit if:** a later default for such a group must reach installs that saved one of its keys.

### A save applies live; a restart is declared per key
**Chose:** a key applies at once unless its section lists it.

- Each section is one watch channel. A component holds a `Live<S>` and reads it at use, or rebuilds on `changed()`.
- A key on the section's `RESTART` list, with a reason of at most 60 characters, makes the save restart `serve` in place with `exec`. Such a save publishes nothing, so no reader sees half of it. `restarting` says so until the new process answers.
- No save changes a pinned key. A secret field inside one can change, and restarts too.
- Config items always apply at once, through their receivers.

**Over:** a restart for every save; an `RwLock` or `arc-swap` per section; exiting and leaving the restart to a supervisor.
**Because:** restarts are kept to a minimum, and what still needs one is an explicit list with reasons. Sessions, the live stream and jobs survive the `exec`. It needs only `/proc` and `execve`, which work with no capabilities and no new privileges (`crates/bowerbird/tests/restart.rs`; [ci.md](ci.md) runs it on the published image). If the `exec` fails, the process exits non-zero after the save is written, so a restart policy is the fallback.
**Revisit if:** a restart key starts to change often.

These keys need a restart or are pinned:

| Key | Applies | Why |
|---|---|---|
| `server.mode` | restart | Shadow is read once at start |
| `server.listen` | next start; pinned | could leave no way in |
| `auth.aws` | restart | Built once at start |
| `auth.cloudflare_access` | restart | Built once at start |
| `auth.google_iap` | restart | Built once at start |
| `auth.oidc` | restart | Built once at start |
| `auth.pomerium` | restart | Built once at start |
| `auth.provider` | restart | Built once at start |
| `server.public_url` | restart | Built once at start |

### A restart waits 3 seconds and the server counts it
**Chose:** `serve` waits `RESTART_HOLD` from the first save that needs a restart, and sends a `restarting` nudge each second. A later save does not move it. `settings_save` answers `restart_in`, and `system_info.started_at` tells the new process from the old.
**Over:** restarting at once; the page counting on its own clock.
**Because:** every open page sees the restart coming, not only the one that saved, and a page with a wrong clock still shows the server's count. `version`, `commit` and `mode` are the same after an `exec`, so they cannot tell the two apart.
**Revisit if:** saves that restart come so often that 3 seconds each matters.

### The download client is rebuilt at its first use after a save
**Chose:** each use asks for the client `downloads.client` and its section name now. If the section changed, a new client is built and logs in again. A call that holds the old one finishes on it. Downloads already added under the old client, `url` or `category` stay there, as after a restart. A job whose download is in the other client (`JobRecord::client`) lets go of it and refuses nothing. A `fetch` that runs across the save adds under the new values.
**Over:** a task that waits on `changed()` and swaps the client in.
**Because:** a task would leave a moment after the save when the next call still reaches the old address. Building is cheap: no call goes out until the client is used.
