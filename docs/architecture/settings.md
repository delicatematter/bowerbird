# Settings

### Each crate claims its own section
**Chose:** a crate defines `<Area>Settings: SettingsSection` and the binary passes `settings.section()?` to its `register`; `Settings::finish` rejects top-level keys nobody claimed and composes the schema.
**Over:** one `Settings` struct with a field per crate.
**Because:** the same reasons as [explicit registration](operations.md#explicit-registration-one-line-per-crate). The cost: the schema exists only after the registry is built. When the file fails to load, the CLI builds the registry from defaults for `settings-schema` alone, since the schema depends only on types and an agent needs it to repair the file.

### One data dir, applied while a section is claimed
**Chose:** `paths.data_dir`, claimed first; `SettingsSection::resolve_paths` joins each relative path onto it, so effective settings show the real paths.
**Over:** each crate resolving paths itself at startup, or one setting per path with no shared root.
**Because:** a deployment mounts one volume (`/data` in the image) and sets one value; the working directory there is `/`. Secret files are the exception: they are read while the file deserializes, before `data_dir` is known, so a relative one starts from the working directory.

### Settings load before the CLI is built
**Chose:** read `--settings` and `--set` by hand from argv, load settings, build the registry, then let clap parse everything.
**Over:** a fixed CLI, or operations constructed lazily on first call.
**Because:** operations carry their handles (store, clients) built from settings, and the CLI is generated from the registry.
**Revisit if:** the hand scan and clap disagree about an argument, or a broken settings file blocking `--help` and remote `--server` calls starts to hurt: everything loads before clap runs.

### Environment keys nest with `__`
**Chose:** `BOWERBIRD_<SECTION>__<KEY>`; variables without `__` are not settings. Env and `--set` values are typed by the section's schema, so a string field keeps `"5"`.
**Over:** a single `_` separator.
**Because:** keys contain `_` themselves, and `BOWERBIRD_SERVER` / `BOWERBIRD_SETTINGS` stay free for the CLI.

### Saved settings are a file in the data dir, over settings.yaml
**Chose:** `settings_save` writes `settings.saved.yaml` under `paths.data_dir`; a start reads it after `settings.yaml` and before the environment and flags. A saved key wins over the file; a reset saves the default when the file sets the key; the Origin shows which.
**Over:** rewriting `settings.yaml`; a table in the store.
**Because:** `settings.yaml` is the deployment's, often mounted read-only (a ConfigMap, a compose bind mount) and full of comments a rewrite would drop. The store opens only after settings load and its path is a setting, and `--help` and `--server` never open it. The data dir is the one volume that is always writable. The cost: an operator editing `settings.yaml` does not see a saved value override it unless they read the Origin.
**Revisit if:** operators keep editing `settings.yaml` under a saved value; then the save could fold its keys back into the file it came from.

### A save checks by building every section again
**Chose:** a claim records its section's type, so a save rebuilds every section from the same sources plus the new saved layer: the same deserialize, `SettingsSection::validate` and secret resolution as a start, every error by key, and a binary check (`wants.default_profile` names a Profile). Nothing is written while any fails.
**Over:** validating the changed keys against the JSON Schema.
**Because:** a start that refuses the file is the failure to prevent, and only the start's own code knows every rule.

### A save restarts `serve`
**Chose:** a save that changes a value the process runs with makes `serve` `exec` itself in place; `restarting` says so until it answers again. Config items apply at once through their receivers.
**Over:** each reader taking its section from a watch channel, as Config receivers do; exiting and leaving the restart to a supervisor.
**Because:** almost every section is read once into a long-lived handle, so live reload would be one mechanism per key in every crate; a restart is one for all. Sessions, the Live stream and Jobs survive it, and `exec` needs no supervisor.
**Revisit if:** a restart costs more than a few seconds, or saves come often enough (agents) that each restart's fresh Rate limit allowance adds up to bursts.

### Locked keys are the section's to name
**Chose:** `SettingsSection::LOCKED` lists keys no operation may change, each with a reason; a key the environment or a flag sets is locked too, since a saved value would not apply. Locked: `paths.data_dir`, `config.dir`, `serve.listen`, `auth.password`, `auth.oidc`, `auth.public_url`. They show as disabled fields.
**Over:** one list in the settings crate.
**Because:** the crate knows which of its keys could lock a person out or point the store elsewhere.

### One save for settings and Config
**Chose:** `settings_save` in `bowerbird-config` takes setting keys, resets and Config changes, checks all of them, then applies the Config changes and writes the saved settings inside the store's call.
**Over:** the page calling `config_apply` and a settings operation in turn.
**Because:** a subpage holds both (Indexers: the kind and `http.indexer_rate_limit`) and its Save is one action. A failure writing the settings file after Config applied leaves Config applied; both are checked first, so that is an I/O failure only.

### Fields come from the JSON Schema, on the server
**Chose:** `Field`, read from the schemars schema (`$ref`s resolved, `Option` as nullable, string enums as choices), with defaults from the section's `Default`; `settings_get` and `config_schema` return them.
**Over:** the UI reading JSON Schema itself; a hand-written field list.
**Because:** a new key appears on its page without a UI change, agents read the same description, and the generated types keep the UI honest. What the walker cannot say (one of several objects) is `any`, edited as JSON.

### Secrets by reference, resolved at load
**Chose:** a `Secret` field is `{env: NAME}` or `{file: PATH}`, read while its section deserializes; it serializes back as the reference.
**Over:** inline values with redaction on output.
**Because:** effective settings can then be shown whole, and a missing secret fails at startup naming its key, not on first use.

### YAML through serde-saphyr
**Chose:** `serde-saphyr`.
**Over:** `serde_yaml` (deprecated), `serde_yml` (unsound, abandoned), `serde_yaml_ng` and `serde_norway` (forks still on `unsafe-libyaml`, a C-to-Rust translation).
**Because:** pure safe Rust, actively maintained, and its syntax errors carry line and column.
**Revisit if:** it stops being maintained.
