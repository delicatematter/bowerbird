# Library

### The folder names the film
**Chose:** a film folder's name decides title and year; a folder named exactly `Title (Year)` is read as written, others go through the Parser; the file name fills in only what the folder lacks.
**Over:** parsing the file name first, as for a Download.
**Because:** Radarr picked these folder names from TMDB, so they are the cleanest names on disk. The Parser treats `.` as a separator, which breaks `Mr. Smith`.
**Revisit if:** Libraries arrive that were not organised by Radarr.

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

### Media file paths are relative to the Library
**Chose:** `media_file.path` relative to the Library's root.
**Over:** absolute paths.
**Because:** moving a Library's root, or mounting it elsewhere, is then a Config change and not a rewrite of every row.
**Revisit if:** a media file must live outside any Library.

### Naming tokens write Radarr's quality names
**Chose:** `{quality}` renders `Bluray-1080p`, `WEBDL-2160p`, `Remux-2160p`, as Radarr does.
**Over:** our own snake_case words (`blu_ray`).
**Because:** files Bowerbird places sit beside files Radarr placed, and the Parser reads both back to the same Quality on a rescan.
**Revisit if:** the Parser stops reading these names.

### A scan is one Event, with counts
**Chose:** one `library_scanned` per scan carrying the Library id and counts, appended in the adoption's transaction; no progress reporting.
**Over:** a `part_available` per adopted file, or progress Events during the walk.
**Because:** a first scan adopts hundreds of films, which would flood Sinks. A scan of 500 film folders takes well under a second, too short to need progress.
**Revisit if:** a scan on a cold spinning-disk Library takes more than a few seconds, or a Sink needs the adopted paths.

### A Library holds every Kind unless it says otherwise
**Chose:** `kinds` on a Library, defaulting to every Kind; `want_add` refuses a Kind the Library lacks, and `library_scan` refuses a Library without `film` until shows can be scanned.
**Over:** a required field, or inferring the Kinds from the naming scheme.
**Because:** Config written before the field keeps loading. Every naming scheme has film and episode templates, so it says nothing about which one is used.
**Revisit if:** mixed Libraries confuse agents more than a required field would cost.
