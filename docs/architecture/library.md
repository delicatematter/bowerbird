# Library

A scan decides what the library holds. A wrong decision here has a price: a file adopted as the wrong film keeps the right one from being fetched and is deleted by the next upgrade, and a file wrongly called gone asks a person if they want it again. Read this before you change a scan, how a file on disk is matched to a title, what happens to a missing file, or what a media path may do. How a placed file is named is in [naming.md](naming.md).

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../diagrams/library-dark.svg">
  <img src="../diagrams/library-light.svg" alt="A scan of a media path. First its folder must be there, readable and apart from other folders, or the scan is refused with one warning. Then records follow files that moved. Then every video is walked: a known file keeps its record, a new match is adopted, and a second copy or an unmatched file is only listed. A recorded file that is not on disk is marked gone, and a warning asks what to do. With none of the recorded files on disk, the scan is refused and the warning reads Media path not loaded.">
</picture>

A scan walks one media path at a time and never writes to it. It first moves records to files that were renamed or moved. Then it walks every folder and looks at each video. A new video of a title the library has becomes its media file. Any other is listed, to import or as unmatched. Last, in one transaction, it marks what is gone, raises warnings and stores its counts. Everything that could be a drive not mounted refuses the scan of that media path and leaves the others alone.

## How a scan runs

### Scans run on a timer, and create no title
**Chose:** the `library_scan` schedule scans every media path every 6 hours by default, and at a start when that came due ([schedules.md](schedules.md)). A new file of a title the library has is adopted. A film's file or a show's folder with no title is listed `not_imported`, with what its names say, its size and its seasons. Only an import (`library_adopt`) makes its title, and a want takes its files as it is matched (`take_waiting`). A removed title is never taken in again until it is asked for: its gone rows stay gone and its new files are listed `removed`.
**Over:** a filesystem watcher; scanning only on request; a scan that makes a title for everything it finds.
**Because:** people add files by hand and expect them to show up (BEHAVIORS.md 8.2). A title needs a profile and a right match, which a person confirms. Inotify does not cross NFS or SMB, and a scan of 500 folders takes under a second.
**Revisit if:** a scan of a cold spinning disk takes long enough to matter every few hours.

### `library_scan` answers as the scan starts
**Chose:** the call queues one `media_path.scan` task per media path and answers with those media paths and `started_at`. A media path whose scan already waits or runs is left out; when all do, the call is refused. The results are read afterwards: `last_scan` or `refused` in `media_path_list`, and what was found in `title_list`, `library_unmatched` and `warning_list`.
**Over:** answering with the counts and the first adopted, unmatched and gone files once the scan ends.
**Because:** a full scan can take minutes, longer than an MCP call waits. It is not a run of the `library_scan` schedule, because a call takes `media_path_id` and `confirm_gone`, which a schedule run cannot pass. How the tasks are ordered is in [tasks.md](tasks.md#bulk-work-is-tasks-of-bulk-kinds-which-run-after-the-rest).
**Revisit if:** a caller needs one scan's adopted paths rather than the titles.

### The scan for moved files does not wait for a scan task
**Chose:** scan tasks run together, each on its own media path ([tasks.md](tasks.md#up-to-four-tasks-at-once-one-on-files-and-three-searching-with-scans-beside-them)). The scan a job or a removal starts to find a moved file runs at once, also beside a scan task of the same media path.
**Over:** one lock over every scan.
**Because:** that scan runs inside a job's work, which would then wait minutes behind a full scan.
Every scan checks what is known again under the store's lock before it adopts, so a file that moves between two media paths while both are scanned is recorded once.
**Revisit if:** two scans at once are seen to adopt or mark gone the same file twice.

### The worker scans a media path as soon as config adds it
**Chose:** the worker's probe loop wakes on every library change. A media path it had not seen, or whose path changed, is probed, then its scan alone is queued. That scan searches for nothing it finds. New kinds, tags or order do neither. In shadow it is scanned without the probe, which writes a file. A start scans nothing by this route. The schedule does, and so does [the first start in active after shadow](compare.md#the-first-start-in-active-scans-before-a-job-decides).
**Over:** the Settings page calling `library_scan` after its save.
**Because:** a media path added by setup, Settings or an agent is then scanned the same way, and a page closed mid-save leaves no path unscanned.

### A running scan is a nudge and a flag in memory
**Chose:** a scan nudges `scan {media_path_id, running}` at the start and end of each media path. `media_path_list` also gives `scanning` for each one, from a count every scan of the process shares (`Scanning`).
While one runs, `media_path_list` also gives `progress`: the files found so far, and, once every folder is listed, how many of them the scan is done with. `scan_progress` carries the same numbers to open pages, at most twice a second. Of two scans of one media path, the first one's numbers are shown.
**Over:** the nudge alone; a stored flag; a total guessed from the last scan.
**Because:** a page opened mid-scan missed the start nudge. The count is a count, not a yes or no, because a scan for moved files may overlap a scan task. Stored, it would be wrong after a crash. The total is not known before the walk ends, so none is given.

### A scan with no file missing adopts in chunks
**Chose:** a scan that found no file missing adopts 250 files to a store call, each chunk its own transaction. One more transaction then writes the rest: warnings, the unmatched list and `media_path.scanned`. A scan with a file missing adopts everything in that last transaction.
**Over:** one transaction for every adoption; chunks for every scan.
**Because:** on a debug build, one transaction over 10,000 new episodes held the only connection for 464 s, with every page waiting. In chunks the longest hold was 2.1 s.
- Each chunk commits whole files, so a scan stopped between chunks leaves the store consistent, and the next scan adopts the rest.
- With a file missing, whether a new file stands in for it decides a refusal, and a refused scan must have adopted nothing.

**Revisit if:** a scan with thousands of files missing and new at once, like a library renamed whole, holds the store too long.

### A scan is one event per media path, with counts
**Chose:** one `media_path.scanned` per media path when the scan changed something (adopted, gone, given a profile, or a different unmatched list), or when it is the media path's first. It is appended in the scan's commit. Files a stopped scan's chunks adopted count as known in the next scan.
**Over:** an event per adopted file; progress events during the walk; an event for every scan.
**Because:** a first scan adopts hundreds of films, which would flood sinks. An event for every timed scan buried Activity under identical lines.
**Revisit if:** a sink needs the adopted paths.

### Each media path's last scan is stored, one row per media path
**Chose:** every scan that is not refused overwrites its media path's row in `library_last_scan`, in the scan's transaction, with its counts, its duration and the path scanned. `media_path_list` and the gauges read only that row.
**Over:** the last `media_path.scanned`; an event for every scan; a copy in memory.
**Because:** a scan that changed nothing logs no event, so the event would show an older scan. A copy in memory is a second answer that a restart forgets. The stored path keeps a media path moved elsewhere from showing the old place's scan.
**Revisit if:** pages need more than the last scan.

## Matching a file to a title

### The folder names the film
**Chose:** a film folder's name decides title and year. A folder named exactly `Title (Year)` is read as written; any other goes through the parser. The file name fills in only what the folder lacks.
**Over:** parsing the file name first, as for a download.
**Because:** Radarr takes these folder names from TMDB, so they are the cleanest names on disk. The parser treats `.` as a separator, which breaks `Mr. Smith`.
**Revisit if:** many media paths arrive that Radarr did not organize.

### An id in a folder name names the title
**Chose:** the scan reads `[tmdbid-1]`, `[imdbid-tt1]`, `[tvdbid-1]`, `{tmdb-1}`, `{imdb-tt1}` and `{tvdb-1}` in a folder's name, in any case (`folder_id`). The first one counts, and all leave the name. Only a title carrying that id is the same, never one that only shares the name. The worker matches it with one lookup. The metadata source judges if the id fits the kind; an IMDb id on a show is looked up like any other (TMDB's `find`, TheTVDB's `/search/remoteid`). An id the source does not know is a match attempt with its reason.
**Over:** reading the name only; trusting the id only when the name agrees.
**Because:** Jellyfin, Plex, Radarr and Sonarr write these forms, and an id is how two titles with one name and year are told apart.
**Revisit if:** another form turns up in real libraries.

### Titles match by name and exact year, offline
**Chose:** a scan reuses a film title that has an id the file carries. Without one, it reuses the title with the same year and the same name, ignoring case and punctuation. Otherwise the file is listed `not_imported`.
**Over:** asking a metadata source during the scan.
**Because:** a large library at TMDB's rate limit would make one scan take minutes. The worker matches adopted titles afterwards, a few at a time ([matching.md](matching.md)).
**Revisit if:** years off by one (cinema against digital release) leave duplicate titles, or a want added without a year is downloaded again over the adopted file. A want without a year is never reused.

### No year, no match
**Chose:** a film with no year in its names, inside its container or in an `.nfo` beside it is listed `no_year` and not adopted.
**Over:** adopting it by name alone.
**Because:** remakes share names, and a wrong adoption marks a part `available` that is not, so it is never fetched.
**Revisit if:** the scan can ask a metadata source to pick the year.

### What the name cannot place is looked at inside
**Chose:** for a new film whose names give no title or year, the scan reads the container's headers: Matroska segment title and tags, MP4 `©nam` and `©day`, and `IMDB` and `TMDB` tags. Then it reads `<stem>.nfo` or `movie.nfo`.
- A written title and year win as a pair. A written year counts only beside a written title or id.
- A written title with no space is a release name and goes through the parser. One with spaces is read as written.
- Every new film's ids are read, so a film under a translated name joins the title that has them.
- Known files are not read again for these.

**Over:** listing it as unmatched; asking TMDB by the file's name; reading every file each scan; parsing every written title.
**Because:** people name files by hand (`stirb.langsam.mkv`) that a tagger or Kodi labeled. Headers and a small text file cost milliseconds; a metadata search per file costs the rate limit. The parser cuts `Death Race 2000` at its "year" and drops the dot of `Mr. Smith`. A phone stamps `©day` on every home video, so a year alone would adopt those as films. Episodes are not looked at, because their folder already names the show.
**Revisit if:** files with neither tags nor `.nfo` stay a large share of `no_year`.

### The folder decides film or show
**Chose:** a folder is a show's when it holds a season folder (`Season 01`, `Specials`) or a video named `S01E02`, `1x02` or by air date. So is one with neither, when videos in its folders are named so and the folder reads `Title (Year)` or gives the show they name.
- Every folder in it is read to the last one, but for extras, samples and trailers. Outside a season folder only the file's own name counts, and a bare number does not: each folder may count from 1 again.
- A folder in it whose episodes all name another show reads `titles_below`.
- The folder names the show. The season folder fills in a season the file name lacks.
- A folder without a year takes the year that every episode giving one agrees on, which tells two shows of one name apart.
- The show's numbering is guessed from the names and added to the title an import creates: tag `daily` for air dates, `anime` for bare numbers.

**Over:** a kind per media path; asking TMDB.
**Because:** a media path may hold films and shows alike, and Sonarr's and Radarr's layouts differ in exactly this. A wrong numbering tag costs little: a person removes it, and a match keeps it.
**Revisit if:** films ship with `S01E01`-like names, or show folders without season folders hold films' extras.

### Episodes adopt before any match, seasonless when the name lacks a season
**Chose:** a scanned episode becomes a part by season and number when its name has them. An air date or an anime's absolute number makes a part without a season, holding the air date, or the absolute number in `number`. The match then gives that part the metadata's season and number (same air date, or `AbsoluteNumbers`) instead of adding another. A later scan finds a show's title through the files already adopted from its folder, since the match renames it.
**Over:** guessing season 1; leaving such files unadopted until a match.
**Because:** the file is on disk now and must not be fetched again, and only the metadata knows where a daily episode or absolute number sits. Keeping the part's id keeps its media file. `number` holds the file's absolute number only while `season` is NULL; `part.absolute` is the source's, set at the match.
**Revisit if:** a part without a season outlives its match and confuses searches or upgrades.

### A folder of title folders reads Titles below
**Chose:** a folder with no video, whose own folders hold a video, a disc or a season and are not one show's, reads `titles_below` instead of `no_video`. Its videos are counted to the last folder (`last_scan.files`), so the media path never reads empty. Nothing in it is taken in.
**Over:** walking it as a nested media path; refusing a media path whose children are such folders.
**Because:** a media path set one level too high is a setup mistake, and walking it would adopt every title under a path nobody meant. The extra read happens only for folders already without a video, and reads each folder once. A film folder that lost its film but kept extras in a subfolder reads Titles below too; either way nothing there is taken in.
**Revisit if:** people need nested media paths ([which overlaps are refused](file-safety.md#which-overlaps-are-refused)).

### A media path that takes only shows holds no film
**Chose:** in a media path that takes only shows, every video outside a show folder is `no_show_folder`, even one whose name, tags or `.nfo` name a film.
**Over:** adopting the film and warning that it sits in the wrong media path.
**Because:** the rules say this path never takes films, so the file was put there by mistake. Unmatched, it shows on the Import tab for a person to move.
**Revisit if:** people keep films in a shows path on purpose and want them counted as held.

### A film in numbered pieces is one film with several files, only when certain
**Chose:** a new set is one part with a media file per piece (`piece` 1 to n) only when it is certain. A set is the videos of a film folder, the largest included, named alike but for one `cd`, `disc`, `dvd`, `part` or `pt` number, running 1 to n with none missing.

| Word | Certain when |
|---|---|
| `cd`, `disc`, `dvd` | no two pieces run 60 minutes or more |
| `part`, `pt` | every piece's container was read, and each runs under 45 minutes |

Otherwise the largest is the film and the rest are `extra_video`. A set with a recorded file stays as it is recorded, and its lengths are not read again. Decide weighs a join's summed size, and an upgrade retires every piece.
**Over:** joining any such set; checking a recorded set at each scan; using the film's running time, which comes with the match, after adoption.
**Because:** `Part 1` and `Part 2` are as often two films of one story as one film cut in two, and an upgrade of a wrong join deletes a film (BEHAVIORS.md 8.9). A wrong refusal only lists a piece as an extra. Films with other years or titles differ outside the number, so they never form a set. A length that cannot be read proves nothing, so one failed read on a network disk would take a recorded film apart. Place runs the same rule on a download's videos ([placement.md](placement.md#a-download-in-numbered-pieces-places-every-piece-or-none)).
**Revisit if:** a `part` set should join once the match's running time says it adds up; split films of 45 to 60 minutes a piece show up unjoined; or sets show up loose at a media path's top level, which the walk does not join.

### An import gives its title a want
**Chose:** `library_adopt` takes a `profile_id` and gives the title a want under it, in the transaction that records the files. A film's covers the film. A show's covers the `seasons` and `new_episodes` a person chose on its row. By default that is each whole season with a file on disk, the specials like any other, and future (`want::imported_scope`). A title that has a want already keeps it as it is. A want done at once is marked done without `title.completed`, and nothing is searched.
**Over:** a library setting with one profile for everything found on disk; a want for only the episodes on disk.
**Because:** a title with no profile takes no upgrade and no missing episode, which surprises a person who imported it. Seasons are what a want's scope counts in.
**Revisit if:** people import shows they keep a few episodes of on purpose.

### One warning says what is not imported
**Chose:** `not_imported` is one warning for the whole library, with every path. A new path raises it again after a Dismiss. A path that leaves changes it in place.
**Over:** one per path; one per media path.
**Because:** a disk full of films would raise thousands, and one screen settles them all.

## Reading a file's headers

### A file's resolution is its picture's, else its name's
**Chose:** every new file is opened, and its length and picture size are stored on its media file (`Header`). Its resolution is its picture's (`Picture::resolution`, the rule `verify` uses). Only a file that cannot be read goes by its name.
**Over:** the name first; opening only files whose name gives no resolution; a second parser that reads fewer bytes.
**Because:** many hand-named files say no resolution, and a name can be wrong. `HeaderReader` already seeks past the video data, and a second parser would be a second answer. A Source in a container is an encoder's guess at most, so the source stays the name's.
**Revisit if:** a first scan of a large media path on a network share takes minutes in the header reads.

### Headers are read once per file, reader and change
**Chose:** a scan reads a held file's headers only when one of these is true:
- they were never read;
- the file's modified time changed (a new size makes it a new file);
- another header reader read them (`headers_read`);
- the last read failed, which is tried once at every later scan.

It reads every such file, with no pace and no cap, and records each read as it is made.
**Over:** reading each file once and never again; a cap of 500 a scan; a read after every update; a version number kept by hand, which a fix can forget; a pace of 100 reads a second; a limit on retries.
**Because:** a file that did not change has nothing new to say to the same reader, and a changed reader is how a fix reaches files already held. A Matroska or MP4 read is one open and 0.5 to 13 KB. `version` holds `READER`, a hash `build.rs` makes of the source that reads and records headers. So a changed comment there costs one more read of each file, and a fix elsewhere, as in `Hdr`, reaches held files only once that source changes too.
**Revisit if:** the reads after an update are seen to stall playback on a spinning disk.

### A held file's HDR: headers over the name
**Chose:** the HDR a file's headers state replaces the name's. HDR10+ in the name stays on a PQ picture, since only frames carry it. A file Bowerbird placed keeps its release's HDR, already checked at `place`, and its name carries it.
**Because:** a name can be wrong, and headers are what a player reads.

### A held disc image keeps its name's HDR from source
**Chose:** a disc image's headers are never read, so it holds the HDR10 that a 2160p Blu-ray name reads from its source, as its release did. Any other file whose headers were never read holds HDR not known.
**Over:** every unread file as not known.
**Because:** a 2160p Blu-ray whose name is silent on HDR is HDR by its headers (BEHAVIORS.md 2.1). Read as not known, the held disc would show blank where a release of the same name shows HDR10.
**Revisit if:** Bowerbird reads a disc image's headers.

### A file the scan could not read says why, in `unchecked`
**Chose:** the cause is stored in the media file's `unchecked`, and a read that works clears it.

| Cause | Stored as | When | Warning | Effect |
|---|---|---|---|---|
| does not parse | `unreadable` | second failure in a row | `file_incomplete` | holds nothing |
| does not open | `cannot_open` | second failure in a row | `file_incomplete` | still holds its part |
| 0 bytes | `empty` | at once | `file_incomplete` | holds nothing |
| shorter than its container says | `cut_short` ([process.md](process.md#a-file-shorter-than-its-container-says-is-cut-short)) | at once | `file_incomplete` | holds nothing |
| a film under half its listed time | not stored | at once | `file_incomplete` | holds nothing |
| a film half again its listed time | not stored | at once | `file_longer` | still holds its part |

A part whose file holds nothing goes `missing` when a want covers it.

A `container` file, one in a format Bowerbird does not read, is opened once Bowerbird has learned its extension.
**Over:** checking a file's first bytes to tell random bytes from a container the parser trips on; leaving such a file unmarked, which read as healthy.
**Because:** nothing acts differently on random bytes, and a byte check is one more way to misjudge a file (a CMAF segment opens with `styp`, not `ftyp`). Waiting for a second failure keeps a passing fault quiet. A file that will not open is most often a permission or mount change over the whole library, so replacing every such file would download the library again.
**Revisit if:** a person needs to tell the two kinds of unreadable apart to fix a file.

## Second copies, moved and replaced files

### A part that holds a file takes no second one from a scan or an import
**Chose:** a new video for a film or episode that still holds a file is listed `extra_video`, not recorded. Its row stores the parts that hold it, and `library_unmatched` reads both files' headers when listed, so a person can keep one (`file.keep`).
- Held means a live row, in any media path, that this scan did not find missing. So a copy kept in another root, like a 4K library beside an HD one, is listed too.
- A multi-episode file is recorded only for its episodes that hold nothing. An episode whose own file went takes its multi-episode file, unless Radarr or Sonarr said the file is not that episode's.
- `library_adopt` judges a file a person names by hand the same way, so a name that gives no year or episode is no way around it.
- A gone file that comes back stays gone for a part that took another file, and is listed.
- A hard link of a held file, by device and inode, is that file and is not listed. A scan stats only the files not held yet and the held ones of their sizes.
- A show folder named as a release tells which show it copies only when every episode of the file is held. Otherwise its episodes wait under the folder's name: a release's name is no proof of the show.
- A file at a path where an upgrade retired the part's file is still recorded: it is the old file put back.

**Over:** recording it as a second copy; telling a copy from another film by its name or running time.
**Because:** a sequel or another cut put in the film's folder looks like a better copy (BEHAVIORS.md 8.9). Recorded, it becomes the part's own file once the first one goes, and the next upgrade deletes it. A name or running time only guesses which it is. Listed, a real copy costs a person one pick.
**Revisit if:** people drop better copies beside held files often enough that picking each is a chore.

### A moved file's record follows it
**Chose:** before any walk, a recorded file that is not at its path (`NotFound` only) follows an unrecorded video, at any depth outside a recycle bin. Its own media path is tried first, then the others, for a file nothing there fit.
- **Fits:** same byte size, and the same running seconds, width and height wherever both have one. With no header on one side, the new name must give the record's title and parts, a film's year included.
- **Several fit:** the name decides. If it cannot, none follows, and the file is gone plus new.
- **What moves:** `media_path_id` and `path` only. The id, part, quality, revision, judged size and header stay.
- **Gone rows:** a gone row may follow too, unless its title was removed or its part holds another live file. Following brings it back and closes its `file_gone`.
- **Media paths left out:** an absent or overlapping one takes no part, and an empty one only under `confirm_gone`. Until then, a moved file is listed as `extra_video` where it is now, since its title still holds the record.

**Over:** a content hash, which reads whole files; adopting again at the new path; a grace period before a missing file is gone.
**Because:** people run scripts that rename and move files. Adopting again lost the download's quality words and judged size, and a film moved into a subfolder read as deleted. Listing is a stat, and only files of the same size are opened. Gone rows can follow, so an adapter that runs after the scan is caught without a grace period. An unmounted disk with copies elsewhere looks the same as an emptied one, and looking for its files in every other media path would make each scan walk them all.
**Revisit if:** two different files of one size and one header turn up often.

### A job that finds a file missing runs a whole scan first
**Chose:** before a placement, and before a removal or season deletion that deletes, a live file of the title not at its path starts one scan of its media path, or of every media path when the missing files span several. The work waits for it and reads the records again. A file still not found is treated as gone: a placement does not join a folder no longer on disk, and a removal names the file in `files_not_found`. `file_gone` warnings close for a removed title, and for parts a placement gives a file again. A removal's plan does not scan.
**Over:** pairing only the title's own missing files, outside a scan.
**Because:** the scan already settles moved and gone files under its refusals; a second path would need its own. The cost is one walk, only when a file is missing. A plan changes nothing, and a scan writes.
**Revisit if:** walking a large media path makes placements slow where scripts move files often.

### A folder added again under a new id takes over the old id's rows
**Chose:** at each scan's start, take a media path no longer configured whose path in `library_last_scan` is now a configured media path's. The new one gets all its media file and ignore rows, and every title's pick of it, under the store's lock. A row the new id already has at that path stays behind. The old unmatched rows are dropped, since the new id's scan lists them again.
**Over:** following each file by path and size; moving the rows when config saves.
**Because:** the old id is gone from config, so following never looks at its records, and its films would read as second videos of their own titles. The last scan's path says the folder is the same, so nothing per file is guessed. Config's save hooks only check and hold no store.
**Revisit if:** a media path is removed before any scan of it, or added again at another mount point of the same disk.

### A file of another size at a recorded path is a new file
**Chose:** a walked video whose size differs from its path's record is read like a new file. It gets a new id, the same parts, its name's quality, its own header, and no judged size. The old rows go in `media_path.scanned`'s `replaced`. The size is checked again under the store's lock; a file that changed since the walk waits for the next scan.
**Over:** comparing modified time; a second row beside the old one.
**Because:** Sonarr or Radarr can replace a file under the same name, and a shadow choice waiting for a new file then waited forever. The walk already stats each file. A tag edit changes the modified time and keeps the video. The table keeps one row per path and part, so the old record lives on only in the event. It cannot catch a replacement of exactly the same size.
**Revisit if:** replacements of the same size turn up, or a page needs a file's history at one path.

### A path only replaced rows hold is not known
**Chose:** an upgrade's replaced row keeps its path but does not make the path known. A file found there is new: followed by a moved record, listed as Duplicate file while its part holds another, else adopted under a new id. So an old file the disk did not delete is listed too. A replaced row of another part stays; one of the same part is deleted, because the table holds one row per path and part. A path that was known when the scan started and was replaced during it is left out.
**Over:** bringing back the replaced row under its old id; a table with two rows per path and part, which needs a migration.
**Because:** Sonarr, Radarr or a person can put a file back where an upgrade deleted one. If it counted as known, no scan would list or adopt it. A new id keeps job ids such as `shadowed_over` from taking the new file for the old one. With another size little is lost: the upgrading job's `replaced_files` and `title.placed` keep the file as it was.
**Revisit if:** something besides `job::replaced_after` reads replaced rows as history.

### A file as large as an earlier one of its part is that file
**Chose:** a file recorded with the size of a gone or replaced file of its part keeps what that row knew: its release, quality and arrival date. Path and media path do not count. A live file of that size does not count either: the new one is then a second copy.
**Over:** the same path only, which misses an old file that Move to left on another disk.
**Because:** Keep this can put back a file that an upgrade replaced or that Move to copied. Two files of one film or episode with the same number of bytes are the same file.
**Revisit if:** two different files of one part have the same size.

### A job holds the file that names its release
**Chose:** `job::placed_by` finds the job of a held file: the newest that placed the release the file names. `job_list` reads a job as held while a part holds its file.
**Over:** the newest job of the part is the holder; a job id on each media file.
**Because:** a person can keep the older of two files, or put one back. The release was already stored, so files placed before read right too.
**Revisit if:** a job places files of two releases.

### A replaced row that is gone was of a part its job placed
**Chose:** `job::replaced_after` counts an id in a later job's `replaced` that has no row left as a replaced file of each part that job placed. An earlier job's file then reads Replaced, not Gone, after another file is recorded at its old path.
**Over:** a part on each `replaced_files` entry; keeping the replaced row.
**Because:** only the row's part is lost, and the job's own parts hold it. No stored shape changes, and old jobs read right too. The cost is rare: when a later job placed several parts but replaced the file of only some, an earlier job of another of them can read Replaced instead of Gone.
**Revisit if:** something besides `make_room` hard-deletes `media_file` rows a job replaced.

### A file being placed is left to its placement
**Chose:** a job writes each destination to table `in_flight` before it places anything there. The transaction that records the job's next transition forgets them all. A scan's commit, under the store's lock, leaves out every path in flight, and following never moves a record onto one.
**Over:** one lock per media path; writing the media file row before the rename; a hold in memory.
**Because:** a scan adopted a file renamed into place but not yet recorded, as a new file or as another title's. A lock would hold placements through a whole walk, and scans through a whole copy. A row before the rename records a file that may never arrive. A hold in memory ends with the process, so a scan after a restart would adopt the file a crash left unrecorded. A job that ends without placing lets the next scan have the file. A move's task does the same and forgets its path when it ends, done or not.
**Revisit if:** two Bowerbird processes share one library.

## Gone files

### A scan decides what is gone under the store's lock
**Chose:** the walk's missing files are checked again in the store call that commits the scan. Only a path a live row still holds, and that is still `NotFound`, is gone. A placement deletes the file it replaced after its commit, in the same store call.
**Over:** skipping parts held by a running job; a per-title lock between scans and placements; deleting after the store's lock is let go.
**Because:** under the one connection's lock, a replaced file is no longer live and is off disk, unless the guard kept it. A delete after the lock let a scan adopt the replaced file, then raise a false `file_gone` for a file Bowerbird deleted itself. This covers every writer and keeps the library crate off the engine's tables. The lock is held only for a few stats.
**Revisit if:** something deletes a live file before committing its replacement, or a delete on a slow mount holds the lock too long.

### A file gone from disk is a warning, not a download
**Chose:** a recorded file that is `NotFound`, and that follows no other video, gets `gone_at`. A part left with no live file goes `skipped`, and its title raises one `file_gone` warning. Its answers:
- `want`: the parts join the title's want, or become its first, and go `missing`.
- `remove`: `title_delete`, unless other files of it are on disk.

The file coming back, or another taking its place, closes the warning.
**Over:** `missing` again, so the worker fetches it; deleting the rows.
**Because:** people delete files on purpose (BEHAVIORS.md 8.4). `skipped` fetches nothing, and `want` turns it back into `missing`. Keeping the row keeps the part's history and lets a returning file bring it back.
**Revisit if:** people want a part kept `available` while its warning is open.

### A want whose file is gone reads Missing
**Chose:** a `skipped` part in its want's scope that an open `file_gone` names counts as missing. This is computed where the want's state is (`want::activity`), so a done want reopens until the warning is answered or the file comes back. Until then the title's held files are not upgraded either (`want::available`).
**Over:** storing the part as `missing`, which a search would fetch; the want staying Done.
**Because:** Done with nothing held is false, and nothing may download until a person answers (BEHAVIORS.md 8.4). Without the hold on upgrades, reopening would start upgrade searches for a done show's other episodes. Dismissing the warning hides it but does not answer it, so the hold stays. A person's own search or profile change (`search_now`) still upgrades.
**Revisit if:** a person wants a show's other episodes upgraded while one file's warning waits.

### A removed title asked for again adopts its kept files at once
**Chose:** asking for a removed title again, by `title_create` or a match onto it, makes its gone rows live again in the same transaction (`want::bring_back`, `media_file::adopt_kept`). The guard must find, at each path, a regular file of the recorded size that no other title's live row holds. Its part goes `available` and the path leaves the unmatched list.
**Over:** the placer taking a gone row's path as the part's own; scanning the title's folders at `title_create`.
**Because:** otherwise the kept files read `removed` until the next scan, and the guard refuses a new release under the same name. Recognizing them only at `place` would download what is already held.
**Revisit if:** files a removal kept are often changed on disk before the title is asked for again.

## Refused scans

### The unmounted-disk guard refuses one media path, not the scan
**Chose:** a scan refuses a media path that is not loaded ([file-safety.md](file-safety.md#one-rule-read-from-the-disk-says-a-media-path-is-loaded-for-the-scan-the-guard-and-starting-a-download)). With `confirm_gone` set, a scan that finds none of the recorded files marks them gone instead.

A renamed file found under its new name shows the disk is there. So does a new file recorded for the same part, and the same piece, in the same media path, whether this scan or an import recorded it. The check runs after adopting, and a refusal rolls the adoption back. Records that followed moved files stay moved. The other media paths are scanned. The operation fails only when every media path refuses.
**Over:** failing the whole scan at the first refusal; refusing when more than a share of the files is missing.
**Because:** media paths sit on separate disks, so one lost mount must not stop the others. Deleting much of a library is a choice a person may make, and a file still there proves the disk is. Sonarr and Radarr upgrade by deleting the old file and importing one under a new name.
**Revisit if:** a union filesystem with many branches loses one branch unnoticed.

### Only a scan looks again at a media path that is not loaded
**Chose:** the refusal and its warning are the one record that a media path is not loaded. Nothing looks at it again but a scan: one queued at each start (`Engine::scan_not_loaded`), the `library_scan` schedule's, or one a person asks for. A scan that succeeds closes the warning, and the jobs waiting at `place` run. Each title passed over is flagged `search_again` and left to the schedule of that name, which starts no sooner than an hour after a launch, once that scan has looked.
**Over:** a timer that looks again every few minutes; a search at the moment the disk is back.
**Because:** a disk that failed to mount seldom comes back without a restart. The scans run anyway, so a timer and a second way to search are code for a rare case.
**Revisit if:** disks often come back while Bowerbird runs, and waiting for the next scan costs a person something.

### A file missing under a refusal is marked not found, and only counts read the mark
**Chose:** a scan refused `missing` or `none_found` sets `not_found` on every live file; `unreadable` sets none. Any scan that is not refused clears every mark, and a file that follows elsewhere loses its own. `title_list` and `title_read` count a title's marked files, and `media_path_list`'s `held` and the library's bytes leave them out. No part state, want state, warning or search reads the mark.
**Over:** a stat of every live file whenever a title is served.
**Because:** the library list is polled, and a hung network mount would hang the page. The scan already stats the files.
**Revisit if:** something other than a scan finds files missing.

### A refused scan is a warning about the media path, kept until a scan succeeds
**Chose:** a refusal raises one `scan_refused` warning naming the media path, with no answer. It is titled Media path not loaded, or Scan refused for an overlap or a failed scan. A scan that succeeds closes it, and a new cause replaces it. The latest refusal (`ScanRefusal`) and its path are kept in `library_scan_refusal` while the warning is open, and `media_path_list` gives it beside the last good `last_scan`. The refusal is written under the store's lock, so a scan that succeeds meanwhile cannot be overtaken by it.
**Over:** a warning per refused scan; an answer that closes it; a table of every refusal; the refusal in memory; its counts on the warning itself.
**Because:** a timed scan refuses an unmounted media path at every interval, unseen until someone opens its library tab. An answered warning would come back at the next interval. After a restart the page still shows the refusal. Widening the warning for one kind would change a type every page reads.

## Unmatched files

### What a scan could not match is a table
**Chose:** each scan replaces its media path's rows in `library_unmatched`, in the transaction that appends `media_path.scanned`. The event keeps only the count.
**Over:** the paths and reasons in the event; the list in memory.
**Because:** the list outlives a restart. In the event, the log would keep forever a list the next scan replaces.
**Revisit if:** a sink needs the skipped paths.

### A person settles an unmatched file by picking, not by renaming
**Chose:** `library_adopt` records one video, or a show folder's episodes, as the picked title's files. The title is found by the pick's ids, else by name and year, else created. `library_ignore` keeps a path and everything under it out of every scan. The row of an ignored path is still stored, and readers hide it through `unmatched::NOT_IGNORED`, so taking the ignore back lists it at once. An ignored film or episode keeps the reason a scan last gave it, else reads `unscanned`. Metadata comes after: the worker matches the title in its turn, and the page calls `title_refresh` at once so the person sees the result.
**Over:** asking people to rename files; fetching metadata inside `library_adopt`.
**Because:** Bowerbird never renames what exists (BEHAVIORS.md 8.11). `bowerbird-metadata` depends on the library crate, so the library crate cannot reach the source.
**Revisit if:** the page's `title_refresh` call stops being worth its request, now that the worker matches within minutes.

### library_unmatched counts each filter within the other
**Chose:** counts by reason are within `media_path_id`; counts by media path are within `reasons`; `waiting` is within `media_path_id`; `ignored` ignores the filters. With no `reasons`, only reasons that wait on a person are listed (`Unmatchable::waits`: all but `removed`).
**Over:** counts across every row whatever the filters.
**Because:** each option's count is then what choosing it lists. A removed title's files were kept on purpose, so an agent gets them only when it asks for that reason. The Import tab asks for every reason, so its number, from one `limit: 1` read, is its list's rows.
**Revisit if:** a filter needs counts within `under`.

## Media paths

### One library item holds the media paths
**Chose:** one config item, in `config/library.yaml`, holds the ordered list of media paths, each with its id, the kinds it takes and its tags. An item under another id is refused, and so is deleting this one, which would drop every media path past the rule that keeps one.
**Over:** a config kind per media path, with the order elsewhere.
**Because:** the order and unique ids are checks across media paths. Inside one item they are plain validation, and one file reads as the whole library.
**Revisit if:** media paths need settings of their own that make the one file hard to read.

### Media file paths are relative to their media path
**Chose:** `media_file.path` is relative to its media path, with `media_path_id` beside it.
**Over:** absolute paths.
**Because:** mounting a media path elsewhere is then a config change, not a rewrite of every row.
**Revisit if:** a media file must live outside any media path.

### A media path's missing folder is never created
**Chose:** a media path whose folder is missing is not loaded, and the scan refuses it, also when no media file was ever recorded there.
**Over:** creating it while nothing was ever recorded there.
**Because:** a missing folder can be a disk that is not mounted. Created under the mount point, it takes the next film placed or moved there, and the move then deletes the original. The dialog that adds a media path takes only a folder that is there.
**Revisit if:** media paths are added where nobody can create a folder.

### Free space is read when asked, and never totaled
**Chose:** `media_path_list` and `/metrics` read each media path's free and total bytes through one `statvfs` read (`gauges::spaces`) on every call, waiting 2 s at most. A path whose earlier read still hangs is skipped (`Statting`, one per process, which the room check shares). Nothing is stored. `held` totals titles, files and bytes, never free space.
**Over:** storing the last reading; a total of free space.
**Because:** a stored reading is stale the moment a download lands, and a hung mount must not hang the page. Two media paths on one filesystem or one ZFS pool report the same free bytes, and datasets have different filesystem ids, so a sum would count the room twice.
**Revisit if:** people want one free figure for the library; it needs the pool, not the path.
