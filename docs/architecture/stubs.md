# Stubs

### HTTP Stubs beside the in-process Fakes
**Chose:** Stubs that speak each service's HTTP API, used by the Playground and by `stubs_flow.rs`, the one end-to-end test: the built binary against the Stubs over REST.
**Over:** only the Fakes in `bowerbird_core::fake`, or fixtures of our own structs replayed per test.
**Because:** a Fake replaces the client, so settings, URLs, auth, paging and the client code go untested, and nobody can click through the UI with one. Fixtures of our structs break on every struct change. The Fakes stay for the engine's own flow test and unit tests, which need control and no sockets.
**Revisit if:** a Stub grows logic of its own worth testing; that is the sign it is turning into a second implementation.

### The TMDB Stub can replay TMDB's recorded answers
**Chose:** `bowerbird_stubs::tmdb_fixtures` serves the raw TMDB JSON `bowerbird-tmdb` records, by a name built from the request; `Stubs::start_with_tmdb_fixtures` puts it in place of the catalogue's TMDB, and `stubs_flow.rs` runs a show end to end on it.
**Over:** the catalogue alone; real TMDB answers only inside the client crate's tests.
**Because:** these are TMDB's own wire answers, not our structs, so a struct change does not break them, and an end-to-end run on them catches shapes the catalogue never has (38 seasons, specials, empty announced seasons). They answer only the calls recorded, so the catalogue stays the default.
**Revisit if:** another service's Stub wants recorded answers too; the naming then belongs in shared code.

### A second binary, outside hard rule 1
**Chose:** crate `bowerbird-stubs` with a library (tests start it in-process on ephemeral ports) and a thin binary, shipped as image `bowerbird-stubs`.
**Over:** a hidden `bowerbird stubs` subcommand.
**Because:** stand-ins compiled into the product would ship to every user. Hard rule 1 describes the product binary.

### Downloads leave tiny Matroska files, some packed
**Chose:** a download is a timer, one at a time in the order added, that leaves a Matroska file of a few hundred bytes per video named after the Release (one per episode for a season pack): headers only, with the picture size the name claims and a film's or an episode's running time. Alien's Releases come as a stored RAR set (`.rar`, `.r00`, `.r01`), Arrival's behind a password. The file list and packing ride in the magnet (`x.file`, `x.pack`), so the Indexer and torrent client Stubs share no state.
**Over:** real torrent payloads or an embedded fixture video; a flag on each request to choose the packing.
**Because:** Verify reads the headers, not the frames, and a generated file needs no fixture with a licence to track. A per-film packing needs no new request shape for Bowerbird's real clients to carry.
**Revisit if:** a check starts decoding frames.

### The Playground's Bowerbird shares the Stubs' network
**Chose:** `network_mode: service:stubs`, so one `settings.yaml` and one Config, all on `127.0.0.1`, serve both Compose and two local `cargo run`s.
**Over:** service hostnames in Compose and a second set of files for a local run.
**Because:** one copy cannot drift. Download and Library paths sit under `/tmp/bowerbird-playground` in both for the same reason.

### An out-today film whose first search starts its Releases
**Chose:** a made-up film, Kestrel Point, out on digital the day the Stubs start. The Torznab Stub publishes its Releases from the first search for it, a 1080p web, a 2160p web, a PROPER and a remux minutes apart in the order the measured timings give (#329), each dated when it appears, through searches and the Feed alike. `hold_feed_at` holds that clock for a test on a Playground clock.
**Over:** starting at Stub start; starting when the Feed is first read.
**Because:** a Want added after release chooses at once, so collecting shows only for releases still to come. Every other Title is long out. Starting at Stub start would publish everything before anyone wants it; the Feed is read whether anything is wanted or not. The first search comes with `want_add`, so the sequence starts when someone wants the film.
**Revisit if:** a test wants the sequence again in one Stub run; it runs once per process.

### Stub sites shaped like trackers, misbehaving by URL
**Chose:** five sites on the Torznab Stub's port over its catalogue, Feed and out-today film (table below). Keys, password and cookie are fixed test values (`SITE_API_KEY`, `SITE_PASSKEY`, `SITE_USER` and `SITE_PASSWORD`, `SITE_COOKIE`). `/fault/<fault>/sites/...` misbehaves: `signed-out`, `reshaped`, `empty`, `unlinked` (public site), `expired` and `second-factor` (form site), `slow-<seconds>`, so an Indexer's `url` in its Config file picks the fault. The Torznab Stub keeps its own prefixes (`/busy/`, `/quiet/`, `/few/`, `/refused/<status>/`); new site faults go under `/fault/`. Torrent links redirect to the magnet, as `/passkey/` does, and fetch only a torrent the site listed; under `/links/torrent/sites/...` they answer with a torrent file instead, the key in its announce URL.
**Over:** a flag or settings file on the Stubs to switch faults or link answers.
**Because:** a choice in the URL needs no Stub state or restart, and two Indexers can face the same site behaving and misbehaving at once. Each site refuses a wrong key the way its kind does, so scripts meet the real traps: the passkey site answers **200 with an HTML error page**, not a 401.
**Revisit if:** a script needs a fault to start partway through a run.

| Site | Feed | Search | Paging | Key | Wrong key | A script must handle |
|---|---|---|---|---|---|---|
| `POST /sites/rpc` | JSON-RPC `getTorrents`, `[api_key, {}, limit, offset]` | filter `search`, `name` (`S01E03`), `imdb`, `tmdb`, `tvdb`, `category` (`Movie`, `Episode`, `Season`) | `offset`, `limit` (10, at most 100); `results` is the total | first param; `DownloadURL` carries it as `torrent_pass` | JSON-RPC error `-32001`, status 200; download 403 | torrents as an object keyed by id, in no order (sort by `Time`); every number a string; `Time` in Unix seconds; `ImdbID` without `tt`; null ids |
| `GET /sites/rss/<passkey>` | RSS, newest 50, one page | `GET /sites/rss/search?passkey=&q=&cat=movies\|tv&page=`, a bare array; no `q` browses the newest | `page` from 1, 25 a page, no total | in the path and in every link | HTML error page, **status 200**, on feed, search and download | size from `enclosure`, seeders only in `description` text; search gives no link, build `download/<id>/<passkey>`; `added` is UTC with no zone |
| `GET /sites/cookie/t.json` | no `q` | `q` (text, or an IMDb id), `cats` (`11` films, `7,14` episodes and season packs) | none: the newest 50 | `SITE_COOKIE` as the Cookie header, on search and download | 302 to `login.php` | a bare array; `imdb-id` empty, not null; link built as `download.php/<t>/<name>.torrent` |
| `GET /sites/form/torrents.php` | no `search` and no `imdb` | `search`, `imdb`, `cat` (`movies`, `tv`) | `page` from 1, 50 a page, `a.next` while there are more | the `sid` cookie a sign-in sets: `GET login.php` for a hidden `token`, `POST login.php` with `token`, `username`, `password`; good for an hour of the Stubs' clock | the form again with `div.error`, status 200; without a session, 302 to `login.php` | HTML rows (`div.torrents > div.torrent`), size as `1.40 GiB`, seeders in a span, `added` in the site's zone (+01:00) with none written |
| `GET /sites/public/torrents` | no `query` and no id | `query`, `imdb`, `tmdb`, `tvdb`, `season`, `episode`, `type` (`movie`, `tv`) | `page` from 1, `limit` (20, at most 50); `count` is the total | none | `signed-out` answers an HTML 403 | magnets in the listing; `torrent_url` redirects to the same magnet |

`reshaped` makes `torrents` an array with ISO `Time` (rpc); the feed Atom and the search `{"results": [...]}` (rss); `data.items` with `size` as text (public); `{"torrents": [...]}` (cookie); the form's token field `csrf` and the rows a table (form). `expired` ends the first session opened under it after one page; `second-factor` answers a right password with a code prompt (`form#two-factor`). Recorded answers: `crates/bowerbird-stubs/fixtures/sites/`. Each site's built-in Indexer script and its Fixtures: `crates/bowerbird-indexers/scripts/` (indexers.md). `stubs_flow` runs one site per test, so its call count isolates that Indexer's Rate limit.

### The sign-in sites follow common wire shapes ([#407](https://github.com/delicatematter/bowerbird/issues/407))
**Chose:** a form site shaped like common form trackers (a `login.php` form, HTML rows read by selectors, a dated column in the site's own zone with no zone written), plus a hidden form token, which many such sites add; and a cookie site shaped like common cookie trackers (`t.json` answering a bare JSON array, a 302 to `login.php` once the cookie is stale). Both redirect a caller they do not know rather than answering 401. Every session value the form site gives out is kept so a test can look for it (`Stubs::site_sessions`), and its sign-in posts are counted (`Stubs::site_sign_ins`).
**Over:** JSON for the form site; a 401 for a stale cookie.
**Because:** a site that makes you sign in on a form almost never has an API, so its script must read HTML; a script that never met a redirect to the sign-in page would mistake one for an empty page. Only the wire shape follows real sites.
**Revisit if:** a real site of either kind answers in a shape these do not cover; its script becomes the example.

### Torrent files carry their magnet inside `info` ([#385](https://github.com/delicatematter/bowerbird/issues/385))
**Chose:** a Stub torrent file is a v1 file whose `info` holds the name, size, empty pieces and the Release's magnet as `x-magnet`. The torrent client Stub reads the magnet back and ids the torrent by the file's info hash, as qBittorrent does. The Stub sites answer one under `/links/torrent/`, and the Torznab Stub under `/files/`, only for the key a link carries. Each prefix follows its own family's style (`/fault/<x>/`, `/busy/`), so they stay apart.
**Over:** real pieces; a second id scheme the two Stubs share.
**Because:** the torrent client Stub needs the file list and packing the magnet already carries, and the Stubs still share no state. Bowerbird computes the info hash itself before adding, so a wrong hash in the Stub would show as a lost download.
**Revisit if:** a check starts reading pieces.

### Misbehaving Releases by name, on by default
**Chose:** the torrent client Stub stalls with no data, stalls a third done with no seeders, errors, leaves only a sample or will not add a Release whose group is `STALL`, `NOSEEDS`, `ERROR`, `SAMPLE` or `REJECT`. Gladiator, Pulp Fiction, Inception, Interstellar and Whiplash each get one such Release that wins Decide.
**Over:** a Stubs flag that turns misbehaviour on.
**Because:** the marker rides in the name, so the two Stubs still share no state, and the Playground shows recovery with no setup. Every other film takes the happy path, so the tests that use them stay steady.
**Revisit if:** a test needs one of those films to behave.

### A generated catalogue beside the hand-written one
**Chose:** `GeneratedCatalogue`, films and shows made from a seed with our own SplitMix64, served by `Stubs::start_generated` or `--generate-films`/`--generate-shows`; built whole at start, names leaked to the `&'static str` the hand-written catalogue uses. `bowerbird-stubs library` writes the matching tree.
**Over:** a `rand` dependency; generating lazily per request; changing the catalogue types to owned strings.
**Because:** a crate's generator may change its numbers between releases, and the rehearsal must be repeatable. At 500 films and 6,000 episodes the whole catalogue is a few megabytes, so laziness buys nothing; leaking a few hundred kilobytes once per process beats touching every Stub that reads a name. The hand-written catalogue stays the default, so no test that names a film changes.
**Revisit if:** a test starts many generated Stubs in one process, or a catalogue grows past tens of thousands of entries.

### Tests wait for a condition, never for a time
**Chose:** one wait, `bowerbird_stubs::wait::until`, that checks the product's own state until a deadline; tests start Bowerbird on port 0 and wait out its startup scan.
**Over:** fixed sleeps; picking a free port in the test; a setting that holds the startup scan; listening to the Live stream instead of polling.
**Because:** a sleep is too short on a loaded machine and too long everywhere else, and a "nothing happened" sleep passes without the worker having looked. A port picked by the test can be taken before Bowerbird binds it, by another test's server the test would then call. Waiting out the startup scan changes no default that other tests assert. Polling every 50 ms costs a few requests a second; a stream would need a client in every test for no steadier result.
**Revisit if:** a wait's deadline (20 s) is reached by something slow but correct; that is a slow product path, not a reason for a longer deadline.

### A Playground clock, not short intervals, for the soak
**Chose:** `--playground-clock RATE@SINCE` on `serve` and `--clock` on the Stubs: `date::now_seconds`, `date::instant` and SQL's `'now'` run RATE times real time, and the worker's sleeps shrink by RATE. SQL follows through `strftime` and `unixepoch` overridden on each connection.
**Over:** short intervals for every schedule; replacing SQLite's VFS clock; binding the time into every statement.
**Because:** short intervals skip the real ones (the 15-minute Feed, the daily search, the comb, retention by days, six-month still-wanted) and several are not settings. The VFS needs `unsafe`, and binding touches every table's defaults in five crates. Without the flag nothing is overridden, so a normal run pays nothing.
**Revisit if:** a timer measured with `Instant` and not `date::instant` (rate limits, sink retries, the Root probe's retry) starts to matter to a soak; those still run in real time.

### Skyhook and Radarr's metadata service share the TMDB Stub's port
**Chose:** their routes nest under `/skyhook/v1/tvdb` and `/radarr/v1` on the TMDB Stub's server, answering from the catalogue first and then from the answers recorded from the real services, built into the binary.
**Over:** two more ports and flags.
**Because:** one address for metadata keeps `StubSettings`, the Playground's compose file and every test's port list as they are; the recorded answers ship in the image without a mounted folder.
**Revisit if:** a test needs one metadata service down while the other answers.
