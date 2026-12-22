# Settings

### Each crate claims its own section
**Chose:** a crate defines `<Area>Settings: SettingsSection` and the binary passes `settings.section()?` to its `register`; `Settings::finish` composes the schema, and refuses a key no section has.
**Over:** one `Settings` struct with a field per crate.
**Because:** the same reasons as [explicit registration](operations.md#explicit-registration-one-line-per-crate). The cost: the fields exist only after the registry is built. A file that fails to load is repaired from its error alone: `settings_get` answers only once Bowerbird runs.

### Internal limits are constants, not settings
**Chose:** a limit no operator would change (timeouts, cache sizes and ages, the metadata sources' addresses and Rate limits other than TMDB's, worker and backlog search pacing, the log format) is a `#[serde(skip)]` field whose `Default` is the constant, or a struct that is no section at all; a test sets it on the struct.
**Over:** a key, a form field, a tooltip and an environment variable for each.
**Because:** every key is a name a release must keep and a field a person reads past (#747). The cost: changing one is a build. A section left with no key is not claimed, so it is not on a page.
**Revisit if:** an project asks to change one; then it becomes a key again.

### Relative paths start in the state folder
**Chose:** `settings.yaml` is read from the state folder ([secrets.md](secrets.md#four-folders-each-a-fixed-path-and-one-flag)); `SettingsSection::resolve_paths` joins each relative path onto that folder, so a section holds the real paths.
**Over:** each crate resolving paths itself at startup.
**Because:** the working directory in the image is `/`.

### Environment keys nest with `__`
**Chose:** `BOWERBIRD_<SECTION>__<KEY>`; variables without `__` are not settings. Their values are typed by the section's schema, so a string field keeps `"5"`.
**Over:** a single `_` separator.
**Because:** keys contain `_` themselves.

### One settings file, which Bowerbird rewrites
**Chose:** `settings.yaml` in the state folder is the only file; `settings_save` rewrites it whole, and a reset removes the key so it takes its default. The environment wins over it and pins its keys. A save first compares the file on disk with the one it was checked against, and refuses (`conflict`) if a hand edit or another save came between.
**Over:** a second file of saved values over `settings.yaml`; a `--set` flag; a table in the store.
**Because:** with two files a reset had to save the default over the file's value, and a reset on Downloads once wrote null over `qbittorrent.url` and turned the client off (#747); one file has one answer to "where is this set". The cost: comments in `settings.yaml` are lost at the first save, and a read-only `settings.yaml` (a ConfigMap) makes every save fail; such a deployment sets keys by environment instead.
**Revisit if:** a deployment needs `settings.yaml` read-only and saves through the page.

### A key no Field names refuses the start
**Chose:** a key in `settings.yaml` or a Config item's file that no Field names (the walk `settings_get` and `config_schema` serve) stops the start. So does a `BOWERBIRD_*` name with `__` that sets no key, and a setting's name typed with one `_`. The error lists every one with its file or variable, and the known key it resembles: the nearest by letters changed, at most a third of them. A save over a `settings.yaml` edited by hand to hold one is refused the same way. A Config item edited while Bowerbird runs keeps running without the key, logged, until the next start or save.
**Over:** leaving the key out with a Warning (#1805): `serve.mode: shadow`, renamed to `server.mode`, read as unset and started Active; a table of old names; refusing every `BOWERBIRD_*` name, since Kubernetes sets `BOWERBIRD_SERVICE_HOST` and `BOWERBIRD_PORT` for a Service named `bowerbird`.
**Because:** a setting that reads as unset can act on the library, and a Warning is seen only after. The cost: an upgrade that removes or renames a key does not start until the file is edited; its error names each key.

### Every key is `section.name`
**Chose:** every key sits under the section the page shows it in: a setting under its `settings.yaml` section, a Tracker's plain under `tracker.` (`tracker.url`, `tracker.search_for`), with only `rate_limit` and `seeding` as groups. The page's headings are not in the keys. A Tracker's sign-in values are plain keys too, named by its Adapter's `access` (`api_key`, `username`), and an Adapter may name none a Tracker already has. `config_schema` serves them as one Field, `*`. A name whose value is a switch, a list or a group is an unknown key. Pages show each key whole, a Tracker's after `tracker.`. Renamed, with no alias: a Tracker's `site.<name>`, `searching.<name>` and `access.<name>` to `<name>`; `result_pages_per_search` to `pages_per_search`; a Rate limit's `burst` to `at_once` and `quota` to `daily`; `seeding.when` to `seeding.remove_when`. An item edited as one form (a Profile, the Library, a Jellyfin server, an Adapter) keeps its keys bare under the item until the project rules (#1919).
**Over:** bare keys on a page beside prefixed ones; a middle level named after the page's heading; reading the old names as aliases; a start rewrite of old files. An old key refuses the start, and a person writes the new one: there is no data to keep.
**Because:** a product decision. A Tracker's `adapter` is one key, as `rate_limit` is (#1810). On `site.access` holding `api_key`: Plain keys are shorter.

### A length of time is a Span; no key names its unit
**Chose:** every setting and Config field that is a length of time is a `Span`, written as whole-number parts largest first (`1w2d`, `5d12h`, `2h15s`, `0s`; a week is 7 days, a day 24 hours), and its key drops the unit (#1212). A Span keeps its parts as written, so `7d` reads back `7d`; two Spans are equal by length. A bare number, a fraction, a negative or an unknown letter is refused, naming the form. Renamed, with no alias:

| Was | Is | Default |
|---|---|---|
| `downloads.replace_not_started_after_days` | `downloads.replace_not_started_after` | `1d` |
| `downloads.replace_stalled_after_days` | `downloads.replace_stalled_after` | `7d` |
| `auth.token_days` | `auth.token_lifetime` | `90d` |
| `wants.ask_after_days` | `schedules.ask_if_still_wanted_after` | `180d` |
| `retention.events_days` | `pruning.keep_activity` | `365d` |
| `retention.jobs_days` | `pruning.keep_jobs` | `90d` |
| Schedule `when: {every, unit}` | Schedule `when` | as before |

An old settings key is dropped as unknown and its setting reads its default. A stored Schedule or `schedule_changed` Event with `{every, unit}` reads as its Span. The first start moves `downloads.after_placing`, `remove_at_ratio` and `remove_after_days` onto each Tracker's `seeding` (`remove_after_days: 1.5` to `seed_time: 1d12h`).
**Over:** a canonical form (`7d` shown as `1w`, `90d` as `12w6d`); the unit in the key; seconds as a bare number.
**Because:** the project's ruling: one time format everywhere, Go's duration extended with days and weeks. Keeping the parts is what lets both `7d` and `1w2d` read back as written.

### A size, a size per hour and a share name no unit in the key
**Chose:** a size is a `Size`, `700MB`, `40GB`, `1.5TB`, in powers of 1,000 as the pages show sizes; a `Rate` is a Size per hour of running time, `1.8GB/h`; a `Percent` is a number with `%` (#1213). Each is written in the largest unit it fills, so `1500GB` reads back `1.5TB` and `0.7GB/h` reads back `700MB/h`. A bare number, a space, a lowercase or binary unit (`GiB`) and anything finer than a byte are refused, naming the form. Renamed, with no alias:

| Was | Is | Default |
|---|---|---|
| Profile Level `min_gb_per_hour` | `min` | half of `target`, else no limit |
| Profile Level `max_gb_per_hour` | `max` | double `target`, else no limit |
| Profile Level `target_gb_per_hour` | `target` | none |
| Profile `tolerance_percent` | `tolerance` | `20%` |
| Library `max_gone_percent` | Library `max_gone`, now `ask_when_missing_more_than` (#3081) | `10%` |

No settings key held a size or a share. A Profile written with an old key is rewritten at start: each number becomes the Rate nearest it to the byte (`0.9` to `900MB/h`), which reads back as the very same number, so a saved Profile judges every file as before. One that states no tolerance reads the default, `20%` since #2378. One that is not a number 0 or more is left as written and refused by its key. `ask_when_missing_more_than` stays a whole percentage, at most `100%`. A scan refusal stores and serves it as `max_gone`; one kept with `max_gone_percent` reads through the same rewrite and stays as stored until the Media path's next scan overwrites or drops it (#1290).
**Over:** keeping the parts as written, as a Span does; binary units; a number of bytes; rewriting kept refusals in SQL at open, as removed Kinds are.
**Because:** a product decision. No SQL reads a refusal's limit, so rewriting it as it is read is enough. Bytes, not a float of GB, keep a Rate exact; writing it in the largest unit means no second form of the same value to keep.

### Keys that say what they do (#3081, #3083)
**Chose:** renamed, with no alias and no rewrite at start:

| Was | Is |
|---|---|
| Library `auto_adopt` | `add_files_found_on_disk` |
| Library `adopted_profile` | `profile_for_files_found_on_disk` |
| Library `adopted_follow` | `get_new_episodes_of_shows_found_on_disk` |
| Library `max_gone` | `ask_when_missing_more_than` |
| `engine.delete_removed_files` | `storage.delete_files_of_removed_titles` |
| `engine.place_unchecked` | `storage.allow_unchecked_files` |
| Tracker `searching.feed` | `check_new_releases` |
| Tracker `searching.max_pages` | `pages_per_search` |
| Tracker `searching.used_for` | `search_for` |
| Tracker `searching.priority` | removed |

The two file switches left `engine` for their own `storage` section, shown on Settings > Storage. An older key on disk is left out as unknown, and its Warning names it; its value is set again by hand. Activity's change lines keep the key they recorded. A scan refusal keeps `max_gone`, its stored name.
**Over:** a rename at start, as #1217 did.
**Because:** setting them again once costs less than a rewrite step kept forever.

### A key's first word is a page or a group a person knows
**Chose:** renamed, with no alias and no rewrite at start:

| Was | Is |
|---|---|
| `engine.choose_after` | `scoring.wait_for_better` |
| `trackers.backlog_search` | `schedules.search_every` |
| `wants.ask_after` | `schedules.ask_if_still_wanted_after` |
| Schedule `feed_poll` | `new_releases` |
| `serve.mode`, `serve.listen` | `server.mode`, `server.listen` |
| `auth.public_url`, `auth.lets_encrypt` | `server.public_url`, `server.lets_encrypt_email` |
| `observability.log_level`, `observability.metrics` | `server.log_level`, `server.metrics` |
| `retention.events`, `retention.jobs` | `pruning.keep_activity`, `pruning.keep_jobs` |
| `relay.address` | `metadata.relay_url` |
| `storage.take_files_it_cannot_check` | `storage.allow_unchecked_files` |
| Library `ask_before_dropping_more_than` | `ask_when_missing_more_than` |

An older key in `settings.yaml` refuses the start by name. Three environment names a deploy sets stay: `BOWERBIRD_SERVE__LISTEN`, `BOWERBIRD_SERVE__MODE` and `BOWERBIRD_AUTH__PUBLIC_URL` set `server.listen`, `server.mode` and `server.public_url` (`KEPT_ENV`). A stored `feed_poll` Schedule reads as `new_releases`. The metrics are `bowerbird_new_releases_failing` and `bowerbird_new_releases_failures_total`, and the Secrets of Let's Encrypt `server.lets_encrypt.*`: a certificate stored under the old name is not read, and a new one is requested.
**Over:** a key named after the area of the code that reads it; new environment names, which a deploy's image and manifest would have to change with the build.
**Because:** a person looks for a setting by where it is shown and what it does.

### A reason writes a Rate as the Rate writes itself
**Chose:** a reason or a Job step writes a Level's end and a measured size per hour as a `Rate`: `818MB/h, min 1.5GB/h` (#1322).
**Over:** a float of GB with its own writer, which put `0.7 GB/h` in a reason beside `700MB/h` in the Profile editor; rewriting stored reasons.
**Because:** one form for one value.

### A measured size is a Size to three significant digits
**Chose:** a measured size is written as a `Size`, rounded half up to three significant digits: 1,374,191,851 bytes is `1.37GB` (#1398). A measured Rate rounds the same way, unless an end of its Level has more places. Text already stored in Events and Jobs keeps its old form (`65.8 GB`).
**Over:** one decimal in the unit, which writes `658.2MB` but `1.4GB`; two sizes in the unit of the larger (`0.7 GB of 65.8 GB`); rewriting stored reasons.
**Because:** a measured size is never a round number. Three digits are as close in every unit, and the form is the one a setting uses.

### A Level's two-hour sizes are exact
**Chose:** `profile_list` serves a Level's `two_hours` as `Size`s named `min`, `max`, `target`, `on_target_min` and `on_target_max`, each exactly twice its Rate (#1441). Renamed from the `_gb` keys, with no alias. Nothing stored changes.
**Over:** `Size::measured`, which rounds to three digits.
**Because:** these are not measured. The page halves them back into the Rates as saved, so `2.123456789GB/h` must not read `2.125GB/h` (#828).

### A served measured value names no unit; a stored record served whole keeps its name
**Chose:** a measured value served by a type that is only served is a `Size`, `Span` or `Rate` under a plain key (#1486). Renamed, with no alias:

| Type | Was | Is |
|---|---|---|
| `CacheUsage` | `ttl_seconds` | `ttl` |
| `CollectedRelease` | `bytes_per_hour` | `rate` |
| `JobSummary` | `release_bytes` | `release_size` |
| `MediaPathStatus` | `free_bytes`, `total_bytes` | `free`, `total` |
| `DatedPart` | `running_minutes` | `running` |
| `profile_check`, `release_explain` input | `running_minutes`, `on_disk_bytes` | `running`, `on_disk` |
| `Running`, served by `profile_check` | `minutes` | `length` (#1620) |

Each is exact, not `Size::measured`; a page rounds it. Three stored records are served whole and keep their stored names: `DownloadFigures`' `bytes_per_second` and `upload_bytes_per_second` (a Download's progress, kept on its Part), `MediaFile`'s `declared_bytes` and `running_seconds`, and `PartMetadata`'s `running_minutes` (a match attempt's candidates).
**Over:** a served copy of each of those three records under new names; renaming them in the store.
**Because:** renaming a stored key is agreed with the maintainers first ([rust.md](../conventions/rust.md#stored-records)). A second type per record would be two shapes of one thing to keep in step.

### A count per time is a Frequency, and a quota counts a day
**Chose:** a count per length of time is a `Frequency`, a whole count, `/` and a Span, the `1` of a one-unit Span left out: `6/m`, `1000/d`, `1/2h` (#1281). Renamed, with no alias:

| Was | Is | Default |
|---|---|---|
| Rate limit `per_minute` | `calls` | none |
| Rate limit `per_day`, `quota` | `daily` | none |
| Rate limit `burst` | `at_once` | none |

A Rate limit's `daily` takes only a day (`1000/d`). `tmdb.rate_limit` in `settings.yaml`, and each Tracker and Adapter, written with `per_minute` or `per_day` are rewritten at start. `quota`, and `burst` beside `calls`, are unknown keys.
**Over:** a quota over any Span; `daily: 1000` with the day implied; keys like `calls_per_minute`.
**Because:** the stored Rate limit counts a UTC day (`quota_day`), so a quota over another Span would need a new stored window for no tracker that asks for one. Writing the day in the value keeps the one form every count per time has.

### A cadence is a Span, never a count per time
**Chose:** how often something runs is the Span between runs: a Schedule's `when`, and `schedules.search_every` (`15m`, #1807). A Frequency is only a limit on calls (`calls`, `daily`). The key it replaced, which held a count per hour, refuses the start as an unknown key.
**Over:** a count per hour; rewriting the old key at start.
**Because:** a product decision. The old key follows the rule above for an unknown key; the `per_minute` rewrite carries a hand-set number, and the backlog search's pace was only ever its default. The cost: a pace set by hand is set again.

### A Secret field holding no name is left out at start
**Chose:** a start leaves out a Secret field whose value is not a Secret's name under its section, logs its key alone and raises an `unknown_key` Warning, reason `settings.yaml: <key>`; the next save writes it out of the file. A required settings one (`auth.oidc.client_secret`) then names its own place, set or not, so the start goes on and its group reads Not set up until the Secret is filled. A Config item file holding one that is neither set nor its own is left out, named in `config_list` by field.
**Over:** stopping the start for every one, as a known key of the wrong type does.
**Because:** such a value is most likely a secret typed in by hand (invariant 6); the start must not serve, log or echo it, and an instance holding one from before must still start. The cost: that setting runs at its default until the name is fixed.

### A save checks by building every section again
**Chose:** a claim records its section's type, so a save rebuilds every section from the changed file under the same environment: the same deserialize and `SettingsSection::validate` as a start, every error by key. Nothing is written while any fails.
**Over:** validating the changed keys against the JSON Schema.
**Because:** a start that refuses the file is the failure to prevent, and only the start's own code knows every rule.

### A save of one key writes a group without a default whole
**Chose:** a save of one key inside a group whose type has no default (a Rate limit) writes the whole group. The file's group is kept. Where the file has no group, the defaults fill it.
**Over:** writing only that key, or giving every such type a default.
**Because:** the Settings page saves each key on its own, and the type refuses a group with a key missing. Left out, an optional key with a default would read as unset. The cost: the group's other keys stay at the defaults of the day it was saved.
**Revisit if:** a later default for such a group must reach instances that saved one of its keys.

### A save applies live; a restart is declared per key
**Chose:** each section is one watch channel; `Settings::section` hands out `Live<S>`, and a component reads it at use or rebuilds on `changed()`. A save publishes each section it changed, built by the same claim a start runs. A key a section names on `RESTART`, with a reason of at most 60 characters, makes the save `exec` `serve` in place instead and publish nothing, so no reader sees half a save; `restarting` says so until it answers again. A pinned key changes only by a hand edit, and a save after one restarts too. Config items apply at once through their receivers.
**Over:** a restart for every save; an `RwLock` or `arc-swap` per section; exiting and leaving the restart to a supervisor.
**Because:** restarts are kept to a minimum, components reading settings rather than copies, and an explicit list of what still restarts and why. A watch channel is what Config kinds already use. Sessions, the Live stream and Jobs survive the `exec`, and it needs no supervisor: only `/proc` and `execve`, which no capabilities and no new privileges allow (`tests/restart.rs`, and the published image under a read-only mount and the default seccomp profile in [ci.md](ci.md#the-published-image-restarts-in-place-under-rootless-runc-hardened-as-the-trial-runs-it)). A refused exec exits non-zero after the save is written, so a restart policy is the fallback, not the mechanism.
**Revisit if:** a restart key starts changing often.

Every key below needs a restart or is pinned; every other key applies live. A key an environment variable sets is pinned as well, and no save changes it; a Secret field is never pinned.

| Key | Applies | Why |
|---|---|---|
| `server.mode` | restart | Shadow is read once at start |
| `server.listen` | next start; pinned | could leave no way in |
| `auth.oidc` | restart | Built once at start |
| `server.public_url` | restart | Built once at start |

### A restart waits 3 seconds and the server counts it
**Chose:** `serve` holds a restart for `RESTART_HOLD`, a constant, from the first save that needs it, and sends a `restarting` Nudge each second; a later save does not move it. `settings_save` answers `restart_in`; `system_info.started_at` tells the new process from the old.
**Over:** restarting at once, and the page counting down on its own clock.
**Because:** every open page, not only the saver's, sees the restart coming, and a page with a wrong clock still shows the server's count. `version`, `commit` and `mode` are the same after an `exec`.
**Revisit if:** saves that restart come often enough that 3 seconds each matters.

### Pinned keys are the section's to name
**Chose:** `SettingsSection::PINNED` lists keys no operation may change, each with a reason; a key the environment or `--log-level` sets is pinned too, since a saved value would not apply. They show their value as text; inside a pinned group only the group says pinned. The table above lists them.
**Over:** one list in the settings crate.
**Because:** the crate knows which of its keys could lock a person out or point the store elsewhere.

### The environment sets no Secret field (#2700)
**Chose:** an environment variable for a Secret field, alone or inside a group set whole, is left out at start: one WARN line by key and an `unknown_key` Warning, reason `environment: <key>`. A Secret field is never pinned, also inside a pinned group, so the page always fills it through `settings_save`'s `secrets`. A Secret sealed before keeps working by its own name.
**Over:** a pinned Secret field the page cannot fill, set by `bowerbird secret set` alone.
**Because:** a product decision. A field only names its Secret, so a pinned one left the page no way to fill it.

### One write for settings, Config and Secrets
**Chose:** `settings_save` in `bowerbird_settings::config` takes setting keys, resets, Config changes and Secrets, checks all of them, then sets the Secrets and, inside the store's call, writes the Config changes and `settings.yaml`. It is the only write for all three; `secret_remove` removes a Secret.
**Over:** separate operations to plan and apply Config and to set a Secret beside it.
**Because:** a subpage holds both (Trackers: the kind and the `trackers` settings) and its Save is one action; an agent learns one way to change anything (#746). A failure writing the settings file after Config was written leaves Config written; both are checked first, so that is an I/O failure only.

### Fields come from the JSON Schema, on the server
**Chose:** `Field`, read from the schemars schema (`$ref`s resolved, `Option` as nullable, string enums as choices), with defaults from the section's `Default`; `settings_get` and `config_schema` return them.
**Over:** the UI reading JSON Schema itself; a hand-written field list.
**Because:** a new key appears on its page without a UI change, agents read the same description, and the generated types keep the UI honest. What the walker cannot say (one of several objects) is `any`, edited as JSON.

### Secrets by name
**Chose:** a secret field holds a Secret's name ([secrets.md](secrets.md#a-field-holds-a-name)); its value is read when used, so one set later is in force at once.
**Over:** `{env: NAME}` and `{file: PATH}` references resolved at load.
**Because:** a page can then set a Secret without a restart or a file on the host, and settings are shown whole.

### YAML through serde-saphyr
**Chose:** `serde-saphyr`.
**Over:** `serde_yaml` (deprecated), `serde_yml` (unsound, abandoned), `serde_yaml_ng` and `serde_norway` (forks still on `unsafe-libyaml`, a C-to-Rust translation), `yaml_serde` (the same translation, one author), `noyalib` (one author, new), `saphyr` (a team, but no serde support yet).
**Because:** pure safe Rust, actively maintained, and its syntax errors carry line and column.
**Revisit if:** `saphyr` gains serde support ([#153](https://github.com/saphyr-rs/saphyr/pull/153)), since `serde-saphyr` is one person; or it stops being maintained.

### The download client is rebuilt at its first use after a save
**Chose:** each use asks for the client the `qbittorrent` section names now. A section changed since the last build builds a new client, which logs in again; a call holding the old one finishes on it. Downloads already added under the old `url` or `category` stay there, as after a restart; a Fetch running across the save adds under the new values.
**Over:** a task that waits on `changed()` and swaps the client in.
**Because:** a task would leave a moment after the save when the next call still reaches the old address. Building is cheap: no call goes out until the client is used.
