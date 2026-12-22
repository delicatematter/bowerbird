# Secrets

How [invariant 6](../../INVARIANTS.md), no plaintext secrets, holds.

What this protects: a copy of the secrets folder without the key, such as a backup, opens nothing. Without the key, a copy still shows how many Secrets there are, their names and each value's length. Values are not padded. A screenshot, a log or an answer never shows a value. What it does not: anyone who can read the key folder, or Bowerbird's memory, reads every value.

The deployer's key options:

- Mount a key folder that holds the key, kept apart from the secrets folder and its backups.
- Mount an empty, writable key folder: the first start writes the key there, and the deployer backs it up.
- Mount none: the key lives in the container and goes with it, and the next start refuses the Secrets it cannot open.

### Four folders, each a fixed path and one flag
**Chose:** `/state` (database, Config, `settings.yaml`), `/secrets`, `/cache` and `/key`; `--state-folder`, `--secrets-folder`, `--cache-folder`, `--key-folder` move them. No setting places them.
**Over:** `paths.data_dir` with paths under it, and a settings file anywhere (`--settings`).
**Because:** each has a different project: the key and the Secrets must not share a backup, the cache can be lost. A setting cannot place the folder that holds the settings.

### One AES-256-GCM-SIV key
**Chose:** 32 random bytes in `<key>/key`. Each Secret is `<secrets>/<name>.sealed`: a fresh random 96-bit nonce, then the AES-256-GCM-SIV ciphertext and tag. The Secret's name is the associated data, so a file under another name does not open. Only `aws_lc_rs::aead` (`RandomizedNonceKey`) and `aws_lc_rs::rand`, which the binary already links for TLS.
**Over:** `age` with an X25519 or a post-quantum recipient; plain AES-256-GCM.
**Because:** `age` brought 74 crates for one small job, and these Secrets are tracker keys and passwords. A symmetric key needs no post-quantum scheme. Random 96-bit nonces under one key are safe far past the few thousand seals an instance makes. If a nonce repeats, GCM-SIV leaks only that the same value was sealed under the same name.
**Given up:** nobody can seal a Secret without the key. A Secret is set on the machine with `bowerbird secret set`, or through the page.
**Revisit if:** Secrets are ever sealed somewhere the key is not.

### The start-up rule
**Chose:** a key present is loaded. With none, an empty, writable key folder and no `.sealed` file, the start makes one (mode 600). `.sealed` files with the key missing, unreadable or not opening one refuse the start, naming the key and the file. A missing or unusable key folder refuses, naming it. A key is never made while any `.sealed` file exists.
**Over:** making a key whenever none is found.
**Because:** a new key over existing Secrets would leave them unreadable and the next set would mix two keys.

### A Secret is read from its file when it is used
**Chose:** the start opens every file once, to find a wrong key. After that, each use reads and opens its file. A set seals into a temporary file and renames it into place. Trailing line endings are dropped, from the page and from `bowerbird secret set` alike.
**Over:** every value held in memory from the start.
**Because:** `bowerbird secret set` writes while `serve` runs, and the next use sees it. A file is under 1 KB, and opening it takes microseconds, so `Secrets` reads block in an `async fn` ([rust.md](../conventions/rust.md#code-shape)).
**Given up:** Config republishes every kind after a set or remove through the page, so a Tracker waiting on its Secret loads at once. A set on the command line does not: that Tracker stays Off until the next start or Config save.

### A field holds a name
**Chose:** settings and Config name a Secret (`qbittorrent.password`); a page sends the value in `settings_save`'s `secrets` and the field's name, defaulting to its place (`tracker.<id>.<field>` in Config). Remove on a field clears the name, and the save [deletes the Secret](#a-save-deletes-the-secrets-it-leaves-unnamed). `secret_remove` is refused while anything names it.
**Over:** the value in the field.
**Because:** a Config item or settings file can then be shown, diffed and committed whole.

### A Secret field left empty takes its own name while that Secret is set (#1852)
**Chose:** a Secret field left out, `""`, or null where null is not allowed names its own place (`tmdb.api_key`, `tracker.<id>.username`) when that Secret is set. A required settings one names it even unset, so its group loads and reads Not set up (#2700). Null on a nullable field is a choice of none, which Remove writes.
**Over:** a name only when the field holds one; the rule only on the page.
**Because:** `bowerbird secret set` before the first save, as this file describes, left every page reading the Secret as missing and a new Tracker unsaveable. Null stays none so Remove takes the Secret with it.
**Given up:** a setting picks up a Secret set on the command line only at the next start or settings save.

### A save deletes the Secrets it leaves unnamed
**Chose:** the save that deletes a Config item, empties its Secret field or resets a setting then deletes the Secret that was named there, except one something else still names or the same save sets. Only a Secret under `<kind>.<id>.` or the setting's section goes. The answer lists them in `secrets_removed`.
**Over:** leaving them for `secret_remove`; the page calling it, a second request that could fail alone and that an agent's save would miss (#3284).
**Because:** a dead key stayed stored with nothing using it. The prefix keeps a hand edit that names another's Secret, such as the Session signing key, from deleting it.

### A field names only a Secret under `<kind>.<id>.` or its section
**Chose:** a Config item names only Secrets under `<kind>.<id>.`, checked at save and at load (an item that does not is left out, named in `config_list`); a new id of a kind with a Secret field may not nest under another of its kind (`one.access` under `one`). A setting names only Secrets under its section (`qbittorrent.`): a save refuses another, and a start leaves it out ([settings.md](settings.md#a-secret-field-holding-no-name-is-left-out-at-start)). No Secret field is pinned and the environment sets none ([settings.md](settings.md#the-environment-sets-no-secret-field-2700)), so `settings_save` sets every Secret a setting names.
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

### A moved address needs its Secret again
**Chose:** `settings_save` refuses, at the Secret's field, a save that would send a stored Secret to another scheme, host or port than before, unless the save gives it again (`config/secret_address.rs`). `indexer_test` sends none past what the saved Tracker reaches ([indexers.md](indexers.md)). A stored Secret with no address yet gets one from a person; a Token gives it again, but for a new Tracker (`ConfigKind::SECRETS_FIRST`).
**Over:** clearing the Secret on a move; asking a Token alone.
**Because:** whoever may save an address could have the stored Secret sent to theirs. [adapters.md](../adapters.md) has an agent add a Tracker whose keys are stored first. Not covered: an Adapter's `hosts` may get its Trackers' keys, and a Token may save one or add a removed Tracker again; Activity names the hosts a save adds.
**Revisit if:** an agent's Adapter should wait for a person.

### Plaintext never reaches disk
**Chose:** core dumps off for good at start, before any Secret is read: `RLIMIT_CORE` 0, hard limit included; on Linux also `PR_SET_DUMPABLE` 0, which a piped `core_pattern` needs.
**Over:** `mlock`.
**Because:** swap is the host's to encrypt; `mlock` is capped low in containers.

### Secret operations live in bowerbird_settings::config
**Chose:** `secret_list` and `secret_remove` register from `bowerbird_settings::config`, not `bowerbird-secrets`; an operation sets a Secret only through `settings_save`'s `secrets`, which refuses Bowerbird's own (`auth.session_signing_key`) with `secret_remove`'s wording. On the machine, `bowerbird secret set|rm|ls` works on the files alone: `rm` does not check what names a Secret.
**Over:** the area's own crate.
**Because:** they need what names each Secret, which only Config and settings know.

### A Secret's last use is kept in memory ([#2662](https://github.com/delicatematter/bowerbird/issues/2662))
**Chose:** `Secrets::get` takes what reads the value (`SecretUse`) and keeps the time and that use per name, in memory; `secret_list` serves it as `last_use`. `peek` reads without one, for a save's comparison and a Tracker's state.
**Over:** a store table written at each read.
**Because:** a Secret has no store record to carry an optional field, and a Tracker or metadata source reads its key at every call, so a stored last use would be a write per call. Since start is enough to see what still reads a Secret.
**Revisit if:** people need a Secret's last use from before the last restart, such as to retire one no part has read in months.

## Secrets sealed with age

An instance from before `.sealed` holds `<key>/key.txt` and `<secrets>/<name>.age`. They are not read. The start logs one warning with their count and goes on with those Secrets unset. Move each by hand with the plain `age` tool. The value goes straight from `age` into `bowerbird`, so it never touches a disk or a terminal:

```sh
for file in /secrets/*.age; do
  name=$(basename "$file" .age)
  age -d -i /key/key.txt "$file" | bowerbird secret set "$name" && rm "$file"
done
rm /key/key.txt
```

In a container, run `age` on the host and pipe into `docker exec -i <container> /bowerbird secret set "$name"`. Run `bowerbird secret` as the user `serve` runs as: its files are mode 600.
