# Secrets

How [invariant 6](../../INVARIANTS.md), no plaintext secrets, holds.

What this protects: a copy of the secrets folder, a backup, a screenshot, a log or an answer never shows a value. What it does not: anyone who has the key, or who can read Bowerbird's memory, reads every value.

The deployer's key options:

- Mount a key folder that holds the key, kept apart from the secrets folder and its backups.
- Mount an empty, writable key folder: the first start writes the key there, and the deployer backs it up.
- Mount none: the key lives in the container and goes with it, and the next start refuses the Secrets it cannot open.

### Four folders, each a fixed path and one flag
**Chose:** `/state` (database, Config, `settings.yaml`), `/secrets`, `/cache` and `/key`; `--state-folder`, `--secrets-folder`, `--cache-folder`, `--key-folder` move them. No setting places them.
**Over:** `paths.data_dir` with paths under it, and a settings file anywhere (`--settings`).
**Because:** each has a different project: the key and the Secrets must not share a backup, the cache can be lost. A setting cannot place the folder that holds the settings.

### One age X25519 key
**Chose:** one identity in `<key>/key.txt` in `age-keygen` format; each Secret is `<secrets>/<name>.age`, binary age encrypted to its recipient.
**Over:** a post-quantum (ML-KEM hybrid) recipient, the age 0.13 default; a key per Secret; rotation.
**Because:** the files must open with the plain `age` CLI and be writable offline with `age -r`, and an X25519 recipient is 62 characters to copy where a hybrid one is about 2000. Harvest-now-decrypt-later needs the ciphertext, which never leaves the machine. The `age` crate marks X25519 deprecated; the `legacy` feature keeps it.
**Revisit if:** the files are ever stored off the machine, or age drops X25519.

### The start-up rule
**Chose:** a key present is loaded. With none, an empty, writable key folder and no `.age` file, the start makes one (mode 600) and logs its recipient. `.age` files with the key missing, unreadable or not opening one refuse the start, naming the key and the first file. A missing or unusable key folder refuses, naming it. A key is never made while any `.age` file exists.
**Over:** making a key whenever none is found.
**Because:** a new key over existing Secrets would leave them unreadable and the next set would mix two keys.

### Every Secret in memory from the start
**Chose:** all are decrypted at start; a set writes the file, then the value in memory. Config republishes every kind after a set or remove, so an Indexer waiting on its Secret loads at once. Trailing line endings are dropped.
**Over:** decrypting per use.
**Because:** one start-up check finds a wrong key, and nothing on the request path reads disk.

### A field holds a name
**Chose:** settings and Config name a Secret (`qbittorrent.password`); a page sends the value in `settings_save`'s `secrets` and the field's name, defaulting to its place (`tracker.<id>.<field>` in Config). Remove on a field clears the name, and after Save the page calls `secret_remove` for the Secret, which keeps one anything else names (#786). Delete is refused while anything names it.
**Over:** the value in the field.
**Because:** a Config item or settings file can then be shown, diffed and committed whole.

### A field names only a Secret under `<kind>.<id>.` or its section
**Chose:** a Config item names only Secrets under `<kind>.<id>.`, checked at save and at load (an item that does not is left out, named in `config_list`); a new id of a kind with a Secret field may not nest under another of its kind (`one.access` under `one`). A setting names only Secrets under its section (`qbittorrent.`): a save refuses another, and a start leaves it out ([settings.md](settings.md#a-secret-field-holding-no-name-is-left-out-at-start)). `settings_save` sets no Secret a locked setting names: the OIDC client secret, and any setting an environment variable sets, whose Secret is then written offline with `age`.
**Over:** naming any Secret, or a list of Bowerbird's own that no field may name.
**Because:** any caller, a Token included, can point an item or setting at an address of its choosing, so naming another's Secret, or the Session signing key, would send it there (#854). `<kind>.<id>.` is the name a page already gives a field, so saved items keep loading.

### A URL field takes no userinfo, query or fragment
**Chose:** every URL field of Config and settings (`url_field::check`) refuses userinfo, any query and any fragment, at save and at load. A refused Config item is listed without the refused value; a settings file holding one stops the start, naming the key.
**Over:** refusing only query parameters whose names look secret (`is_secret_param`); dropping a bad setting and starting without it.
**Because:** a tracker names its key as it likes (#328), and no address Bowerbird is given needs a query. A setting dropped at start would run without a download client or sign-in and say so only in a log.
**Revisit if:** a service's address needs a query: that field documents why and checks its own.

### Credentials go only where they were configured
**Chose:** the shared HTTP client follows a redirect only to the same scheme, host and port, or from http to https on default ports; any other redirect fails, naming where it led. Metadata fetches are held to the same rule.
**Over:** reqwest's default policy; a second client for requests without a Secret.
**Because:** reqwest strips only Authorization and Cookie across hosts and re-sends a body on 307, so `X-Api-Key` and the qBittorrent login would reach the redirect's host (#855). A metadata API that moves host is fixed by its url.

### Plaintext never reaches disk
**Chose:** core dumps off for good at start, before any Secret is read: `RLIMIT_CORE` 0, hard limit included; on Linux also `PR_SET_DUMPABLE` 0, which a piped `core_pattern` needs.
**Over:** `mlock`.
**Because:** swap is the host's to encrypt; `mlock` is capped low in containers.

### Secret operations live in bowerbird-config
**Chose:** `secret_list` and `secret_remove` register from `bowerbird-config`, not `bowerbird-secrets`; a Secret is set only through `settings_save`'s `secrets`, which refuses Bowerbird's own (`session-signing-key`) with `secret_remove`'s wording.
**Over:** the area's own crate.
**Because:** they need what names each Secret, which only Config and settings know.
