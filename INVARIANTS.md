# Invariants

These rules always hold for Bowerbird and are not expected to change. Each is short, has no setting, and can be checked. Behavior, defaults and preferences are not invariants: they live in [`BEHAVIORS.md`](BEHAVIORS.md) and can change.

Only the owner changes this file. A change that breaks one of these is wrong, whatever else it does.

1. **One Library.** Everything Bowerbird holds is one catalog. Slicing it into collections is left to Jellyfin or Plex.
2. **Everything has an id.** Every entity has an id of the form `entity_<alnum>`, such as `want_h9F30sfGp2yTnMpq0`, and a release has the same id every time it is seen.
3. **Nobody is anonymous.** Every call comes from a signed-in person or a Token.
4. **Every indexer call is rate limited.**
5. **One Rust binary.** Bowerbird is one statically linked Rust binary that runs in a `FROM scratch` container.
6. **No plaintext secrets.** No secret is stored in plain text in a config file or in the database. Config and records hold a Secret's name; its value is kept encrypted.
7. **Shadow is one switch, read once at start.** In Shadow a chosen Release is recorded, not fetched: nothing new goes to a download client, and nothing Shadow starts writes into a Media path. The one exception is the hardlink check in setup, which removes each trial file and link at once. Everything else runs the same code as in Active. Switching takes a restart and cancels or converts nothing. A download added in Active finishes as in Active. The code asks which mode it is in only in the places a test lists; no feature has a Shadow variant.
8. **A failed upgrade never costs the file you hold.** The old file goes only after the new one is in place.
9. **No secret comes from the environment.** A secret is typed in and encrypted before it is stored.
10. **An unknown setting stops the start.**
11. **Every dependency is justified.** Each one is written down with what it is for and why it is worth the risk.
12. **Removing a download in qBittorrent never removes a library file.** Bowerbird gives the library its own copy or hard link. Downloads need a folder outside the library.
13. **Operations are not kept backwards compatible.** An agent always works from the current operation list. There is no official machine API.
14. **A Media path that is not loaded is a mistake, never a deletion: until it is back, Bowerbird reads it, changes nothing there and downloads nothing new for it.**

## Aims

Aims are directions, not rules: unlike the invariants above, they may be traded off.

- **Few dependencies, patched automatically.** Few external dependencies; updates applied automatically; known vulnerabilities watched for.
