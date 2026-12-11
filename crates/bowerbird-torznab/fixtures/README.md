# Fixtures

Torznab responses for tests and `indexer_test`. Hand-written in the shape the named source emits, not copied: Prowlarr and Jackett are GPL. Hosts, ids and keys are made up.

| File | Shape of |
|---|---|
| `prowlarr_search.xml` | Prowlarr's own Torznab feed: `<link>` and `<enclosure>` through Prowlarr with its key, `<category>` elements and attrs both, a tracker-specific category `100001`, `imdb` and `imdbid`. |
| `jackett_search.xml` | Jackett's feed: a magnet-only item, size only as an attr, `imdb` without `tt`, and `imdb` `0` for unknown. |
| `prowlarr_caps.xml` | Prowlarr's `t=caps`, matching the Torznab spec's caps layout. |
