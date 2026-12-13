# Settings

### Each crate claims its own section
**Chose:** a crate defines `<Area>Settings: SettingsSection` and the binary passes `settings.section()?` to its `register`; `Settings::finish` composes the schema, and rejects a top-level key nobody claimed that the environment or a flag sets.
**Over:** one `Settings` struct with a field per crate.
**Because:** the same reasons as [explicit registration](operations.md#explicit-registration-one-line-per-crate). The cost: the schema exists only after the registry is built. A file that fails to load is repaired from its error alone: `settings_schema` answers only once Bowerbird runs.

### Relative paths start in the state folder
**Chose:** `settings.yaml` is read from the state folder ([secrets.md](secrets.md#four-folders-each-a-fixed-path-and-one-flag)); `SettingsSection::resolve_paths` joins each relative path onto that folder, so effective settings show the real paths.
**Over:** each crate resolving paths itself at startup.
**Because:** the working directory in the image is `/`.

### Environment keys nest with `__`
**Chose:** `BOWERBIRD_<SECTION>__<KEY>`; variables without `__` are not settings. Env and `--set` values are typed by the section's schema, so a string field keeps `"5"`.
**Over:** a single `_` separator.
**Because:** keys contain `_` themselves.

### Saved settings are a file in the state folder, over settings.yaml
**Chose:** `settings_save` writes `settings.saved.yaml` in the state folder; a start reads it after `settings.yaml` and before the environment and flags. A saved key wins over the file; a reset saves the default when the file sets the key; the Origin shows which.
**Over:** rewriting `settings.yaml`; a table in the store.
**Because:** `settings.yaml` is the deployment's, often mounted read-only (a ConfigMap, a compose bind mount) and full of comments a rewrite would drop. The state folder is always writable. The cost: an operator editing `settings.yaml` does not see a saved value override it unless they read the Origin.
**Revisit if:** operators keep editing `settings.yaml` under a saved value; then the save could fold its keys back into the file it came from.

### A key no Field names is dropped with a warning
**Chose:** a key in `settings.yaml` or the saved settings that no Field names (the walk `settings_get` serves) is named in one WARN line (file and key) at start and left out of its section; the next save writes the saved settings without it. `settings_save` refuses one by name, and the environment and flags stay strict. A known key of the wrong type still stops the start.
**Over:** `deny_unknown_fields` refusing the start; keeping it, listing it on the Settings pages and removing it by a reset (#561), which nobody asked for (#746); a Warning; a migration per rename.
**Because:** an upgrade that removes or renames a key must not cost a start of an instance whose state is kept. A Warning is about a stored thing; this is a file key. `settings.yaml` is never rewritten, so one there is logged at every start.

### A save checks by building every section again
**Chose:** a claim records its section's type, so a save rebuilds every section from the same sources plus the new saved layer: the same deserialize and `SettingsSection::validate` as a start, every error by key. Nothing is written while any fails.
**Over:** validating the changed keys against the JSON Schema.
**Because:** a start that refuses the file is the failure to prevent, and only the start's own code knows every rule.

### A save restarts `serve`
**Chose:** a save that changes a value the process runs with makes `serve` `exec` itself in place; `restarting` says so until it answers again. Config items apply at once through their receivers.
**Over:** each reader taking its section from a watch channel, as Config receivers do; exiting and leaving the restart to a supervisor.
**Because:** almost every section is read once into a long-lived handle, so live reload would be one mechanism per key in every crate; a restart is one for all. Sessions, the Live stream and Jobs survive it, and `exec` needs no supervisor.
**Revisit if:** a restart costs more than a few seconds, or saves come often enough (agents) that each restart's fresh Rate limit allowance adds up to bursts.

### Locked keys are the section's to name
**Chose:** `SettingsSection::LOCKED` lists keys no operation may change, each with a reason; a key the environment or a flag sets is locked too, since a saved value would not apply. Locked: `serve.listen`, `auth.oidc`, `auth.public_url`. They show as disabled fields.
**Over:** one list in the settings crate.
**Because:** the crate knows which of its keys could lock a person out or point the store elsewhere.

### One write for settings, Config and Secrets
**Chose:** `settings_save` in `bowerbird-config` takes setting keys, resets, Config changes and Secrets, checks all of them, then sets the Secrets and, inside the store's call, writes the Config changes and the saved settings. It is the only write for all three; `secret_remove` removes a Secret.
**Over:** `config_plan`/`config_apply` and `secret_set` beside it.
**Because:** a subpage holds both (Indexers: the kind and the `indexers` settings) and its Save is one action; an agent learns one way to change anything (#746). A failure writing the settings file after Config was written leaves Config written; both are checked first, so that is an I/O failure only.

### Fields come from the JSON Schema, on the server
**Chose:** `Field`, read from the schemars schema (`$ref`s resolved, `Option` as nullable, string enums as choices), with defaults from the section's `Default`; `settings_get` and `config_schema` return them.
**Over:** the UI reading JSON Schema itself; a hand-written field list.
**Because:** a new key appears on its page without a UI change, agents read the same description, and the generated types keep the UI honest. What the walker cannot say (one of several objects) is `any`, edited as JSON.

### Secrets by name
**Chose:** a secret field holds a Secret's name ([secrets.md](secrets.md#a-field-holds-a-name)); its value is read when used, so one set later is in force at once, except `observability.sentry_dsn`, read at start.
**Over:** `{env: NAME}` and `{file: PATH}` references resolved at load.
**Because:** a page can then set a key without a restart or a file on the host, and effective settings are shown whole.

### YAML through serde-saphyr
**Chose:** `serde-saphyr`.
**Over:** `serde_yaml` (deprecated), `serde_yml` (unsound, abandoned), `serde_yaml_ng` and `serde_norway` (forks still on `unsafe-libyaml`, a C-to-Rust translation).
**Because:** pure safe Rust, actively maintained, and its syntax errors carry line and column.
**Revisit if:** it stops being maintained.
