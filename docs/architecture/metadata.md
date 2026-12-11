# Metadata

### Earliest date anywhere, by TMDB release type
**Chose:** cinema is the earliest theatrical or limited theatrical date (types 3, 2) in any country, falling back to the primary release date; digital is the earliest type 4, physical the earliest type 5. Premieres (1) and TV (6) do not count.
**Over:** one configured region's dates.
**Because:** Indexers are global: a digital release in one country puts WEB rips everywhere. Premieres are festival screenings that produce no Releases.
**Revisit if:** Profiles need to wait for a local release, e.g. for dubbed audio.

### Out 90 days after cinema when nothing else is known
**Chose:** a Part with no digital or physical date is out 90 days after its cinema date.
**Over:** waiting for a digital or physical date to appear.
**Because:** TMDB often has only a cinema date for older films, which would otherwise stay `unreleased` forever. An announced digital or physical date always wins over the 90 days.
**Revisit if:** the Search stage wastes much time on films that are not out yet.

### A match without a tmdb_id takes only the same name
**Chose:** `want_match` with no `tmdb_id` takes the first search result whose name equals the Want's as `want::comparable` sees it (case and punctuation ignored), and otherwise fails with the candidates in the hint.
**Over:** taking TMDB's top result.
**Because:** fetching the wrong film is worse than one more call. An agent can pick from `title_search` and pass the id.
**Revisit if:** most Wants come in with names that differ from TMDB's spelling.
The worker's automatic match is stricter; see engine.md, "The worker matches only an unambiguous result".

### `want_match` and `title_refresh` live in the TMDB crate for now
**Chose:** the operations hold `Tmdb` directly; the store writes through `want::match_title` and `want::refresh_title`, which take any `TitleMetadata`. `bowerbird_tmdb::refresh` takes any `MetadataSource`, for the engine's timer to call (#84).
**Over:** a crate that picks the Metadata source by Kind.
**Because:** TMDB serves films and shows, so it is still the only source. The store side already works for any source, so a second one only moves the operations.
**Revisit if:** a second Metadata source lands, e.g. TheTVDB or AniDB for anime.

### One `tmdb.api_key` takes either TMDB key, told apart by shape
**Chose:** a JWT-shaped key (three dot-separated base64url parts) is a v4 read access token, sent as `Authorization: Bearer`; anything else goes as the v3 `api_key` query parameter. The File cache is keyed by the URL without the key.
**Over:** a second `tmdb.read_access_token` setting.
**Because:** the two shapes never overlap, and an operator pastes whichever the account page shows. Keying the cache without the key keeps a Secret out of file names and lets both forms share entries.
**Revisit if:** TMDB issues a key of a third shape.

### Shows from TMDB, numbered as TMDB numbers them
**Chose:** one Part per TMDB episode, keyed by season and number; specials are season 0; an episode is out on its air date; seasons are appended to the show request.
**Over:** TheTVDB, whose numbering indexers and scene groups follow more closely; one request per season.
**Because:** TMDB is already configured and cached, and its numbering matches TheTVDB's for most scripted shows. Appending keeps a 30-season show to three requests under the per-host interval.
**Revisit if:** releases for a show stop matching its Parts. Daily shows (numbered by air date), anime absolute numbers and scene numbering maps (design unknown 10) plug in between the source and the store: a mapping from TMDB's season and number to the numbering a Kind's releases use, applied where `PartMetadata` is built or at Decide, never as a second Part row.

### A refresh adds and redates, never changes a state
**Chose:** `refresh_title` adds Parts it has not seen through `want::add_part` as `Announced::Later`, so the Want's Scope decides whether they are wanted; it rewrites release dates of known ones and leaves their states and any Part TMDB dropped alone.
**Over:** re-deriving states from the new dates, or deleting dropped episodes.
**Because:** a known Part may be mid-Job or in the Library; `mark_out` already flips `unreleased` once a date passes. A dropped episode may still have a file.
**Revisit if:** postponed episodes sit in `missing` long enough to waste Searches, or the File cache (`cache_hours`, 24 by default) makes a moved air date or new episode arrive too late.
