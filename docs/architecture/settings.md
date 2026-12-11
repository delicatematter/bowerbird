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

### Secrets by reference, resolved at load
**Chose:** a `Secret` field is `{env: NAME}` or `{file: PATH}`, read while its section deserializes; it serializes back as the reference.
**Over:** inline values with redaction on output.
**Because:** effective settings can then be shown whole, and a missing secret fails at startup naming its key, not on first use.

### YAML through serde-saphyr
**Chose:** `serde-saphyr`.
**Over:** `serde_yaml` (deprecated), `serde_yml` (unsound, abandoned), `serde_yaml_ng` and `serde_norway` (forks still on `unsafe-libyaml`, a C-to-Rust translation).
**Because:** pure safe Rust, actively maintained, and its syntax errors carry line and column.
**Revisit if:** it stops being maintained.
