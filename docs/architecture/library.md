# Library

### The folder names the film
**Chose:** a film folder's name decides title and year; a folder named exactly `Title (Year)` is read as written, others go through the Parser; the file name fills in only what the folder lacks.
**Over:** parsing the file name first, as for a Download.
**Because:** Radarr picked these folder names from TMDB, so they are the cleanest names on disk. The Parser treats `.` as a separator, which breaks `Mr. Smith`.
**Revisit if:** Media paths arrive that were not organized by Radarr.

### An id in a folder name names the Title
**Chose:** the scan reads `[tmdbid-1]`, `[imdbid-tt1]`, `[tvdbid-1]`, `{tmdb-1}`, `{imdb-tt1}` and `{tvdb-1}` in a film or show folder's name, any case (`folder_id`). The first one counts, every one leaves the name. Only a Title carrying that id is the same, never one that merely shares the name, and the worker matches it by one lookup. The source judges whether the id fits the Kind: an IMDb id on a show is looked up like any (TMDB's `find`, TheTVDB's `/search/remoteid`), and one the source does not know is a match attempt with its reason.
**Over:** reading the name only; trusting the id only when the name agrees.
**Because:** Jellyfin, Plex, Radarr and Sonarr write these forms, and an id is how two Titles with one name and year are told apart (#1042).
**Revisit if:** another form turns up in real libraries.

### No year, no match
**Chose:** a film with no year in its names, inside its container or in an `.nfo` beside it is reported `no_year` and not adopted.
**Over:** adopting it by name alone.
**Because:** remakes share names, and a wrong adoption marks a Part `available` that is not, so it is never fetched.
**Revisit if:** the scan can ask a Metadata source to pick the year.

### What the name cannot place is looked at inside
**Chose:** for a new film whose names give no title or year, read the container's headers (Matroska segment title and tags, MP4 `©nam`/`©day`, `IMDB`/`TMDB` tags), then `<stem>.nfo` or `movie.nfo`; a written title and year win as a pair. A written title with no space (a release name) goes through the Parser; one with spaces is read as written. A written year counts only beside a written title or id. Every new film's ids are read too, so a translated name joins the Title that has them. Known files are not read again for clues.
**Over:** listing it unrecognized; asking TMDB by the file's name; reading every file each scan; parsing every written title.
**Because:** a person's library has files named by hand (`stirb.langsam.mkv`) that a tagger or Kodi labeled; headers and a small text file cost milliseconds, a metadata search per file costs the rate limit. Show episodes are not looked at: their folder already names the show. Segment titles are often release names, but the Parser cuts `Death Race 2000` at its "year" and drops the dot of `Mr. Smith`. A phone stamps `©day` on every home video, so a year alone would adopt them as films.
**Revisit if:** files with neither tags nor `.nfo` stay a large share of `no_year`.

### An adopted file's resolution and Header: the name's, else the picture's
**Chose:** a scanned file whose name gives no resolution takes its video track's picture size, mapped by `Picture::resolution` (the rule Verify uses), read by the same `HeaderReader`. Its Source stays unknown. Every new file is opened, and its length and picture size are stored on its media file (`Header`). A known file is opened again while its resolution is unknown or it has no Header in a container Bowerbird reads, so files adopted before get them at the next scan.
**Over:** the picture overriding the name, as Verify does at Place; a second parser for the scan that reads fewer bytes; storing where the resolution came from; opening only files whose name gives no resolution, which kept a first scan from opening every episode.
**Because:** most hand-named films (`Title (Year).mkv`) read "Quality unknown" though their headers say, and a collector checks a file's own length and picture against the film's. At Place the picture is checked against a Release's claim; an adopted file's name was written by whoever filed it. `HeaderReader` already seeks past `mdat` and Clusters and reads only a few boxes of `moov` or the Matroska Info, Tracks and Tags; a second parser would be a second answer. Nothing shows or uses the origin. A Source in a container is an encoder's guess at most.
**Revisit if:** a first scan of a large Media path on a network share takes minutes in the header reads, or later scans slow on files whose headers never give length or picture (those follow `headers_read`, #2394).

### A file the scan could not read says why, in `unchecked`
**Chose:** a parse failure is `unreadable`, an I/O error `cannot_open`, a 0-byte file `empty`, one shorter than its container says `cut_short` (process.md); a scan stores it in the media file's `unchecked`, opens `container` files again once it has learned to read their extension, and a read that works clears it (#797, #1036). A held file's failed read stores nothing at first; two failures in a row store `unreadable` or `cannot_open`, by cause (#2394).
**Over:** checking a file's first bytes to tell random bytes (`not_media`) from a container the parser trips on (`not_understood`); leaving such a file unmarked, which read as healthy and was opened at every scan.
**Because:** nothing acts differently on the two, and a byte check is one more way to misjudge a file (a CMAF segment opens with `styp`, not `ftyp`). A file that would not open (permissions, a share down) may open later, and one that did not parse may once the reader is fixed or learns its container.
**Revisit if:** a person needs to tell the two apart to fix a file.

### Titles match by name and exact year, offline
**Chose:** reuse a film Title with an id the file carries, else whose year is equal and whose name is equal ignoring case and punctuation; otherwise create one.
**Over:** asking a Metadata source during the scan.
**Because:** a library of hundreds of films at TMDB's rate limit is minutes for one scan, and no credentials exist yet. The worker matches adopted Titles to the Metadata source afterwards, a few at a time (metadata.md).
**Revisit if:** off-by-one years (cinema versus digital release) leave duplicate Titles, or a Want added without a year (never reused, since its year is NULL) gets downloaded again over the adopted file.

### The folder decides film or show
**Chose:** a folder is a show's when it holds a season folder (`Season 01`, `Specials`) or a video named `S01E02`, `1x02` or by air date; the folder names the show (`Show (Year)` or `Show`), the season folder fills in a season the file name lacks. A folder without a year takes the year every episode that gives one agrees on, which tells two shows of one name apart. A show's numbering is a guess from the names (air dates: Tag `daily`; bare numbers: Tag `anime`), added to a Title the scan creates.
**Over:** a Kind per Media path, or asking TMDB.
**Because:** a Media path may hold films and shows alike, and Sonarr and Radarr layouts differ in exactly this. A wrong Numbering Tag costs little: a person removes it, and a match keeps it.
**Revisit if:** films ship with `S01E01`-like names, or show folders without season folders hold films' extras.

### A folder of Title folders reads Titles below
**Chose:** a folder with no video whose own folders hold a video, a disc or a season reads `titles_below`, not `no_video`. It is listed, not walked.
**Over:** walking it as a nested Media path; refusing a Media path whose children are such folders.
**Because:** a Media path set one level too high is a setup mistake, and walking it would adopt every Title under a path the person did not mean. The one extra read happens only for folders already without a video. A film folder that lost its film but kept a video in a subfolder (extras) reads Titles below too; either way nothing there is taken in.
**Revisit if:** people need nested Media paths (see file-safety.md, Which overlaps are refused).

### Episodes adopt before any match, seasonless when the name lacks a season
**Chose:** a scanned episode becomes a Part by season and number when its name has them; an air date or an anime's Absolute number makes a seasonless Part, holding the air date, or the Absolute number in `number`. The match gives such a Part the metadata's season and number (air date equal, or `AbsoluteNumbers` equal) instead of adding another. A later scan finds a show's Title through the files already adopted from its folder, since the match renames it.
**Over:** guessing season 1; leaving such files unadopted until a match.
**Because:** the file is on disk now and must not be fetched again; only the metadata knows where a daily episode or Absolute number sits. Keeping the Part's id keeps its media file. `number` holds the file's Absolute number only while `season` is NULL; `part.absolute` is the source's, set at match.
**Revisit if:** a seasonless Part outlives its match (the metadata lacks it) and confuses Search or upgrades.

### Media file paths are relative to their Media path
**Chose:** `media_file.path` relative to its Media path, with `media_path_id` beside it.
**Over:** absolute paths.
**Because:** moving a Media path, or mounting it elsewhere, is then a Config change and not a rewrite of every row.
**Revisit if:** a media file must live outside any Media path.

### Naming is fixed
**Chose:** folder and file names fixed in code (`naming::placed_path`).
**Over:** four editable templates with tokens and validation.
**Because:** the names are what Jellyfin, Plex and the films already on disk expect.
**Revisit if:** a media server needs another layout.

### Naming writes Radarr's quality names
**Chose:** the quality in a name is `Bluray-1080p`, `WEBDL-2160p`, `Remux-2160p`, as Radarr does.
**Over:** our own snake_case words (`blu_ray`).
**Because:** files Bowerbird places sit beside files Radarr placed, and the Parser reads both back to the same Quality on a rescan.
**Revisit if:** the Parser stops reading these names.

### A multi-episode file names every episode
**Chose:** a file holding S02E05 and S02E06 is `Show - S02E05-E06 [Quality]`; a longer run is first to last (`S02E05-E08`), and numbers with a gap are each written (`S02E01-E03-E05`). A list too long for the name gives its first numbers and a count (`S02E01-E03-E05 +97 more`): a range would claim episodes the file lacks. The rows hold every episode, so a scan of a recorded file reads none from its name. A scan reads the name back to the same episodes. Files already on disk keep their names.
**Over:** `S02E05E06`, or naming the first episode only.
**Because:** `S02E05-E06` is the form Plex documents and Jellyfin reads, as a run from first to last; a name with the first episode only hides the second from them and from a person. Packed `E05E06` is one Plex does not list.
**Revisit if:** a media server reads the run differently; a file holds episodes from two seasons (only the first season's numbers are written, since the file sits in its folder); or gap files turn up (Jellyfin reads `S02E01-E03-E05` as 1 to 5).

### A long title is cut, not the name around it
**Chose:** the title in a name is at most 140 bytes, less when the rest needs the room, cut on a character boundary; year, quality and extension stay whole, and an episode list gives its first numbers and a count. A cut file name ends in 12 letters hashed from the whole name (`[qkzmwhtbxofa]`), so two names alike up to the cut stay apart.
**Over:** cutting the whole name to fit, or refusing to place.
**Because:** a file name holds 255 bytes and the placing name adds about 33, so a long or non-Latin title made Place fail; the quality tag is what the Parser reads back on a rescan.
**Revisit if:** placing names stop adding a suffix, or a filesystem with a shorter limit is supported.

### A scan is one Event per Media path, with counts
**Chose:** one `library_scanned` per Media path scanned that changed something (adopted, gone, profiled, or a different unmatched list) or is the Media path's first, carrying the Media path id and counts, appended in the scan's commit; no progress reporting. Files a stopped scan's chunks adopted are counted as known by the next scan.
**Over:** a `part_available` per adopted file, or progress Events during the walk; an Event for every scan.
**Because:** a first scan adopts hundreds of films, which would flood Sinks. A scan of 500 film folders takes well under a second. 10,000 new episodes take about 28 s, past the revisit point below; chunked adoption keeps pages answering, so progress is still not needed. The worker scans every interval, and an Event per scan buried Activity under identical lines (#263); whoever starts a scan gets its result in the output.
**Revisit if:** a scan on a cold spinning-disk Media path takes more than a few seconds, or a Sink needs the adopted paths.

### Each Media path's last scan is stored, one row per Media path
**Chose:** every scan that is not refused overwrites its Media path's row in `library_last_scan` in the scan's transaction, with its duration and the path scanned; `media_path_list` and the gauges read only that row, never process memory (#641, #442).
**Over:** the last `library_scanned`, pieced out with the `library_scan` Schedule's runs; an Event for every scan; a copy in process memory.
**Because:** a quiet scan logs no Event, so after a restart the Event showed an older scan, and a quiet scan by hand left no trace anywhere. The row holds the scan's own counts. A copy in memory is a second answer that a restart forgets. The path keeps a Media path moved elsewhere from showing the old place's scan.
**Revisit if:** pages need more than the last scan per Media path.

### Free space is read when asked, and never totaled
**Chose:** `media_path_list` and `/metrics` read each Media path's free and total bytes through one `statvfs` read (`gauges::spaces`) on every call, 2 s at most, skipping a path whose earlier read has run past that (`Statting`, one per process); nothing is stored. The top-level `held` totals Titles, files and bytes; no free space is totaled.
**Over:** storing the last reading; a total of free space.
**Because:** a stored reading is stale the moment a download lands, and a hung mount must not hang the page. Two Media paths on one filesystem or one ZFS pool report the same free bytes, under different filesystem ids for datasets, so a sum would count the room twice.
**Revisit if:** people want a Library-wide free figure; it needs the pool, not the path.

### One Library item holds the Media paths
**Chose:** one Config item, `config/library/library.yaml`, with the list of Media paths in order (each with its id and placement rules) and `ask_when_missing_more_than`; an item under another id is refused, and so is a delete of it, which would drop every Media path past the rule that keeps one (#1854).
**Over:** a Config kind per Media path, with the order elsewhere.
**Because:** the order and unique ids are checks across Media paths; inside one item they are plain validation, and one file reads as the whole Library.
**Revisit if:** Media paths need settings of their own that make the one file unwieldy.

### Tags remember who set them
**Chose:** the `TitleRecord` maps each Tag to its origin; a refresh replaces only the `classifier` ones, and `removed` hides a Tag the Classifier would give.
**Over:** a plain list of Tags on the Title, or recomputing from metadata minus a stored blacklist.
**Because:** a person's correction must outlast every refresh, and one origin per Tag answers "who said so" without a second structure.
**Revisit if:** Tags need history (who changed one, when).

### The Classifier is a pure function in core
**Chose:** `tag::classify(kind, year, &TitleFacts)`, called by the wants crate at insert (Kind and decade only), match and refresh.
**Over:** a plugin point, or an Adapter.
**Because:** the wants crate writes Titles and cannot depend on the library crate; the rules are a table over metadata words, tested in one place.
**Revisit if:** people want their own Tag rules; then an Adapter over `TitleFacts`.

### A field a Title gains from the source fills at its next refresh
**Chose:** a new `TitleRecord` field the source serves, such as `genre` (#1874), is empty on stored Titles until their next match or refresh (#2016). A released film, or a show whose Want is done with `future` off, is refreshed only when a person asks.
**Over:** a backfill at open, or a lookup per stored Title.
**Because:** the store is frozen: records only grow, and a read must take the old shape as it is. A backfill would spend a metadata call per Title.
**Revisit if:** a field must be there for every Title at once, such as one a rule reads.

### Tags say what a Title is, not where it comes from or who made it
**Chose:** the Classifier tags no country, studio or network (#1947). Stored ones go at the Title's next refresh; a film already out is refreshed only when a person refreshes or rematches it.
**Over:** keeping them as Tags, or showing them apart from the descriptive ones; filtering stored ones where Tags are read.
**Because:** beside `documentary` or `standup`, `us` and a studio slug read as noise, and no placement rule or `used_for` in the fixtures matches one. A stored Tag does not say which fact gave it, so a reader cannot filter them.
**Revisit if:** someone wants a Media path or a Tracker for one network or country; then a Placement rule field over the facts, not Tags.

### A Tag a person adds holds at most 40 characters, checked only where it is added
**Chose:** `tag_add` and `want_add` refuse a Tag over 40 characters in its saved form (#1889). Reading a Tag, an Import's labels and the Classifier are not limited. The page's `tagOf` and limit are held to Rust's by one case file, `tag_forms.json`.
**Over:** the limit inside `Tag::new`, or the page sending what was typed and showing the server's form after.
**Because:** a check on read would stop a stored longer Tag from decoding, and an Import refusing a label would drop the item. Showing the form before Add is the only way a person sees the rewrite before it is kept. Asking the server on every key would keep one rule, at a round trip per key. The case file catches drift only where it holds a case, so each place JavaScript and Rust differ gets one (a final `Σ`, #2202).
**Revisit if:** a longer Tag from an Import or the Classifier shows up in practice (chips and Events wrap it meanwhile), or the page's form and the saved one differ for a Tag in use.

### What a scan could not match is a table
**Chose:** a `library_unmatched` table each scan replaces for its Media path, in the transaction that appends `library_scanned`; the Event keeps only the count.
**Over:** carrying the paths and reasons in the Event, or keeping the list in the memory of the process that scanned.
**Because:** the list outlives a restart, and the Event would need `Unmatched` and `Unmatchable` moved into core and a field the log keeps forever, for a list the next scan replaces.
**Revisit if:** a Sink needs the skipped paths.

### A moved file's record follows it
**Chose:** before any Media path's walk, a recorded file off its path (`NotFound` only) follows an unrecorded video, at any depth outside a recycle bin: in its own Media path first, then in the others only for a file nothing there fit. Same byte size, and the same running seconds, width and height wherever both have one; with no header on either side it follows only when the new name gives the record's Title and Parts (a film's year included, so a yearless Title's header-less film never follows). Several fitting on either side: the name decides, else none follows and the file is gone plus new. Following moves the same rows (`media_path_id` and `path` only), so id, Part, quality, revision, judged size and header stay. A gone row may follow unless its Title was removed or its Part holds another live file; following brings it back and closes its `file_gone`. An absent or overlapping Media path takes no part, an empty one only under `confirm_gone`. Without it, an unrecorded video that fits a record of the empty Media path is neither adopted nor listed: it is left alone until `confirm_gone` lets the record follow it (#1253).
**Over:** a content hash; re-adopting at the new path, as before; a grace period before a missing file is gone.
**Because:** a tidy script renames and moves (#1219). Re-adopting lost the download's quality words and judged size, and a film moved into a subfolder read as deleted. Size and header are already known or cheap: listing is a stat, and only same-size candidates are opened. A hash reads whole files. Gone rows as candidates catch an Adapter that runs after the scan, so no grace period is needed. An empty Media path stays refused because an unmounted disk with copies elsewhere looks the same; adopting the moved files meanwhile gave each Title its file twice, and `confirm_gone` then found nothing to pair.
**Revisit if:** two distinct files of one size and one header turn up often enough that names keep refusing to decide.

### A folder added again under a new id takes over the old id's rows
**Chose:** at each scan's start, a Media path no longer configured whose `library_last_scan` path is a configured Media path's path gives that Media path all its media file and ignore rows and every Title's pick of it, under the store's lock (#1855, #1926). A row the new id already has at that path stays behind. Its unmatched rows are dropped: the new id's scan lists them again.
**Over:** following each file by relative path and size, as moved files do; moving the rows when Config saves.
**Because:** the old id is gone from Config, so following never looks at its records, and its films read as second videos of their own Titles. The last scan's path says the folder is the same, so nothing per file is guessed. Config's save hooks only check and hold no store, and the worker scans a Media path as soon as it is added.
**Revisit if:** a Media path is removed before any scan of it, or added again at another mount point of the same disk.

### A file of another size at a recorded path is a new file
**Chose:** a walked video whose size differs from its path's record (live or gone, Title not removed) is read like a new file and recorded under a new id, for the same Parts, with its name's quality, its own Header and resolution, and no judged size. The rows as they were go in `library_scanned`'s `replaced`. The size is checked again under the store's lock; a file that changed since the walk waits for the next scan (#1313).
**Over:** comparing mtime; reading every known file's header each scan; a second row beside the old one.
**Because:** Sonarr or Radarr can replace a file under the same name, and a Shadow choice waiting for a new file then waited forever. The walk already stats each file, so the check costs nothing, and only a changed file is opened. A tag edit changes mtime and keeps the video, and no record holds an mtime. The table keeps one row per path and Part, so the old record lives on only as the Event's snapshot. What it cannot catch: a replacement of exactly the same byte size.
**Revisit if:** same-size replacements turn up, or a page needs a file's history at one path.

### A path only replaced rows hold is not known
**Chose:** an upgrade's replaced row keeps its path but does not make the path known. A file found there is new: measured, and adopted under a new id, or followed by a moved record. A replaced row of another Part stays. One of the same Part is deleted, because the table holds one row per path and Part. A path that was known when the scan started and was replaced during it is left out (#1328).
**Over:** reviving the replaced row under its old id; a table that allows two rows per path and Part.
**Because:** Sonarr, Radarr or a person can put a file back where an upgrade deleted one, and it was never adopted. Its Part then held a file Bowerbird did not know, and a Shadow choice for it waited forever. A new id keeps Job ids such as `shadowed_over` from taking the new file for the old one. A deleted replaced row loses little: the upgrading Job's `replaced_files` and `release_placed` keep the file as it was. A Job from before #893 has no `replaced_files`, so its list of replaced files drops that file. A two-row table needs a migration, and the store has none.
**Revisit if:** something besides `job::replaced_after` reads replaced rows as history.

### A Part that holds a file takes no second one from a scan
**Chose:** a new video for a film or episode that still holds a file is listed `extra_video`, not recorded (#1480). Its row stores the Parts that hold it, as the scan found them; `library_unmatched` reads both files' headers when listed, so the person can keep one (`file.keep`, #3078). Held means a live row that this scan did not find missing, in any Media path: a second copy kept in another root (a 4K library beside an HD one) is listed too. A multi-episode file is recorded only for its episodes that hold nothing. An episode whose own file went takes its multi-episode file (#1569), unless Radarr or Sonarr said the file is not that episode's. A gone file that comes back stays gone for a Part that took another file meanwhile, and is listed. A file at a path where an upgrade retired the Part's file is still recorded: it is the old file put back.
**Over:** recording it as a second copy; telling a copy from another film by its name or running time.
**Because:** an upgrade retires every live file of its Part, so a second row is a delete order for a file Bowerbird did not place. A sequel or another cut put in the film's folder looks like a better copy, and once an upgrade places a smaller file beside it, the walk calls it the largest (BEHAVIORS.md 8.9). A name or running time guesses, and a wrong guess deletes a film. Listed, a real copy costs a person one pick in the web UI.
**Revisit if:** people drop better copies beside held files often enough that picking each by hand is a chore.

### A replaced row that is gone was of a Part its Job placed
**Chose:** `job::replaced_after` counts an id in a later Job's `replaced` with no row left as a replaced file of each Part that Job placed. An earlier Job's file then reads Replaced, not Gone, after a file is recorded at its old path (#1403).
**Over:** a Part on each `replaced_files` entry; keeping the replaced row.
**Because:** the replaced row's Part is the only thing lost, and the Job's own Parts hold it. No stored shape changes, and Jobs from before #893 read right too. The cost: a later Job that placed several Parts but replaced the file of only some can make an earlier Job of another of them read Replaced, not Gone. That also needs a file put back at a replaced path.
**Revisit if:** History shows such a Job as Replaced where it was Gone, or something besides `make_room` hard-deletes `media_file` rows a Job replaced.

### A Job that finds a file missing runs a whole scan first
**Chose:** before a placement, and before a removal that deletes, a live file of the Title not at its path starts one `library_scan` of its Media path (every Media path when the missing files span several), awaited; then the Job reads the records again. A file still not found, gone or under a refused scan, is treated as gone: a placement does not join a folder no longer on disk, and the removal names it in `files_not_found`. A removed Title's `file_gone` Warnings close, and so does one whose Parts a placement gives a file again. A removal plan does not scan.
**Over:** pairing only the Title's own missing files, outside a scan.
**Because:** the scan already settles moved and gone files under its refusals (#1220); a second path would need its own `too_many_gone` and Warnings. The cost is a Media path's walk, only when a file is missing. A plan changes nothing, and a scan writes.
**Revisit if:** walking a large Media path makes placements noticeably slow when tidy scripts run often.

### A file gone from disk is a Warning, not a download
**Chose:** a recorded media file whose path no longer exists (`NotFound` only) and that follows no unrecorded video gets `gone_at`; a Part left with no live file goes `skipped` and its Title raises one `file_gone` Warning, answered `want` (the Parts join the Title's Want and go `missing`, or become the first Want of a Title that had none) or `remove` (`title_remove`, unless other files of it are on disk). The file coming back, or another taking its place, closes the Warning (`warning_closed`).
**Over:** `missing` again so the worker fetches it; deleting the rows.
**Because:** people delete files on purpose (BEHAVIORS.md 8.4). `skipped` is the state that fetches nothing and that `want`, through the Want's Scope, turns back into `missing`. Keeping the row keeps the Part's history and lets a returning file revive it.
**Revisit if:** people want a Part kept `available` while its Warning is open.

### A Want whose file is gone reads Needs help
**Chose:** a `skipped` Part in its Want's Scope that an open `file_gone` names counts as Needs help, computed where the Want's state is (`want::activity`), so a done Want reopens until the Warning is answered or the file comes back. While it is open, the Title's held files are not upgraded either (`want::available`).
**Over:** storing the Part as `needs_help`; the Want staying Done.
**Because:** Done with nothing held is false (#1223), and BEHAVIORS.md 8.4 says nothing downloads until the person answers. Computed, it adds no stored state and clears itself when the Warning closes. Reopening would otherwise start the backlog search's upgrade searches for the other episodes of a done show. A dismissed `file_gone` still holds these back: dismissing hides the Warning, it does not answer it. A person's own Search or Profile change (`search_now`) still upgrades, on purpose.
**Revisit if:** a person wants a show's other episodes upgraded while one file's Warning waits.

### A scan decides what is gone under the store's lock
**Chose:** the walk's missing files are checked again in the store call that commits the scan: only a path a live row still holds and that is still `NotFound` is gone, and the unmounted-disk guard counts those. A placement deletes the file it replaced in the store call that commits the replacement, after the commit.
**Over:** skipping Parts held by a running Job; a per-Title lock between scans and placements; deleting after the store's lock is let go.
**Because:** under the one connection's lock a replaced file is no longer live, and it is off disk unless the guard kept it. A delete after the lock let a scan see the replaced file still on disk at a path no live row holds, adopt it, and then raise a false `file_gone` for a file Bowerbird deleted itself. That covers every writer, not just Jobs, and keeps the library crate off the engine's tables. The re-check stats only the few missing files while holding the lock, and the delete stats and removes only the replaced files.
**Revisit if:** something deletes a live file before committing its replacement, or a delete on a slow mount holds the lock too long.

### A file being placed is left to its placement
**Chose:** a Job writes each destination to table `in_flight` before anything is placed there; the transaction that records the Job's next transition, placed or ended, forgets them all. The scan's commit, under the store's lock, leaves out every path in flight, and following a moved file never moves a record onto one (#1275, #1285).
**Over:** one lock per Media path, held by a scan and by a placement; writing the media file row before the rename; the hold in memory only.
**Because:** a scan adopted a file renamed into place but not yet recorded, as a new file or a stranger's Title. Asked under the lock, a file on disk is either in flight or recorded. A lock would hold placements through a whole scan's walk and header reads, and the Placer's copy comes before its rename, so it would block scans for a whole copy too. A row before the rename is a live record of a file that may never arrive. A hold in memory ended with the process, so a scan between a restart and the Job's next Place adopted the file a crash left unrecorded; the row lasts until the Job itself moves on, and a Job that ends without placing lets the next scan have the file.
**Revisit if:** two Bowerbird processes share one Library.

### The unmounted-disk guard refuses one Media path, not the scan
**Chose:** a Media path that is missing or does not read is refused. One that is empty while files are recorded there, or that has more than `ask_when_missing_more_than` (default `10%`) of its recorded files still missing after moved files are followed, is refused unless `confirm_gone` is set. A missing file is left out of that count when each of its Parts holds another live file in the same Media path: Sonarr and Radarr upgrade by deleting the old file and importing one under a new name. Whoever recorded the new file counts, this scan or an Import before it (#1673): in Shadow the hourly Import often takes the upgrade first. A file in another Media path was not seen on disk by this scan, so it excuses nothing. Nor does another piece of the same film, or a file of another Part, so an emptied Media path is still refused. A Part that held two files there, which a Profile without upgrades allows, loses one without it counting. The check runs after adopting, since only then is it known which Parts got a new file; a refusal rolls the adoption back. What followed stands under a refusal. A refused Media path changes nothing but its files' not-found marks; the other Media paths are scanned and the refusal is that Media path's `refused`. The operation fails only when every Media path refuses.
**Over:** failing the whole scan at the first refusal.
**Because:** an unmounted Media path looks exactly like one whose files were all deleted. Media paths sit on separate disks, so one lost mount must not stop the others' adoption, above all on the timer.
**Revisit if:** union filesystems with many branches lose one branch (under 10%) unnoticed.

### A file missing under a refusal is marked not found, and nothing reads the mark but counts
**Chose:** a scan refused `too_many_gone` sets `not_found` on each live file it found missing; one refused `missing` or `empty` sets it on every live file of the Media path, `unreadable` on none. Any scan of the Media path that is not refused clears every mark, and a file that follows elsewhere loses its own. `title_list` and `title_get` count a Title's marked files (`not_found`), and `media_path_list`'s `held` and the Library bytes leave them out (#1900); no Part state, Want state, Warning or search reads it (#1222).
**Over:** a stat of every live file whenever `title_list` or `title_get` is served.
**Because:** the Library list is polled and a show holds hundreds of files, often on a network share, where a hung mount would hang the page. The scan already stats them. A mark only a refusal sets is short-lived: a scan not refused pairs or marks gone in the same pass (#1219).
**Revisit if:** something other than a scan comes to find files missing and has no scan to run.

### A refused scan is a Warning about the Media path, kept until a scan succeeds
**Chose:** a refusal raises one `scan_refused` Warning naming the Media path, not a Title, and no answer: a scan of the Media path that succeeds closes it, and a new cause replaces it. The latest refusal (`ScanRefusal`) and the path refused are kept in `library_scan_refusal` while the Warning is open, written and removed with it; `media_path_list` gives it beside the last good `last_scan`. The refusal is decided and kept under the store's lock, so a scan that succeeds meanwhile cannot be overtaken by it.
**Over:** a Warning per refused scan; an answer that closes it; a table of every refusal; leaving refusals client-side; the refusal in process memory; its counts and cause on the Warning itself.
**Because:** the worker refuses an unmounted Media path at every interval, unseen until a person opens its Library tab (#282). A closed Warning would come back at the next interval, and only a scan, after a person looked, settles it. After a restart the page shows the same refusal, counts included, and a repeat of the same cause raises nothing. The Warning has only a reason and a time, not the cause and counts the Library tab shows, and widening the Warning for one kind would change a type every page reads.
**Revisit if:** a Warning about something other than a Title or a Media path is needed; then the Warning should name what it is about generically.

### library_unmatched counts each filter within the other
**Chose:** counts by reason within `media_path_id`, by Media path within `reasons`, `waiting` within `media_path_id`, and `ignored` whatever the filters. With no `reasons`, only reasons that wait on a person (`Unmatchable::waits`, all but `removed`) are listed.
**Over:** counts across every row whatever the filters (#1866: the tab, the list and the Reason filter read 4, 5 and 5).
**Because:** each option's count is what choosing it lists, so one `limit: 1` read serves the tab and both filters and the numbers agree. A removed Title's files were kept on purpose, so they wait on nobody and are listed only under their reason; the tab stays while they or ignored paths are there, so that filter can reach them.
**Revisit if:** a filter needs counts within `under`.

### A Media path's missing folder is created only if it never held a file
**Chose:** at startup and on each probe, the worker creates a Media path's missing folder when its parent exists and no media file was ever recorded in the Media path; otherwise the probe fails and the scan refuses, each logged once until it changes.
**Over:** always creating it; never creating it.
**Because:** a new Media path (a fresh volume) should just work, but for a Media path that held files a missing folder means a disk not mounted, and creating it would fill the disk underneath with placed files.
**Revisit if:** a Media path's parent is itself a mount point that may be missing.

### Scans run on a timer, and adopt what is new
**Chose:** the `library_scan` Schedule scans every Media path, one at a time, at first start and every 6 hours by default ([schedules.md](schedules.md)). A file not known is adopted unless `library.add_files_found_on_disk` is off; then it is listed `auto_adopt_off`, and `library_scan` with `add_files_found_on_disk: true` takes it in. A removed Title is never taken in again: its gone rows are not revived and its new files are listed `removed`, until it is asked for again.
**Over:** a filesystem watcher; scanning only on request.
**Because:** a person adds films by hand and expects them to show up (BEHAVIORS.md 8.2). Inotify does not cross NFS or SMB, and a scan of 500 folders takes under a second.
**Revisit if:** a scan of a cold spinning-disk Media path takes long enough to matter every few hours.

### A removed Title asked for again adopts its kept files at once
**Chose:** asking for a removed Title again (`want_add`, or a match onto it) makes each of its gone rows live again, in the same transaction, through the one `want::bring_back`, when the Guard finds at its path a regular file of the recorded size that no other Title's live row holds (`media_file::adopt_kept`). Its Part goes `available` and the path leaves the unmatched list. Any other file there is a stranger's.
**Over:** the Placer taking a gone row's path as the Part's own; scanning the Title's folders at `want_add`.
**Because:** otherwise the kept files read `removed` until the next scan, and a fresh Release under the same name is refused by the Guard, so every Part needs help (#1233). Recognizing them only at Place still downloads what is held; a scan reads a whole Media path to settle one Title.
**Revisit if:** files a removal kept are often changed on disk before the Title is asked for again; #1220's pairing by size and header could judge them then.

### What exists keeps its folder; what Bowerbird makes has the year
**Chose:** a placed file joins the folder the Title's live files already have in that Media path (its Part's, else its season's, else the show's, with our season folder); only a folder Bowerbird makes is `Title (Year)`, and a Title without a year gets none. Files are named by our pattern either way.
**Over:** placing every file at the fixed path.
**Because:** never renaming or moving what exists includes not splitting a Title across a person's folder and ours on an upgrade (BEHAVIORS.md 8.11). `Title (Year)` keeps remakes apart.
**Revisit if:** people want a rename-to-fixed-names operation.

### A namesake's folder carries its id
**Chose:** a folder Bowerbird makes for a Title whose `namesakes` place it after the source's first gets ` [tmdbid-1]` (a film) or ` [tvdbid-1]` (a show; its TMDB id when it has no TVDB id, its IMDb id when it has neither). The place is kept at the match, so the folder is decided when first made and later files join it; a Title matched without a place gets the plain folder.
**Over:** an id on every folder; searching the source when the folder is made.
**Because:** the plain name then means the source's first, as the scan reads it, so what Bowerbird writes reads back to the same Title. Ids on every folder would differ from Radarr's names beside them.
**Revisit if:** two Titles still meet in one folder.

### A person settles an unmatched file by picking, not by renaming
**Chose:** `library_adopt` records one video file as the picked Title's media file (found by the pick's ids, else name and year, else created) and `library_ignore` keeps a path and everything under it out of every scan. A scan drops from its unmatched list any path already recorded. It still stores an ignored path's row, and readers hide it through `unmatched::NOT_IGNORED`, so taking the ignore back lists it at once (#1979). An ignored film or episode keeps the reason a scan last gave it, else is written `unscanned` (#2172). Metadata comes after: the worker matches the Title in its turn, and the UI calls `title_refresh` at once so the person sees the result.
**Over:** asking people to rename files so the next scan places them; fetching metadata inside `library_adopt`.
**Because:** Bowerbird never renames what exists (BEHAVIORS.md 8.11), and the library crate does not reach the metadata source; `bowerbird-metadata` depends on it, not the other way round.
**Revisit if:** the UI's `title_refresh` call stops being worth its request now the worker matches within minutes (#255).

### A running scan is a Nudge, not state
**Chose:** a scan nudges `scan {media_path_id, running}` at the start and end of each Media path; pages show Running from that, and the last result or refusal from `media_path_list`, read again when the scan ends.
**Over:** a `scanning` flag in `media_path_list`.
**Because:** the worker and the operation each own a `LibraryScan`, so a flag needs state shared between them, for something that lasts a second on most Media paths. A page opened mid-scan misses the start; it sees the result when the scan ends.
**Revisit if:** scans of large Media paths take long enough that a page opened mid-scan matters.

### What the Library holds gets a Want at each scan
**Chose:** each scan gives every matched Title with a live file, no Want, no Profile and no `locked`, from any Media path, its one Want under `library.profile_for_files_found_on_disk`, over the Parts it holds; a show's `future` is `library.get_new_episodes_of_shows_found_on_disk`. One `want_added` each, by no one, in the scan's transaction. A Want done at once is marked done without `want_fulfilled` (#1063).
**Over:** a Profile on the Title with no Want, which the backlog search upgraded with nobody asking (#1057: only a Want looks for better); setting it only when a Title is created; an operation that applies it to earlier ones.
**Because:** one pass covers new and earlier Titles, and a Title with no Profile and no `locked` is one nobody chose for: `want_add`, `title_set` and an Import set one or the other, so a person's choice is never replaced. An unmatched or `needs_pick` Title is known only by a name guessed from its folder, so a Release for another film could fit it and replace the person's file: it waits until matched, and the scan after that gives it its Want. An adopted film's Want is fulfilled at once and searched only when its file is off target, after everything else; a show's with `get_new_episodes_of_shows_found_on_disk` stays open and is upgraded while more may come. The worker scans at startup, so a changed setting applies within one scan interval, or at once with `library_scan`. A Title the setting gave a Want keeps its Profile when the setting changes.
**Revisit if:** people want a changed `profile_for_files_found_on_disk` to reach Titles an earlier one gave a Profile.

### A film in numbered pieces is one film with several files, only when certain
**Chose:** in a film folder, when the largest video is one of a set named alike but for one `cd`/`disc`/`dvd`/`part`/`pt` number, numbered 1 to n with none missing, the set is one Part with a media file per piece (`piece` 1..n) only when it is certain: a disc word with no two pieces feature length (60 minutes), or `part`/`pt` with every piece's container read at under 45 minutes. Otherwise the largest is the film and the rest are `extra_video`, and each scan splits a Part joined from such a set, keeping the largest. Decide weighs a join's summed size; an upgrade retires every piece. No scan records a join it is not certain of, so no piece is a guess.
**Over:** joining any such set (#266); using the film's running time, which the scan does not have: it comes with the match, after adoption.
**Because:** `Part 1` and `Part 2` are as often two films of one story as one film cut in two, and an upgrade of a wrong join deletes a film (BEHAVIORS.md 8.9). A wrong refusal only lists a piece as an extra. Different years or titles differ outside the number, so they never form a set; a length that cannot be read proves nothing. Place runs the same rule on a Download's videos ([placement.md](placement.md)), so it never places a set the scan would split.
**Revisit if:** a `part` set should join once the match's running time says it adds up to the film; or split films of 45 to 60 minutes a piece show up unjoined; or sets show up loose at a Media path's top level, which the walk does not join.

### The worker scans a Media path as soon as Config adds it
**Chose:** the worker's probe loop wakes on every Library change; a Media path it had not seen, or whose path changed, is probed and then scanned alone. In Shadow it is scanned without the probe, which writes a file. A start scans nothing: the `library_scan` Schedule does.
**Over:** the Settings page calling `library_scan` after its save.
**Because:** a Media path added by Onboarding, Settings or an agent is scanned the same way, and a page that closes mid-save leaves no path unscanned. The page shows the scan from its `scan` nudges and `media_path_list`.

### A Media path that takes only shows holds no film
**Chose:** in a Media path whose placement rules all take shows, every video outside a show folder is `no_show_folder`, even one whose name, tags or `.nfo` name a film (#1085, #1104). Being the default for films counts as a rule taking films (#2127).
**Over:** adopting the film and warning that it sits in the wrong Media path.
**Because:** the placement rules say this path never takes films, so a film found there was put there by mistake. Unmatched, it shows on the Library's Unmatched tab for a person to move on disk.
**Revisit if:** people keep films in a shows path on purpose and want them counted as held.

### `library_scan` answers as the scan starts
**Chose:** the call answers with the Media paths it scans and `started_at`; the scan goes on in a task. Each Media path's `last_scan` or `refused` in `media_path_list` is its result; `title_list`, `library_unmatched` and `warning_list` hold what it found. A second call while that scan runs is refused.
**Over:** answering each Media path's counts and first 20 adopted, unmatched and gone once the scan ends (#290 capped that answer at 20).
**Because:** a full scan of a real library takes minutes, longer than an MCP call waits (#1537). It is not a run of the `library_scan` Schedule: a call takes `media_path_id` and `add_files_found_on_disk`, which a Schedule run cannot pass.
**Revisit if:** a caller needs one scan's adopted paths rather than the Titles.

### A called scan does not wait for the Schedule's
**Chose:** only scans a `library_scan` call started keep each other out. The Schedule's run, an added Media path's scan and the moved-files scan run beside one.
**Over:** one lock over every scan.
**Because:** the moved-files scan runs inside a Job's round, which would then wait minutes behind a full scan. Two scans already ran side by side before.
**Revisit if:** two scans at once are seen to adopt or mark gone the same file twice.

### A held file's HDR: headers over name, read once per build and change
**Chose:** when a scan reads a file's headers, the HDR they state replaces the name's; HDR10+ on a PQ picture stays, since only frames carry it. A placed file keeps its Release's HDR and its name carries it (`[WEBDL-2160p][DV]`) (#2250). A scan reads a held file's headers only when they were never read, the file's size or modified time changed, or another Bowerbird build read them (`headers_read`): another version, or the same version from another commit. It reads every such file at once, with no pace and no cap, and records each read as it is made (#2394). A failed read is tried once at every later scan. The second failure in a row records its cause, `unreadable` or `cannot_open`, and raises its Warning. An `unreadable` file holds nothing, so a wanted Part is searched again; a `cannot_open` one only warns.
**Over:** reading each held file once and never again (`color_read`, #2267); a cap of 500 a scan; a pace of 100 reads a second (#2381); a bound on retries.
**Because:** a file read by this build and unchanged has nothing new to say, and a new build is how a fix to the reader reaches files already held (#2414). A Matroska or MP4 read is one open and 0.5 to 13 KB, no frame. A retry costs one open a scan, and a Warning only on the second failure keeps a passing fault quiet. `version` holds the build as `system_info` reports it, version and commit, so a deploy of a fix reads every held file once even when the version number stays the same; a restart of the same binary reads nothing again. A binary built without `BOWERBIRD_COMMIT` records commit `unknown`, so local builds of one version count as one build: a local fix to the reader reaches held files only from a build given its commit. A file that will not open is most often a permission or mount change over the whole Library, not a broken file; replacing every such file would download the Library again.
**Revisit if:** the reads after an update are seen to stall playback on a spinning disk.

### Files read before `color_stated`: read once more
**Chose:** `headers_read.color_stated` is an optional bool, and a scan reads again a file whose read has none, so a held file read before #2408 gains it at the next scan.
**Over:** a plain bool, missing read as false; a version bump.
**Because:** a missing key read as false leaves an SDR file read before #2408 not known for good, so Prefer HDR replaces it.
**Revisit if:** another fact of a read is stored; the same shape reads old files once for it.

### An `profile_for_files_found_on_disk` naming no Profile refuses the Library
**Chose:** refusing the whole Library at start when a hand-edited `profile_for_files_found_on_disk` names no Profile (#2286).
**Over:** dropping the key at start and keeping the rest.
**Because:** this is how every Config item's reference to another reads, like a Tracker's `adapter`. A Profile that is gone would fail every adopted Title's search as a Job. Only a hand-edited file can reach start this way, and its page says why.
**Revisit if:** a Library ignored at start for this costs a scan people needed.

### A scan with no file missing adopts in chunks
**Chose:** a scan that found no file missing adopts its films and episodes 250 files to a store call, each chunk its own transaction, then commits the rest (gone files, Warnings, the unmatched list, `library_scanned`) in one more. A scan with a file missing adopts everything in its commit, as before (#2472).
**Over:** every adoption in the commit's one transaction; chunks for every scan.
**Because:** one transaction over 10,000 new episodes held the one connection for 464 s on a debug build, every page and sign-in waiting; in chunks the longest hold was 2.1 s. Each chunk commits whole files, so a scan stopped between chunks leaves the store consistent and the next scan adopts the rest. Until the commit, a Title a chunk created has no adopted Profile or follow setting; the commit, or the next scan's after a stop, gives them. With a file missing, whether a new file stands in for it decides the unmounted-disk refusal, and a refused scan must have adopted nothing.
**Revisit if:** a scan with thousands of files missing and new at once, such as a library renamed whole, holds the store too long.

### A held disc image keeps its name's HDR from source
**Chose:** a disc image, whose headers are never read, holds the HDR10 its 2160p Blu-ray name reads from source, as its Release did (#2583). Any other file whose headers were never read holds HDR not known.
**Over:** every unread file as not known, the disc image included.
**Because:** files from a 2160p Blu-ray named silent on HDR are HDR by their headers (BEHAVIORS 2.1). Read as not known, the held disc would show blank where the same name as a Release shows HDR10.
**Revisit if:** Bowerbird reads a disc image's headers.
