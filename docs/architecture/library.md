# Library

### The folder names the film
**Chose:** a film folder's name decides title and year; a folder named exactly `Title (Year)` is read as written, others go through the Parser; the file name fills in only what the folder lacks.
**Over:** parsing the file name first, as for a Download.
**Because:** Radarr picked these folder names from TMDB, so they are the cleanest names on disk. The Parser treats `.` as a separator, which breaks `Mr. Smith`.
**Revisit if:** Roots arrive that were not organised by Radarr.

### No year, no match
**Chose:** a film with no year in folder or file name is reported `no_year` and not adopted.
**Over:** adopting it by name alone.
**Because:** remakes share names, and a wrong adoption marks a Part `available` that is not, so it is never fetched.
**Revisit if:** the scan can ask a Metadata source to pick the year.

### Titles match by name and exact year, offline
**Chose:** reuse a film Title whose year is equal and whose name is equal ignoring case and punctuation; otherwise create one.
**Over:** asking a Metadata source during the scan.
**Because:** a library of hundreds of films at TMDB's rate limit is minutes for one scan, and no credentials exist yet. Matching the Title to TMDB is the Metadata source's job later, as for `want_add`.
**Revisit if:** off-by-one years (cinema versus digital release) leave duplicate Titles, or a Want added without a year (never reused, since its year is NULL) gets downloaded again over the adopted file.

### The folder decides film or show
**Chose:** a folder is a show's when it holds a season folder (`Season 01`, `Specials`) or a video named `S01E02`, `1x02` or by air date; the folder names the show (`Show (Year)` or `Show`), the season folder fills in a season the file name lacks. A show's Kind is a guess from the names (air dates: daily show; bare numbers: anime; else series).
**Over:** a Kind per Root, or asking TMDB.
**Because:** a Root holds any Kind (INVARIANTS.md 1), and Sonarr and Radarr layouts differ in exactly this. A wrong Kind costs nothing: the Want and the match set it.
**Revisit if:** films ship with `S01E01`-like names, or show folders without season folders hold films' extras.

### Episodes adopt before any match, seasonless when the name lacks a season
**Chose:** a scanned episode becomes a Part by season and number when its name has them; an air date or an anime's Absolute number makes a seasonless Part, holding the air date, or the Absolute number in `number`. The match gives such a Part the metadata's season and number (air date equal, or `AbsoluteNumbers` equal) instead of adding another. A later scan finds a show's Title through the files already adopted from its folder, since the match renames it.
**Over:** guessing season 1; leaving such files unadopted until a match; a separate `absolute` column.
**Because:** the file is on disk now and must not be fetched again; only the metadata knows where a daily episode or Absolute number sits. Keeping the Part's id keeps its media file. `number` holds the Absolute number only while `season` is NULL, which avoids a migration for a state that a match ends.
**Revisit if:** a seasonless Part outlives its match (the metadata lacks it) and confuses Search or upgrades.

### Media file paths are relative to their Root
**Chose:** `media_file.path` relative to its Root, with `root_id` beside it.
**Over:** absolute paths.
**Because:** moving a Root, or mounting it elsewhere, is then a Config change and not a rewrite of every row.
**Revisit if:** a media file must live outside any Root.

### Naming tokens write Radarr's quality names
**Chose:** `{quality}` renders `Bluray-1080p`, `WEBDL-2160p`, `Remux-2160p`, as Radarr does.
**Over:** our own snake_case words (`blu_ray`).
**Because:** files Bowerbird places sit beside files Radarr placed, and the Parser reads both back to the same Quality on a rescan.
**Revisit if:** the Parser stops reading these names.

### A scan is one Event per Root, with counts
**Chose:** one `library_scanned` per Root scanned, carrying the Root id and counts, appended in the adoption's transaction; no progress reporting.
**Over:** a `part_available` per adopted file, or progress Events during the walk.
**Because:** a first scan adopts hundreds of films, which would flood Sinks. A scan of 500 film folders takes well under a second, too short to need progress. 6k episodes adopt in under 100 ms.
**Revisit if:** a scan on a cold spinning-disk Root takes more than a few seconds, or a Sink needs the adopted paths.

### One Library item holds the Roots
**Chose:** one Config item, `config/library/library.yaml`, with a map of Roots, `default_root`, the Placement script, the Naming scheme and `max_gone_percent`; an item under another id is ignored.
**Over:** a Config kind per Root, with the script and the default elsewhere.
**Because:** which Root is the default and whether the script's names exist are checks across Roots; inside one item they are plain validation, and one file reads as the whole Library.
**Revisit if:** Roots need per-Root settings that make the one file unwieldy.

### Tags remember who set them
**Chose:** a `title_tag` row per Tag with its origin; a refresh replaces only `classifier` rows, and `removed` hides a Tag the Classifier would give.
**Over:** a JSON list on the Title, or recomputing from metadata minus a stored blacklist.
**Because:** a person's correction must outlast every refresh, and one row per Tag answers "who said so" without a second structure.
**Revisit if:** Tags need history (who changed one, when).

### The Classifier is a pure function in core
**Chose:** `tag::classify(kind, year, &TitleFacts)`, called by the store at insert (Kind and decade only), match and refresh.
**Over:** a plugin point, or a script.
**Because:** the store writes Titles and cannot depend on the library crate; the rules are a table over metadata words, tested in one place.
**Revisit if:** people want their own Tag rules; then a script over `TitleFacts`, like the Placement script.

### What a scan could not match is a table
**Chose:** a `library_unmatched` table each scan replaces for its Root, in the transaction that appends `library_scanned`; the Event keeps only the count.
**Over:** carrying the paths and reasons in the Event, or keeping the list in the memory of the process that scanned.
**Because:** a CLI or stdio MCP scan runs in its own process, so an in-memory list never reached `serve`'s UI. The Event would need `Unmatched` and `Unmatchable` moved into core and a field the log keeps forever, for a list the next scan replaces.
**Revisit if:** a Sink needs the skipped paths.

### A rescan marks deleted files gone, behind a guard
**Chose:** a recorded media file whose path no longer exists (`NotFound` only) gets `gone_at`; a Part left with no live file goes from `available` to `missing`, so the Want's normal schedule searches it again, and a `skipped` Part stays skipped. A gone file that comes back is adopted again. The scan refuses, changing nothing in that Root, when the Root is empty or more than `max_gone_percent` (default 10) of its files are gone, unless `confirm_gone` is set.
**Over:** deleting the rows; marking gone with no limit; refusing an empty root even when confirmed.
**Because:** an unmounted Root looks exactly like one whose files were all deleted, and marking them gone would queue it all for download. A deliberate cleanup removes a few Titles; a lost disk or mount removes far more, and a refused scan costs one rerun. Keeping the row keeps the Part's history. A confirmed empty Root lets one that really was emptied catch up.
**Revisit if:** union filesystems with many branches lose one branch (under 10%) unnoticed, or scans run on a schedule, where a refusal would also stop adoption.
