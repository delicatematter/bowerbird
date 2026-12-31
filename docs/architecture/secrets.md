# Secrets

How Bowerbird keeps keys and passwords, so that [invariant 6](../../INVARIANTS.md), no plaintext secrets, holds. Read it before you change how a secret is stored, named, read, sent or deleted, or when you choose where an install keeps its key. A mistake here either shows a value or makes every stored secret unreadable.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../diagrams/secrets-dark.svg">
  <img src="../diagrams/secrets-light.svg" alt="At start, a key that opens every sealed file lets Bowerbird serve; a key that does not, or a missing key with sealed files, refuses the start. With no key and no sealed files, an empty writable key folder gets a new key. Later, a value is sealed into its file, opened at each use, and sent only to the address it was given for.">
</picture>

**What is protected.** A copy of the secrets folder without the key, such as a backup, opens nothing. It still shows how many secrets there are, their names and how long each value is, because values are not padded. A screenshot, a log or an answer never shows a value.

**What is not.** Anyone who can read the key folder, or Bowerbird's memory, reads every value.

**Where the key lives.** Whoever runs the install picks one:

| Mount at `/key` | What happens |
|---|---|
| A folder that holds the key | The key is used. Keep it apart from the secrets folder and its backups. |
| An empty, writable folder | The first start writes the key there. Back it up. |
| Nothing | The key lives in the container and is lost with it. The next start then refuses the secrets it cannot open. |

## Storage

### Four folders, each a fixed path and one flag
**Chose:** `/state` (database, config, `settings.yaml`), `/secrets`, `/cache` and `/key`. The flags `--state-folder`, `--secrets-folder`, `--cache-folder` and `--key-folder` move them. No setting does.
**Over:** one data folder with paths under it, and a settings file anywhere.
**Because:** each needs different care. The key and the secrets must not share a backup, and the cache may be lost. A setting cannot say where the folder with the settings is.

### One AES-256-GCM-SIV key
**Chose:** 32 random bytes in `<key>/key`. Each secret is `<secrets>/<name>.sealed`: a new random 96-bit nonce, then the ciphertext and tag. The secret's name is the associated data, so a file moved to another name does not open. The code is `aws_lc_rs`, which is already linked for TLS.
**Over:** `age`; plain AES-256-GCM.
**Because:** `age` brought 74 crates for one small job. A symmetric key needs no post-quantum scheme. Random 96-bit nonces are safe far past the few thousand seals an install makes. If one repeats, GCM-SIV shows only that the same value was sealed under the same name.
**Given up:** nobody can seal a secret without the key. It is set through the page, or on the machine with `bowerbird secret set`.
**Revisit if:** secrets are ever sealed somewhere the key is not.

### A start never makes a key over existing secrets
**Chose:**

| Key | `.sealed` files | The start |
|---|---|---|
| opens them all | any | goes on |
| missing, unreadable or wrong | one or more | is refused, naming the key and the file |
| missing | none | makes a key (mode 600), if the key folder is empty and writable |
| missing | none, and the key folder is missing, not empty or not writable | is refused, naming the folder |

**Over:** making a key whenever none is found.
**Because:** a new key would leave the old secrets unreadable, and the next one set would mix two keys.

### A secret is read from its file when it is used
**Chose:** the start opens every file once, to find a wrong key. After that, each use reads and opens its file. A set writes a temporary file and renames it into place. Line endings at the end of a value are dropped.
**Over:** every value held in memory from the start.
**Because:** `bowerbird secret set` writes while `serve` runs, and the next use sees the new value. A file is under 1 KB and opens in microseconds, so these reads may block in an `async fn` ([rust.md](../conventions/rust.md#code-shape)).
**Given up:** a secret set on the command line does not wake what waits for it. A tracker without its secret stays off until the next start or config save. A secret set through the page loads the tracker at once.

### Plaintext never reaches disk
**Chose:** core dumps are turned off at start, before any secret is read. The core size limit goes to 0, the hard limit too. On Linux the process is also made not dumpable, because a core pattern that pipes to a program ignores the limit.
**Over:** `mlock`.
**Because:** encrypting swap is the host's job, and containers get very little `mlock`.

### A secret's type does not print it
**Chose:** a secret in memory is a `Plaintext`, a `Password` or a `TokenValue`. None has `Display` or `Serialize`, and `Debug` writes no value, so a log line or error that takes one does not compile or shows nothing. Two source rules keep it so:
- `SECRETS_EXPOSED` lists every call that takes the value out, and where it goes.
- A field or parameter named as a secret (`password`, `api_key`, `token`) is refused as a `String`.

Text that Bowerbird did not write, such as a site's answer, can still hold a key. The log writer redacts each value in every line by the names keys go by (`redact_names`). A parse error of a file or answer that may hold a secret names the place and never quotes it.
**Over:** masking each stored value as a line is written, which keeps every value in memory and misses an encoded one; redacting only where each line is logged, which a new line forgets.
**Because:** a new log line is safe without its author thinking of it, and a mistake fails the build or a test.
**Given up:** a site's key under a name nobody lists is caught only where the tracker's own values are marked ([trackers.md](trackers.md)).

### A secret's last use is kept in memory
**Chose:** `Secrets::get` takes what reads the value (`SecretUse`) and keeps the time and that use for each name. `secret_list` answers it as `last_use`. `peek` reads without marking a use, for a save's comparison and a tracker's state.
**Over:** a row written at each read.
**Because:** a tracker or metadata source reads its key at every call, so a stored last use would cost a write per call. Since the last start is enough to see what still reads a secret.
**Revisit if:** people need a last use from before a restart, such as to retire an old secret.

### The HTTPS key is another tool's file
The one secret that is not sealed here: [https.md](https.md#the-certificate-is-two-files-read-again-every-minute).

## Names

### A field holds a name
**Chose:** settings and config hold a secret's name (`qbittorrent.password`), never its value. A page sends the value in `settings_save`'s `secrets` and the name in the field. The name defaults to the field's place, which is `tracker.<id>.<field>` in config. `secret_remove` is refused while anything names the secret.
**Over:** the value in the field.
**Because:** a config item or settings file can then be shown, compared and committed whole.

### A field names only a secret of its own
**Chose:** a config item names only secrets under `<kind>.<id>.`, and a setting only those under its section (`qbittorrent.`). Both are checked at save and at load.
- A config item that breaks this at load is left out and named in `config_list`. A setting is left empty ([settings.md](settings.md)).
- In a kind with a secret field, a new id may not nest under another: no `site.access` beside `site`.
- The environment sets no secret field ([settings.md](settings.md)).

**Over:** naming any secret, or a list of Bowerbird's own that no field may name.
**Because:** any caller, a token included, can point an item at an address of its choice. If it could name another item's secret, or the session signing key, that secret would be sent there.

### An empty secret field takes its own name when that secret is set
**Chose:** a secret field that is left out or `""` names its own place (`tmdb.api_key`, `tracker.<id>.username`) once that secret is set. A required setting names it even before, so its group loads and reads Not set. Null on a field that allows it means none, which is what Remove writes.
**Over:** a name only when the field holds one; doing this only on the page.
**Because:** after `bowerbird secret set` and before the first save, every page would otherwise read the secret as missing, and a new tracker could not be saved.
**Given up:** a setting sees a secret set on the command line only at the next start or settings save.

### A save deletes the secrets it leaves unnamed
**Chose:** a save that deletes a config item, empties its secret field or resets a setting also deletes the secret named there. It keeps one that something else still names or that the same save sets. Only a secret under the item's or section's own prefix goes. The answer lists them in `secrets_removed`, and so does a `plan`: both come from `Config::work`.
**Over:** leaving them for `secret_remove`, or a second call from the page, which can fail alone and which an agent would not make.
**Because:** a key that nothing uses should not stay stored. The prefix keeps a hand-edited file that names another secret from deleting it.

### Secret operations live in `bowerbird_settings::config`
**Chose:** `secret_list` and `secret_remove` register there, not in `bowerbird-secrets`. An operation sets a secret only through `settings_save`'s `secrets`, which refuses Bowerbird's own, such as `auth.session_signing_key` and `webhook.signing_key`. `bowerbird secret set|rm|ls` works on the files alone, so its `rm` does not check what names a secret.
**Over:** putting them in the secrets crate.
**Because:** they need to know what names each secret, and only config and settings do.

## Where a secret may be sent

### A moved address needs its secret again
**Chose:** `settings_save` refuses a save that would send a stored secret to another scheme, host or port, unless the save gives the secret again (`config/secret_address.rs`). For plain http, another proxy counts as a move. `indexer_test` sends no secret past what the saved tracker reaches, nor to another address of its own host ([indexers.md](indexers.md)).

A stored secret that has no address yet may get one from a person. A token has to give the secret again, or it could clear the address in one save and set its own in the next. A new tracker is the exception (`ConfigKind::SECRETS_FIRST`), because an agent stores a tracker's keys before it adds the tracker ([adapters.md](../adapters.md)).
A token also gives a tracker's secrets again when its save lets the tracker reach a new host: the tracker's adapter gains one, or the tracker moves to an adapter that lists one. `Indexers::reaching_further` compares what each saved tracker reaches before and after the save, on or off, as `indexer_test` does.
**Over:** clearing the secret on a move; asking a token alone; comparing an adapter's `hosts` only when that adapter is saved, which misses a tracker that moves to another one.
**Because:** whoever may save an address could otherwise have the stored secret sent to theirs.
**Not covered:** a person's own save sends the keys to the hosts it adds. Its answer and Activity name them.
**Revisit if:** agents often stop here for a host the site plainly owns.

### A key can come from Prowlarr
**Chose:** a value in the `secrets` of `settings_save` and `indexer_test` is the text typed, or `{"prowlarr": 4}`: the key the connected Prowlarr has for its site 4. The server reads it there and treats it as typed from then on. One read serves all keys of a site. A Prowlarr that does not answer refuses the whole call, and no field, because nothing typed is wrong. A Prowlarr not saved yet is given with its `url` and `api_key`.
**Over:** the key in the answer of `prowlarr_test` or `tracker_list` for the page to send back, which would show it.
**Because:** a page, a log and an answer hold only the site's number and which keys Prowlarr gives.
**Not for a token**, unless it gives that Prowlarr's `url` and `api_key`: it could otherwise have a key it never saw sent to an address of its choice.

### Credentials follow no redirect to another place
**Chose:** the shared HTTP client follows a redirect only to the same scheme, host and port, or from http to https on the default ports. Any other fails and names where it led. Metadata calls follow the same rule.
**Over:** reqwest's default policy; a second client for requests without a secret.
**Because:** reqwest drops only Authorization and Cookie when the host changes, and sends a body again on a 307. `X-Api-Key` and the qBittorrent login would reach the other host. When a metadata API moves, change its url.

### A URL field takes no user, query or fragment
**Chose:** every URL field in config and settings (`url_field::check`) refuses a user or password, any query and any fragment, at save and at load. A refused config item is listed without the value. A settings file that holds one stops the start and names the key.
**Over:** refusing only query parameters whose names look secret; dropping the setting and starting without it.
**Because:** a site names its key as it likes, and no address Bowerbird is given needs a query. A dropped setting would start Bowerbird without a download client or sign-in, and only the log would say so.
**Revisit if:** a service's address needs a query. That field then says why and checks its own.

## Secrets sealed with age

An install from before `.sealed` files holds `<key>/key.txt` and `<secrets>/<name>.age`. Bowerbird does not read them: the start logs one warning with their count and leaves those secrets unset. Move each with the `age` tool. The value never touches a disk or a terminal:

```sh
for file in /secrets/*.age; do
  name=$(basename "$file" .age)
  age -d -i /key/key.txt "$file" | bowerbird secret set "$name" && rm "$file"
done
rm /key/key.txt
```

With a container, run `age` on the host and pipe into `docker exec -i <container> /bowerbird secret set "$name"`. Run `bowerbird secret` as the user that `serve` runs as, because its files are mode 600.
