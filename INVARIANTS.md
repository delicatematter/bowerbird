# Invariants

These rules always hold for Bowerbird and are not expected to change. Each is short, has no setting, and can be checked. Behaviour, defaults and preferences are not invariants: they live in the pinned issue "How Bowerbird behaves" (#159) and can change.

Only the operator changes this file. A change that breaks one of these is wrong, whatever else it does.

1. **One Library.** Everything Bowerbird holds is one catalogue. Slicing it into collections is left to Jellyfin or Plex.
2. **Everything has an id.** Every entity has an id of the form `entity_<alnum>`, such as `want_h9F30sfGp2yTnMpq0`, and a release has the same id every time it is seen.
3. **Nobody is anonymous.** Every call comes from a signed-in person or a Token.
4. **Every indexer call is rate limited.**
