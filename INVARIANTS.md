# Invariants

These rules always hold for Bowerbird and are not expected to change. Each is short, has no setting, and can be checked. Behaviour, defaults and preferences are not invariants: they live in the pinned issue "How Bowerbird behaves" (#159) and can change.

Only the operator changes this file. A change that breaks one of these is wrong, whatever else it does.

1. **One Library.** Everything Bowerbird holds is one catalogue. Slicing it into collections is left to Jellyfin or Plex.
2. **Everything has an id.** Every entity has an id of the form `entity_<alnum>`, such as `want_h9F30sfGp2yTnMpq0`, and a release has the same id every time it is seen.
3. **Nobody is anonymous.** Every call comes from a signed-in person or a Token.
4. **Every indexer call is rate limited.**
5. **One Rust binary.** Bowerbird is one statically linked Rust binary that runs in a `FROM scratch` container.
6. **No plaintext secrets.** No secret is stored in plain text in a config file or in the database. Config and records hold a Secret's name; its value is kept encrypted.
7. **Shadow is one switch, read once at start.** In Shadow a chosen Release is recorded, not fetched: nothing new goes to a download client, and nothing Shadow starts writes into a Media path. Everything else runs the same code as in Active. Switching takes a restart and cancels or converts nothing. A download added in Active finishes as in Active. The code asks which mode it is in only in the places a test lists; no feature has a Shadow variant.

## Aims

Aims are directions, not rules: unlike the invariants above, they may be traded off.

- **Few dependencies, patched automatically.** Few external dependencies; updates applied automatically; known vulnerabilities watched for.
