# Library

A scan decides what the Library holds. A wrong decision here has a price: a file adopted as the wrong film is never fetched, a file called gone is fetched again, and a second file recorded beside a held one can be deleted by the next upgrade. Read this before you change a scan, how a file on disk is matched to a Title, what happens to a missing file, or what a Media path may do. How a placed file is named is in [naming.md](naming.md).

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../diagrams/library-dark.svg">
  <img src="../diagrams/library-light.svg" alt="A scan of a Media path. First its folder must be there, readable and apart from other folders, or the scan is refused with one Warning. Then records follow files that moved. Then every video is walked: a known file keeps its record, a new match is adopted, and a second copy or an unmatched file is only listed. A recorded file that is not on disk is marked gone, and a Warning asks what to do. With none of the recorded files on disk, the scan is refused and the Warning reads Media path not loaded.">
</picture>

A scan walks one Media path at a time and never writes to it. It first moves records to files that were renamed or moved. Then it walks every folder and looks at each video. A new video of a Title the Library has becomes its media file. Any other is listed, to import or as unmatched. Last, in one transaction, it marks what is gone, raises Warnings and stores its counts. Everything that could be a drive not mounted refuses the scan of that Media path and leaves the others alone.

## How a scan runs

### Scans run on a timer, and create no Title
**Chose:** the `library_scan` Schedule scans every Media path every 6 hours by default, and at a start when that came due ([schedules.md](schedules.md)). A new file of a Title the Library has is adopted. A film's file or a show's folder with no Title is listed `not_imported`, with what its names say, its size and its seasons. Only an import (`library_adopt`) makes its Title. A removed Title is never taken in again until it is asked for: its gone rows stay gone and its new files are listed `removed`.
**Over:** a filesystem watcher; scanning only on request; a scan that makes a Title for everything it finds.
**Because:** people add files by hand and expect them to show up (BEHAVIORS.md 8.2). A Title needs a Profile and a right match, which a person confirms. Inotify does not cross NFS or SMB, and a scan of 500 folders takes under a second.
**Revisit if:** a scan of a cold spinning disk takes long enough to matter every few hours.

### `library_scan` answers as the scan starts
**Chose:** the call queues one `media_path.scan` Task per Media path and answers with those Media paths and `started_at`. A Media path whose scan already waits or runs is left out; when all do, the call is refused. The results are read afterwards: `last_scan` or `refused` in `media_path_list`, and what was found in `title_list`, `library_unmatched` and `warning_list`.
**Over:** answering with the counts and the first adopted, unmatched and gone files once the scan ends.
**Because:** a full scan can take minutes, longer than an MCP call waits. It is not a run of the `library_scan` Schedule, because a call takes `media_path_id` and `confirm_gone`, which a Schedule run cannot pass. How the Tasks are ordered is in [tasks.md](tasks.md#bulk-work-is-tasks-of-bulk-kinds-which-run-after-the-rest).
**Revisit if:** a caller needs one scan's adopted paths rather than the Titles.

### The scan for moved files does not wait for a scan Task
**Chose:** scan Tasks run together, each on its own Media path ([tasks.md](tasks.md#up-to-four-tasks-at-once-one-on-files-and-three-searching-with-scans-beside-them)). The scan a Job or a removal starts to find a moved file runs at once, also beside a scan Task of the same Media path.
**Over:** one lock over every scan.
**Because:** that scan runs inside a Job's work, which would then wait minutes behind a full scan.
Every scan checks what is known again under the store's lock before it adopts, so a file that moves between two Media paths while both are scanned is recorded once.
**Revisit if:** two scans at once are seen to adopt or mark gone the same file twice.

### The worker scans a Media path as soon as Config adds it
**Chose:** the worker's probe loop wakes on every Library change. A Media path it had not seen, or whose path changed, is probed, then its scan alone is queued. That scan searches for nothing it finds. New Kinds, Tags or order do neither. In Shadow it is scanned without the probe, which writes a file. A start scans nothing by this route; the Schedule does.
**Over:** the Settings page calling `library_scan` after its save.
**Because:** a Media path added by setup, Settings or an agent is then scanned the same way, and a page closed mid-save leaves no path unscanned.

### A running scan is a Nudge and a flag in memory
**Chose:** a scan nudges `scan {media_path_id, running}` at the start and end of each Media path. `media_path_list` also gives `scanning` for each one, from a count every scan of the process shares (`Scanning`).
While one runs, `media_path_list` also gives `progress`: the files found so far, and, once every folder is listed, how many of them the scan is done with. `scan_progress` carries the same numbers to open pages, at most twice a second. Of two scans of one Media path, the first one's numbers are shown.
**Over:** the Nudge alone; a stored flag; a total guessed from the last scan.
**Because:** a page opened mid-scan missed the start Nudge. The count is a count, not a yes or no, because a scan for moved files may overlap a scan Task. Stored, it would be wrong after a crash. The total is not known before the walk ends, so none is given.

### A scan with no file missing adopts in chunks
**Chose:** a scan that found no file missing adopts 250 files to a store call, each chunk its own transaction. One more transaction then writes the rest: Warnings, the unmatched list and `media_path.scanned`. A scan with a file missing adopts everything in that last transaction.
**Over:** one transaction for every adoption; chunks for every scan.
**Because:** on a debug build, one transaction over 10,000 new episodes held the only connection for 464 s, with every page waiting. In chunks the longest hold was 2.1 s.
- Each chunk commits whole files, so a scan stopped between chunks leaves the store consistent, and the next scan adopts the rest.
- With a file missing, whether a new file stands in for it decides a refusal, and a refused scan must have adopted nothing.

**Revisit if:** a scan with thousands of files missing and new at once, like a library renamed whole, holds the store too long.

### A scan is one Event per Media path, with counts
**Chose:** one `media_path.scanned` per Media path when the scan changed something (adopted, gone, given a Profile, or a different unmatched list), or when it is the Media path's first. It is appended in the scan's commit. There is no progress reporting. Files a stopped scan's chunks adopted count as known in the next scan.
**Over:** an Event per adopted file; progress Events during the walk; an Event for every scan.
**Because:** a first scan adopts hundreds of films, which would flood Sinks. An Event for every timed scan buried Activity under identical lines.
**Revisit if:** a Sink needs the adopted paths.

### Each Media path's last scan is stored, one row per Media path
**Chose:** every scan that is not refused overwrites its Media path's row in `library_last_scan`, in the scan's transaction, with its counts, its duration and the path scanned. `media_path_list` and the gauges read only that row.
**Over:** the last `media_path.scanned`; an Event for every scan; a copy in memory.
**Because:** a scan that changed nothing logs no Event, so the Event would show an older scan. A copy in memory is a second answer that a restart forgets. The stored path keeps a Media path moved elsewhere from showing the old place's scan.
**Revisit if:** pages need more than the last scan.

## Matching a file to a Title

### The folder names the film
**Chose:** a film folder's name decides title and year. A folder named exactly `Title (Year)` is read as written; any other goes through the Parser. The file name fills in only what the folder lacks.
**Over:** parsing the file name first, as for a Download.
**Because:** Radarr takes these folder names from TMDB, so they are the cleanest names on disk. The Parser treats `.` as a separator, which breaks `Mr. Smith`.
**Revisit if:** many Media paths arrive that Radarr did not organize.

### An id in a folder name names the Title
**Chose:** the scan reads `[tmdbid-1]`, `[imdbid-tt1]`, `[tvdbid-1]`, `{tmdb-1}`, `{imdb-tt1}` and `{tvdb-1}` in a folder's name, in any case (`folder_id`). The first one counts, and all leave the name. Only a Title carrying that id is the same, never one that only shares the name. The worker matches it with one lookup. The Metadata source judges if the id fits the Kind; an IMDb id on a show is looked up like any other (TMDB's `find`, TheTVDB's `/search/remoteid`). An id the source does not know is a match attempt with its reason.
**Over:** reading the name only; trusting the id only when the name agrees.
**Because:** Jellyfin, Plex, Radarr and Sonarr write these forms, and an id is how two Titles with one name and year are told apart.
**Revisit if:** another form turns up in real libraries.

### Titles match by name and exact year, offline
**Chose:** a scan reuses a film Title that has an id the file carries. Without one, it reuses the Title with the same year and the same name, ignoring case and punctuation. Otherwise it creates a Title.
**Over:** asking a Metadata source during the scan.
**Because:** a large library at TMDB's rate limit would make one scan take minutes. The worker matches adopted Titles afterwards, a few at a time ([matching.md](matching.md)).
**Revisit if:** years off by one (cinema against digital release) leave duplicate Titles, or a Want added without a year is downloaded again over the adopted file. A Want without a year is never reused.

### No year, no match
**Chose:** a film with no year in its names, inside its container or in an `.nfo` beside it is listed `no_year` and not adopted.
**Over:** adopting it by name alone.
**Because:** remakes share names, and a wrong adoption marks a Part `available` that is not, so it is never fetched.
**Revisit if:** the scan can ask a Metadata source to pick the year.

### What the name cannot place is looked at inside
**Chose:** for a new film whose names give no title or year, the scan reads the container's headers: Matroska segment title and tags, MP4 `©nam` and `©day`, and `IMDB` and `TMDB` tags. Then it reads `<stem>.nfo` or `movie.nfo`.
- A written title and year win as a pair. A written year counts only beside a written title or id.
- A written title with no space is a release name and goes through the Parser. One with spaces is read as written.
- Every new film's ids are read, so a film under a translated name joins the Title that has them.
- Known files are not read again for these.

**Over:** listing it as unmatched; asking TMDB by the file's name; reading every file each scan; parsing every written title.
**Because:** people name files by hand (`stirb.langsam.mkv`) that a tagger or Kodi labeled. Headers and a small text file cost milliseconds; a metadata search per file costs the rate limit. The Parser cuts `Death Race 2000` at its "year" and drops the dot of `Mr. Smith`. A phone stamps `©day` on every home video, so a year alone would adopt those as films. Episodes are not looked at, because their folder already names the show.
**Revisit if:** files with neither tags nor `.nfo` stay a large share of `no_year`.

### The folder decides film or show
**Chose:** a folder is a show's when it holds a season folder (`Season 01`, `Specials`) or a video named `S01E02`, `1x02` or by air date.
- The folder names the show. The season folder fills in a season the file name lacks.
- A folder without a year takes the year that every episode giving one agrees on, which tells two shows of one name apart.
- The show's numbering is guessed from the names and added to a Title the scan creates: Tag `daily` for air dates, `anime` for bare numbers.

**Over:** a Kind per Media path; asking TMDB.
**Because:** a Media path may hold films and shows alike, and Sonarr's and Radarr's layouts differ in exactly this. A wrong numbering Tag costs little: a person removes it, and a match keeps it.
**Revisit if:** films ship with `S01E01`-like names, or show folders without season folders hold films' extras.

### Episodes adopt before any match, seasonless when the name lacks a season
**Chose:** a scanned episode becomes a Part by season and number when its name has them. An air date or an anime's Absolute number makes a Part without a season, holding the air date, or the Absolute number in `number`. The match then gives that Part the metadata's season and number (same air date, or `AbsoluteNumbers`) instead of adding another. A later scan finds a show's Title through the files already adopted from its folder, since the match renames it.
**Over:** guessing season 1; leaving such files unadopted until a match.
**Because:** the file is on disk now and must not be fetched again, and only the metadata knows where a daily episode or Absolute number sits. Keeping the Part's id keeps its media file. `number` holds the file's Absolute number only while `season` is NULL; `part.absolute` is the source's, set at the match.
**Revisit if:** a Part without a season outlives its match and confuses searches or upgrades.

### A folder of Title folders reads Titles below
**Chose:** a folder with no video, whose own folders hold a video, a disc or a season, reads `titles_below` instead of `no_video`. Its videos are counted to the last folder (`last_scan.files`), so the Media path never reads empty. Nothing in it is taken in.
**Over:** walking it as a nested Media path; refusing a Media path whose children are such folders.
**Because:** a Media path set one level too high is a setup mistake, and walking it would adopt every Title under a path nobody meant. The extra read happens only for folders already without a video, and reads each folder once. A film folder that lost its film but kept extras in a subfolder reads Titles below too; either way nothing there is taken in.
**Revisit if:** people need nested Media paths ([which overlaps are refused](file-safety.md#which-overlaps-are-refused)).

### A Media path that takes only shows holds no film
**Chose:** in a Media path that takes only shows, every video outside a show folder is `no_show_folder`, even one whose name, tags or `.nfo` name a film.
**Over:** adopting the film and warning that it sits in the wrong Media path.
**Because:** the rules say this path never takes films, so the file was put there by mistake. Unmatched, it shows on the Import tab for a person to move.
**Revisit if:** people keep films in a shows path on purpose and want them counted as held.

### A film in numbered pieces is one film with several files, only when certain
**Chose:** a set is one Part with a media file per piece (`piece` 1 to n) only when it is certain. A set is the videos of a film folder, the largest included, named alike but for one `cd`, `disc`, `dvd`, `part` or `pt` number, running 1 to n with none missing.

| Word | Certain when |
|---|---|
| `cd`, `disc`, `dvd` | no two pieces run 60 minutes or more |
| `part`, `pt` | every piece's container was read, and each runs under 45 minutes |

Otherwise the largest is the film and the rest are `extra_video`. Each scan splits a Part joined from a set that is no longer certain, keeping the largest. Decide weighs a join's summed size, and an upgrade retires every piece.
**Over:** joining any such set; using the film's running time, which comes with the match, after adoption.
**Because:** `Part 1` and `Part 2` are as often two films of one story as one film cut in two, and an upgrade of a wrong join deletes a film (BEHAVIORS.md 8.9). A wrong refusal only lists a piece as an extra. Films with other years or titles differ outside the number, so they never form a set. A length that cannot be read proves nothing. Place runs the same rule on a Download's videos ([placement.md](placement.md#a-download-in-numbered-pieces-places-every-piece-or-none)), so it never places a set the scan would split.
**Revisit if:** a `part` set should join once the match's running time says it adds up; split films of 45 to 60 minutes a piece show up unjoined; or sets show up loose at a Media path's top level, which the walk does not join.

### An import gives its Title a Want
**Chose:** `library_adopt` takes a `profile_id` and gives the Title a Want under it, in the transaction that records the files. A film's covers the film. A show's covers the `seasons` and `new_episodes` a person chose on its row. By default that is each whole season with a file on disk, the specials like any other, and Future (`want::imported_scope`). A Title that has a Want already keeps it as it is. A Want done at once is marked done without `title.completed`, and nothing is searched.
**Over:** a Library setting with one Profile for everything found on disk; a Want for only the episodes on disk.
**Because:** a Title with no Profile takes no upgrade and no missing episode, which surprises a person who imported it. Seasons are what a Want's Scope counts in.
**Revisit if:** people import shows they keep a few episodes of on purpose.

### One Warning says what is not imported
**Chose:** `not_imported` is one Warning for the whole Library, with every path. A new path raises it again after a Dismiss. A path that leaves changes it in place.
**Over:** one per path; one per Media path.
**Because:** a disk full of films would raise thousands, and one screen settles them all.

## Reading a file's headers

### An adopted file's resolution: the name's, else the picture's
**Chose:** every new file is opened, and its length and picture size are stored on its media file (`Header`). A file whose name gives no resolution takes its picture's, by `Picture::resolution`, the rule Verify uses. Its Source stays unknown.
**Over:** the picture overriding the name, as Verify does at Place; a second parser that reads fewer bytes; storing where the resolution came from; opening only files whose name gives no resolution.
**Because:** many hand-named films (`Title (Year).mkv`) read "Quality unknown" though their headers say, and a person checks a file's own length and picture against the film's. At Place the picture is checked against a Release's claim; an adopted file's name was written by whoever filed it. `HeaderReader` already seeks past the video data, and a second parser would be a second answer. A Source in a container is an encoder's guess at most.
**Revisit if:** a first scan of a large Media path on a network share takes minutes in the header reads.

### Headers are read once per file, reader and change
**Chose:** a scan reads a held file's headers only when one of these is true:
- they were never read;
- the file's modified time changed (a new size makes it a new file);
- another header reader read them (`headers_read`);
- the last read failed, which is tried once at every later scan;
- the stored read has no `color_stated`, because an older version made it.

It reads every such file, with no pace and no cap, and records each read as it is made.
**Over:** reading each file once and never again; a cap of 500 a scan; a read after every update; a version number kept by hand, which a fix can forget; a pace of 100 reads a second; a limit on retries.
**Because:** a file that did not change has nothing new to say to the same reader, and a changed reader is how a fix reaches files already held. A Matroska or MP4 read is one open and 0.5 to 13 KB. `version` holds `READER`, a hash `build.rs` makes of the source that reads and records headers. So a changed comment there costs one more read of each file, and a fix elsewhere, as in `Hdr`, reaches held files only once that source changes too. `color_stated` is optional: read as false when missing, it would leave an older SDR read not known for good, and Prefer HDR would replace the file.
**Revisit if:** the reads after an update are seen to stall playback on a spinning disk, or another fact of a read is stored; an optional field reads old files once for it.

### A held file's HDR: headers over the name
**Chose:** the HDR a file's headers state replaces the name's. HDR10+ in the name stays on a PQ picture, since only frames carry it. A file Bowerbird placed keeps its Release's HDR, already checked at Place, and its name carries it.
**Because:** a name can be wrong, and headers are what a player reads.

### A held disc image keeps its name's HDR from source
**Chose:** a disc image's headers are never read, so it holds the HDR10 that a 2160p Blu-ray name reads from its source, as its Release did. Any other file whose headers were never read holds HDR not known.
**Over:** every unread file as not known.
**Because:** a 2160p Blu-ray whose name is silent on HDR is HDR by its headers (BEHAVIORS.md 2.1). Read as not known, the held disc would show blank where a Release of the same name shows HDR10.
**Revisit if:** Bowerbird reads a disc image's headers.

### A file the scan could not read says why, in `unchecked`
**Chose:** the cause is stored in the media file's `unchecked`, and a read that works clears it.

| Cause | Stored as | When stored | Effect |
|---|---|---|---|
| does not parse | `unreadable` | second failure in a row | holds nothing: a wanted Part is searched again |
| does not open | `cannot_open` | second failure in a row | only a Warning; it still holds its Part |
| 0 bytes | `empty` | at once | holds nothing |
| shorter than its container says | `cut_short` ([process.md](process.md#a-file-shorter-than-its-container-says-is-cut-short)) | at once | holds nothing |

A `container` file, one in a format Bowerbird does not read, is opened once Bowerbird has learned its extension.
**Over:** checking a file's first bytes to tell random bytes from a container the parser trips on; leaving such a file unmarked, which read as healthy.
**Because:** nothing acts differently on random bytes, and a byte check is one more way to misjudge a file (a CMAF segment opens with `styp`, not `ftyp`). Waiting for a second failure keeps a passing fault quiet. A file that will not open is most often a permission or mount change over the whole Library, so replacing every such file would download the Library again.
**Revisit if:** a person needs to tell the two kinds of unreadable apart to fix a file.

## Second copies, moved and replaced files

### A Part that holds a file takes no second one from a scan or an import
**Chose:** a new video for a film or episode that still holds a file is listed `extra_video`, not recorded. Its row stores the Parts that hold it, and `library_unmatched` reads both files' headers when listed, so a person can keep one (`file.keep`).
- Held means a live row, in any Media path, that this scan did not find missing. So a copy kept in another root, like a 4K library beside an HD one, is listed too.
- A multi-episode file is recorded only for its episodes that hold nothing. An episode whose own file went takes its multi-episode file, unless Radarr or Sonarr said the file is not that episode's.
- `library_adopt` judges a file a person names by hand the same way, so a name that gives no year or episode is no way around it.
- A by-hand second row an older build recorded goes back on the list at the next scan. An upgrade before that takes it off the Part and leaves the file.
- A gone file that comes back stays gone for a Part that took another file, and is listed.
- A hard link of a held file, by device and inode, is that file and is not listed. A scan stats only the files not held yet and the held ones of their sizes.
- A show folder named as a Release tells which show it copies only when every episode of the file is held. Otherwise its episodes wait under the folder's name: a Release's name is no proof of the show.
- A file at a path where an upgrade retired the Part's file is still recorded: it is the old file put back.

**Over:** recording it as a second copy; telling a copy from another film by its name or running time.
**Because:** an upgrade retires every live file of its Part, so a second row is a delete order for a file Bowerbird did not place. A sequel or another cut put in the film's folder looks like a better copy (BEHAVIORS.md 8.9). A name or running time guesses, and a wrong guess deletes a film. Listed, a real copy costs a person one pick.
**Revisit if:** people drop better copies beside held files often enough that picking each is a chore.

### A moved file's record follows it
**Chose:** before any walk, a recorded file that is not at its path (`NotFound` only) follows an unrecorded video, at any depth outside a recycle bin. Its own Media path is tried first, then the others, for a file nothing there fit.
- **Fits:** same byte size, and the same running seconds, width and height wherever both have one. With no header on one side, the new name must give the record's Title and Parts, a film's year included.
- **Several fit:** the name decides. If it cannot, none follows, and the file is gone plus new.
- **What moves:** `media_path_id` and `path` only. The id, Part, quality, revision, judged size and header stay.
- **Gone rows:** a gone row may follow too, unless its Title was removed or its Part holds another live file. Following brings it back and closes its `file_gone`.
- **Media paths left out:** an absent or overlapping one takes no part, and an empty one only under `confirm_gone`. Until then, an unrecorded video that fits a record of the empty Media path is neither adopted nor listed.

**Over:** a content hash, which reads whole files; adopting again at the new path; a grace period before a missing file is gone.
**Because:** people run scripts that rename and move files. Adopting again lost the download's quality words and judged size, and a film moved into a subfolder read as deleted. Listing is a stat, and only files of the same size are opened. Gone rows can follow, so an Adapter that runs after the scan is caught without a grace period. An unmounted disk with copies elsewhere looks the same as an emptied one. Adopting the moved files meanwhile gave each Title its file twice.
**Revisit if:** two different files of one size and one header turn up often.

### A Job that finds a file missing runs a whole scan first
**Chose:** before a placement, and before a removal or season deletion that deletes, a live file of the Title not at its path starts one scan of its Media path, or of every Media path when the missing files span several. The work waits for it and reads the records again. A file still not found is treated as gone: a placement does not join a folder no longer on disk, and a removal names the file in `files_not_found`. `file_gone` Warnings close for a removed Title, and for Parts a placement gives a file again. A removal's plan does not scan.
**Over:** pairing only the Title's own missing files, outside a scan.
**Because:** the scan already settles moved and gone files under its refusals; a second path would need its own. The cost is one walk, only when a file is missing. A plan changes nothing, and a scan writes.
**Revisit if:** walking a large Media path makes placements slow where scripts move files often.

### A folder added again under a new id takes over the old id's rows
**Chose:** at each scan's start, take a Media path no longer configured whose path in `library_last_scan` is now a configured Media path's. The new one gets all its media file and ignore rows, and every Title's pick of it, under the store's lock. A row the new id already has at that path stays behind. The old unmatched rows are dropped, since the new id's scan lists them again.
**Over:** following each file by path and size; moving the rows when Config saves.
**Because:** the old id is gone from Config, so following never looks at its records, and its films would read as second videos of their own Titles. The last scan's path says the folder is the same, so nothing per file is guessed. Config's save hooks only check and hold no store.
**Revisit if:** a Media path is removed before any scan of it, or added again at another mount point of the same disk.

### A file of another size at a recorded path is a new file
**Chose:** a walked video whose size differs from its path's record is read like a new file. It gets a new id, the same Parts, its name's quality, its own Header, and no judged size. The old rows go in `media_path.scanned`'s `replaced`. The size is checked again under the store's lock; a file that changed since the walk waits for the next scan.
**Over:** comparing modified time; a second row beside the old one.
**Because:** Sonarr or Radarr can replace a file under the same name, and a Shadow choice waiting for a new file then waited forever. The walk already stats each file. A tag edit changes the modified time and keeps the video. The table keeps one row per path and Part, so the old record lives on only in the Event. It cannot catch a replacement of exactly the same size.
**Revisit if:** replacements of the same size turn up, or a page needs a file's history at one path.

### A path only replaced rows hold is not known
**Chose:** an upgrade's replaced row keeps its path but does not make the path known. A file found there is new: adopted under a new id, or followed by a moved record. A replaced row of another Part stays; one of the same Part is deleted, because the table holds one row per path and Part. A path that was known when the scan started and was replaced during it is left out.
**Over:** bringing back the replaced row under its old id; a table with two rows per path and Part, which needs a migration.
**Because:** Sonarr, Radarr or a person can put a file back where an upgrade deleted one. If it were never adopted, its Part would hold a file Bowerbird did not know. A new id keeps Job ids such as `shadowed_over` from taking the new file for the old one. Little is lost with the deleted row: the upgrading Job's `replaced_files` and `title.placed` keep the file as it was. A Job from an older build has no `replaced_files`, so its list drops that file.
**Revisit if:** something besides `job::replaced_after` reads replaced rows as history.

### A replaced row that is gone was of a Part its Job placed
**Chose:** `job::replaced_after` counts an id in a later Job's `replaced` that has no row left as a replaced file of each Part that Job placed. An earlier Job's file then reads Replaced, not Gone, after a file is recorded at its old path.
**Over:** a Part on each `replaced_files` entry; keeping the replaced row.
**Because:** only the row's Part is lost, and the Job's own Parts hold it. No stored shape changes, and old Jobs read right too. The cost is rare: when a later Job placed several Parts but replaced the file of only some, an earlier Job of another of them can read Replaced instead of Gone.
**Revisit if:** something besides `make_room` hard-deletes `media_file` rows a Job replaced.

### A file being placed is left to its placement
**Chose:** a Job writes each destination to table `in_flight` before it places anything there. The transaction that records the Job's next transition forgets them all. A scan's commit, under the store's lock, leaves out every path in flight, and following never moves a record onto one.
**Over:** one lock per Media path; writing the media file row before the rename; a hold in memory.
**Because:** a scan adopted a file renamed into place but not yet recorded, as a new file or as another Title's. A lock would hold placements through a whole walk, and scans through a whole copy. A row before the rename records a file that may never arrive. A hold in memory ends with the process, so a scan after a restart would adopt the file a crash left unrecorded. A Job that ends without placing lets the next scan have the file.
**Revisit if:** two Bowerbird processes share one Library.

## Gone files

### A scan decides what is gone under the store's lock
**Chose:** the walk's missing files are checked again in the store call that commits the scan. Only a path a live row still holds, and that is still `NotFound`, is gone. A placement deletes the file it replaced after its commit, in the same store call.
**Over:** skipping Parts held by a running Job; a per-Title lock between scans and placements; deleting after the store's lock is let go.
**Because:** under the one connection's lock, a replaced file is no longer live and is off disk, unless the Guard kept it. A delete after the lock let a scan adopt the replaced file, then raise a false `file_gone` for a file Bowerbird deleted itself. This covers every writer and keeps the library crate off the engine's tables. The lock is held only for a few stats.
**Revisit if:** something deletes a live file before committing its replacement, or a delete on a slow mount holds the lock too long.

### A file gone from disk is a Warning, not a download
**Chose:** a recorded file that is `NotFound`, and that follows no other video, gets `gone_at`. A Part left with no live file goes `skipped`, and its Title raises one `file_gone` Warning. Its answers:
- `want`: the Parts join the Title's Want, or become its first, and go `missing`.
- `remove`: `title_delete`, unless other files of it are on disk.

The file coming back, or another taking its place, closes the Warning.
**Over:** `missing` again, so the worker fetches it; deleting the rows.
**Because:** people delete files on purpose (BEHAVIORS.md 8.4). `skipped` fetches nothing, and `want` turns it back into `missing`. Keeping the row keeps the Part's history and lets a returning file bring it back.
**Revisit if:** people want a Part kept `available` while its Warning is open.

### A Want whose file is gone reads Missing
**Chose:** a `skipped` Part in its Want's Scope that an open `file_gone` names counts as missing. This is computed where the Want's state is (`want::activity`), so a done Want reopens until the Warning is answered or the file comes back. Until then the Title's held files are not upgraded either (`want::available`).
**Over:** storing the Part as `missing`, which a search would fetch; the Want staying Done.
**Because:** Done with nothing held is false, and nothing may download until a person answers (BEHAVIORS.md 8.4). Without the hold on upgrades, reopening would start upgrade searches for a done show's other episodes. Dismissing the Warning hides it but does not answer it, so the hold stays. A person's own Search or Profile change (`search_now`) still upgrades.
**Revisit if:** a person wants a show's other episodes upgraded while one file's Warning waits.

### A removed Title asked for again adopts its kept files at once
**Chose:** asking for a removed Title again, by `title_create` or a match onto it, makes its gone rows live again in the same transaction (`want::bring_back`, `media_file::adopt_kept`). The Guard must find, at each path, a regular file of the recorded size that no other Title's live row holds. Its Part goes `available` and the path leaves the unmatched list.
**Over:** the Placer taking a gone row's path as the Part's own; scanning the Title's folders at `title_create`.
**Because:** otherwise the kept files read `removed` until the next scan, and the Guard refuses a new Release under the same name. Recognizing them only at Place would download what is already held.
**Revisit if:** files a removal kept are often changed on disk before the Title is asked for again.

## Refused scans

### The unmounted-disk guard refuses one Media path, not the scan
**Chose:** a scan refuses a Media path that is not loaded ([file-safety.md](file-safety.md#one-rule-read-from-the-disk-says-a-media-path-is-loaded-for-the-scan-the-guard-and-starting-a-download)): its folder is missing or does not read, or none of its recorded files is on disk. With `confirm_gone` set, the last one marks them gone instead.

A renamed file found under its new name shows the disk is there. So does a new file recorded for the same Part, and the same piece, in the same Media path, whether this scan or an Import recorded it. The check runs after adopting, and a refusal rolls the adoption back. Records that followed moved files stay moved. The other Media paths are scanned. The operation fails only when every Media path refuses.
**Over:** failing the whole scan at the first refusal; refusing when more than a share of the files is missing.
**Because:** Media paths sit on separate disks, so one lost mount must not stop the others. Deleting much of a library is a choice a person may make, and a file still there proves the disk is. Sonarr and Radarr upgrade by deleting the old file and importing one under a new name.
**Revisit if:** a union filesystem with many branches loses one branch unnoticed.

### Only a scan looks again at a Media path that is not loaded
**Chose:** the refusal and its Warning are the one record that a Media path is not loaded. Nothing looks at it again but a scan: one queued at each start (`Engine::scan_not_loaded`), the `library_scan` Schedule's, or one a person asks for. A scan that succeeds closes the Warning, and the Jobs waiting at Place run. Each Title passed over is flagged `search_again` and left to the Schedule of that name, which starts no sooner than an hour after a launch, once that scan has looked.
**Over:** a timer that looks again every few minutes; a search at the moment the disk is back.
**Because:** a disk that failed to mount seldom comes back without a restart. The scans run anyway, so a timer and a second way to search are code for a rare case.
**Revisit if:** disks often come back while Bowerbird runs, and waiting for the next scan costs a person something.

### A file missing under a refusal is marked not found, and only counts read the mark
**Chose:** a scan refused `missing` or `none_found` sets `not_found` on every live file; `unreadable` sets none. Any scan that is not refused clears every mark, and a file that follows elsewhere loses its own. `title_list` and `title_read` count a Title's marked files, and `media_path_list`'s `held` and the Library's bytes leave them out. No Part state, Want state, Warning or search reads the mark.
**Over:** a stat of every live file whenever a Title is served.
**Because:** the Library list is polled, and a hung network mount would hang the page. The scan already stats the files.
**Revisit if:** something other than a scan finds files missing.

### A refused scan is a Warning about the Media path, kept until a scan succeeds
**Chose:** a refusal raises one `scan_refused` Warning naming the Media path, with no answer. It is titled Media path not loaded, or Scan refused for an overlap or a failed scan. A scan that succeeds closes it, and a new cause replaces it. The latest refusal (`ScanRefusal`) and its path are kept in `library_scan_refusal` while the Warning is open, and `media_path_list` gives it beside the last good `last_scan`. The refusal is written under the store's lock, so a scan that succeeds meanwhile cannot be overtaken by it.
**Over:** a Warning per refused scan; an answer that closes it; a table of every refusal; the refusal in memory; its counts on the Warning itself.
**Because:** a timed scan refuses an unmounted Media path at every interval, unseen until someone opens its Library tab. An answered Warning would come back at the next interval. After a restart the page still shows the refusal. Widening the Warning for one kind would change a type every page reads.

## Unmatched files

### What a scan could not match is a table
**Chose:** each scan replaces its Media path's rows in `library_unmatched`, in the transaction that appends `media_path.scanned`. The Event keeps only the count.
**Over:** the paths and reasons in the Event; the list in memory.
**Because:** the list outlives a restart. In the Event, the log would keep forever a list the next scan replaces.
**Revisit if:** a Sink needs the skipped paths.

### A person settles an unmatched file by picking, not by renaming
**Chose:** `library_adopt` records one video, or a show folder's episodes, as the picked Title's files. The Title is found by the pick's ids, else by name and year, else created. `library_ignore` keeps a path and everything under it out of every scan. The row of an ignored path is still stored, and readers hide it through `unmatched::NOT_IGNORED`, so taking the ignore back lists it at once. An ignored film or episode keeps the reason a scan last gave it, else reads `unscanned`. Metadata comes after: the worker matches the Title in its turn, and the page calls `title_refresh` at once so the person sees the result.
**Over:** asking people to rename files; fetching metadata inside `library_adopt`.
**Because:** Bowerbird never renames what exists (BEHAVIORS.md 8.11). `bowerbird-metadata` depends on the library crate, so the library crate cannot reach the source.
**Revisit if:** the page's `title_refresh` call stops being worth its request, now that the worker matches within minutes.

### library_unmatched counts each filter within the other
**Chose:** counts by reason are within `media_path_id`; counts by Media path are within `reasons`; `waiting` is within `media_path_id`; `ignored` ignores the filters. With no `reasons`, only reasons that wait on a person are listed (`Unmatchable::waits`: all but `removed`).
**Over:** counts across every row whatever the filters.
**Because:** each option's count is then what choosing it lists. A removed Title's files were kept on purpose, so an agent gets them only when it asks for that reason. The Import tab asks for every reason, so its number, from one `limit: 1` read, is its list's rows.
**Revisit if:** a filter needs counts within `under`.

## Media paths

### One Library item holds the Media paths
**Chose:** one Config item, `config/library/library.yaml`, holds the ordered list of Media paths, each with its id, the Kinds it takes and its Tags. An item under another id is refused, and so is deleting this one, which would drop every Media path past the rule that keeps one.
**Over:** a Config kind per Media path, with the order elsewhere.
**Because:** the order and unique ids are checks across Media paths. Inside one item they are plain validation, and one file reads as the whole Library.
**Revisit if:** Media paths need settings of their own that make the one file hard to read.

### Media file paths are relative to their Media path
**Chose:** `media_file.path` is relative to its Media path, with `media_path_id` beside it.
**Over:** absolute paths.
**Because:** mounting a Media path elsewhere is then a Config change, not a rewrite of every row.
**Revisit if:** a media file must live outside any Media path.

### A Media path's missing folder is created only if it never held a file
**Chose:** at startup and on each probe, the worker creates a missing folder when its parent exists and no media file was ever recorded in the Media path. Otherwise the probe fails and the scan refuses, each logged once until it changes.
**Over:** always creating it; never creating it.
**Because:** a new Media path on a fresh volume should just work. For one that held files, a missing folder means a disk not mounted, and creating it would fill the disk underneath with placed files.
**Revisit if:** a Media path's parent is itself a mount point that may be missing.

### Free space is read when asked, and never totaled
**Chose:** `media_path_list` and `/metrics` read each Media path's free and total bytes through one `statvfs` read (`gauges::spaces`) on every call, waiting 2 s at most. A path whose earlier read still hangs is skipped (`Statting`, one per process). Nothing is stored. `held` totals Titles, files and bytes, never free space.
**Over:** storing the last reading; a total of free space.
**Because:** a stored reading is stale the moment a download lands, and a hung mount must not hang the page. Two Media paths on one filesystem or one ZFS pool report the same free bytes, and datasets have different filesystem ids, so a sum would count the room twice.
**Revisit if:** people want one free figure for the Library; it needs the pool, not the path.

## Tags

### Every Tag Bowerbird gives comes from a Tag rule
**Chose:** a Tag rule set is a Config item, `tag_rule_set`. `tag_rule::evaluate` is a pure function that runs the enabled sets in order. What Bowerbird tags by itself is the set `TagRuleSet::built_in`. The `TitleRecord` keeps the source's facts, so a save plans and applies its rules with no lookup.
**Over:** a fixed Classifier in code, with rules after it; an Adapter over `TitleFacts`; asking the source again for each Title at a save.
**Because:** a person can read each rule behind a Tag and turn the built-in ones off. A list of conditions can be drawn, checked by field and shared as a file. A save over a whole Library spends no metadata call.
**Revisit if:** people need a rule the conditions cannot say.

### The store holds a copy of the rule sets
**Chose:** table `tag_rule_set`. A save writes it in the same transaction as the file, and each start replaces it from Config. A match or refresh reads it in its own transaction.
**Over:** passing the sets through every function that matches, refreshes or merges a Title.
**Because:** `fill_in` runs deep inside the wants crate, from a match, a refresh and a merge. A copy written with the file cannot differ from it.
**Revisit if:** something else in Config has to reach `fill_in`.

### The built-in rule set is not a seeded item
**Chose:** each start writes this build's rules over its file and keeps `enabled`. `tag_rules_save` refuses a save of anything else.
**Over:** a set placed once and then a person's own, as a shipped Adapter is; versions a person takes or ignores.
**Because:** nobody watches for an update to take, and an edited set could take none. A person's own set runs after it and overrides it.
**Revisit if:** people want to change one rule of it.

### A save for new Titles only holds the Tags of the rest
**Chose:** `tag::hold` marks each matched Title `tags_held`. A refresh then keeps its Tags and stores its new facts, and `tag::retag` ends the hold. The first start with rule sets holds too, since `anime` and `daily` change how a show is searched.
**Over:** new rules at each Title's next refresh; a copy of the older rules for the Titles that keep them.
**Because:** a person who chose new Titles only would see the others change one by one over the following months.
**Revisit if:** held Titles are left behind for good by people who never open the rules.

### Tags remember what gave them
**Chose:** the `TitleRecord` maps each Tag to its origin, and in `tag_rules` to the rules that gave it and the one that took it away. A refresh replaces all but a person's. `removed` hides a Tag a rule would give.
**Over:** a plain list of Tags; working the rules out again on each read.
**Because:** a person's correction must outlast every refresh. A held Title's Tags come from rules that may be gone.
**Revisit if:** Tags need history.

### Tags say what a Title is, not where it comes from or who made it
**Chose:** no built-in rule tags a country, studio, network or Kind. A person's rule can.
**Over:** showing them apart.
**Because:** beside `documentary` or `standup`, `us` and a studio name read as noise. A Media path and a Tracker already tell films from shows by their Kind.
**Revisit if:** many people write a Tag rule for the same network or country.

### A field a Title gains from the source fills at its next refresh
**Chose:** a new `TitleRecord` field the source serves, such as `genre`, is empty on stored Titles until their next match or refresh. A released film, or a show whose Want is done with `future` off, is refreshed only when a person asks.
**Over:** filling it at open; a lookup per stored Title.
**Because:** stored records only grow, and a read must take the old shape as it is. A lookup per Title would spend a metadata call on each.
**Except:** `facts`, which Tag rules read. `refreshed_titles` makes each Title without them due once, at the pace of the other refreshes.
**Revisit if:** a field must be there for every Title at once.

### A Tag a person adds holds at most 40 characters, checked only where it is added
**Chose:** `title_update` and `title_create` refuse a Tag over 40 characters in its saved form. Reading a Tag, an Import's labels and a fact a rule adds are not limited. One case file, `tag_forms.json`, holds the page's `tagOf` and limit to Rust's.
**Over:** the limit inside `Tag::new`; the page sending what was typed and showing the saved form after.
**Because:** a check on read would stop a stored longer Tag from decoding, and an Import refusing a label would drop the item. Showing the saved form before Add is the only way a person sees the rewrite in time, and asking the server on every key costs a round trip per key. The case file catches a difference only where it holds a case, so each place JavaScript and Rust differ gets one (a final `Σ`).
**Revisit if:** a longer Tag from an Import or a fact is a problem in practice, or the page's form and the saved one differ for a Tag in use.
