# Import

### Radarr and Sonarr are read once, at setup; only Shadow follows them
**Chose:** an Import (`import_check`, `import_run`, and the setup step after media paths) reads them once. In Shadow, the Compare poller runs it again over the stored connections: once each first answers, then every hour, and over what was added at each poll between ([compare.md](compare.md)). Address and API key come in the call's input and live in memory for that call or run; no setting, table, Event or answer holds them. The keys are secret inputs (`writeOnly`). Only Shadow stores a connection: settings `compare`, the key a Secret (`bowerbird-compare`).
**Over:** Takeover's `takeover.radarr`/`takeover.sonarr` settings with a key Secret, run any number of times as a plan and an apply; storing the Import's own key for every setup.
**Because:** a product decision. Bowerbird replaces them, so the link matters once; a stored key is a secret kept for nothing. Shadow (#1234) runs beside them for a while and reads them every few minutes, so there the key earns its keep.
**Revisit if:** people keep Radarr or Sonarr running beside Bowerbird for long outside Shadow.

### A file counts where the source says it is, with no path mapping
**Chose:** a file is adopted only when the path Radarr or Sonarr reports lies under a Media path as Bowerbird sees it, and is on disk there. Others are counted and the first 20 listed (`outside`, `files_not_found`), never moved.
**Over:** path mappings, as `qbittorrent.path_mappings` has; moving or copying files into a Media path.
**Because:** both usually mount the library at the same paths (#101), and Bowerbird never moves what a library holds (BEHAVIORS.md 8.11).
**Revisit if:** a Radarr or Sonarr in another container mounts the library elsewhere, so every file shows as outside.

### Each Shadow poll imports what was added since
**Chose:** between hourly runs, each Compare poll lists each source's films or shows and runs the Import over those `added` at or after the last import began, less a minute. Nothing added starts no run.
**Over:** the hourly run alone; taking a film from their grab's history record.
**Because:** they search the moment something is added and grab within a minute, while the hourly run brought it after their file was in (#1774). An addition they have not grabbed still gets its Want, so the engine searches it as early. The list is one call per source, as the full run makes. The cost: `import_get` shows the small run as the last.
**Revisit if:** a large source's list is slow to answer every 15 minutes.

### A source's root folder picks its Titles' Media path
**Chose:** each film's and show's `rootFolderPath` is matched to a Media path, which becomes the Title's pick (`picked_media_path_id`) unless it has one, so a Want goes where the source kept it. No Tag is added. `import_check` lists each root folder with its count and Media path.

| Root folder | Media path |
| --- | --- |
| named in `radarr_root_folders` or `sonarr_root_folders` | the one named, wherever it is |
| at the path of a Media path (a trailing `/` aside) | that Media path |
| neither | none, listed so: the placement rules choose |

**Over:** the Tag the Media path held (#952 removed `holds`); the folder's name as a Tag (`/standup` → `standup`); a Media path guessed from a similar path.
**Because:** a Radarr or Sonarr may sort by root folder and use no tags (#531). A pick says where the source kept a Title without inventing a Tag the rules would then have to name. The folder's name is the source's word; the mapping only names a Media path, files still count at the path the source gives.
**Revisit if:** sources' root folders stop lining up with Media paths one to one.

### Every monitored item gets its one Want
**Chose:** each monitored film or show gets its one Want whatever it holds, its Scope the seasons the source monitors whole, less those with a file outside every Media path, under the Profile its quality profile maps to; a Profile a person chose stands. A Title with a Want widens it; a canceled one stays canceled. Unmonitored and held: Locked. A file not on disk under a mounted Media path is missing, not held: a monitored film of it is wanted, as an episode is (#1671).
**Over:** a Want only for what is missing, and a Profile with no Want for what is held (what ran before one Want per Title, #1057).
**Because:** a held Title with no Want had nothing saying why it was or was not finished, and a done Want blocked the import from asking for episodes outside its Scope (#1172). A person's cancel is a decision about this Title, as a chosen Profile is; a file outside every Media path is still the person's, and wanting it would fetch a second copy. A Want a person narrowed without canceling widens back to what the source monitors: telling a narrowing from a Scope that was never wider needs a record of who set it, which nothing keeps.
**Revisit if:** people ask for what lies outside to be fetched into a Media path, want an import to undo a cancel, or complain a re-import undid their narrowing.

### Each quality profile maps to the nearest shipped Profile
**Chose:** a source's quality profile maps by what it allows. SD allowed: `any`. Otherwise by the top resolution it aims at (the cutoff, when upgrades are on): 2160p is `2160p-compressed`, 1080p or lower `1080p-compressed`. When what it aims at is only remuxes or full discs, `2160p-lossless` or `1080p-lossless`. An install without those maps to `4k-web` and `1080p-web`, as before. Where the Profile takes something the source does not, or the other way round, `import_check` says how (`unlike`). Only a profile that allows nothing with a resolution, an item with none, or one whose shipped Profile was renamed or removed here, takes `profile_id`.
**Over:** one Profile for every item (what ran before); an input naming a Profile per source profile.
**Because:** a source can keep items on several profiles (4K only, 720p/1080p, any); one Profile would chase upgrades they never wanted. The shipped ones cover those shapes, and a person changes a Title's Profile afterwards.
**Revisit if:** sources use profiles none of the shipped ones is near, or people rename those, and want a Profile picked at import.

### Upgrades off at the source is Locked beside the mapped Profile
**Chose:** a monitored item whose quality profile has upgrades off gets its Want under the mapped Profile, set Locked: held files stay, missing Parts are fetched under the Profile. Each run follows the switch. A source profile that maps to no Profile keeps its switch under `profile_id`. `import_check` gives `upgrades` per source profile.
**Over:** a Profile capped at the cutoff; a Title field of its own for upgrades off; leaving the setting to a person after the Import.
**Because:** many choices only Bowerbird made were upgrades of files the other side keeps (#1780). A capped Profile would also fetch missing episodes lower than the source does. Locked already means "keep what is held". A run never touches a Locked a person set through `title_set`, on or off (`locked_chosen`, #1802). The cost: a person's Profile equal to the mapped one cannot be told from the import's, so it follows the switch; another Profile stays upgraded.
**Revisit if:** people set the mapped Profile by hand and find it stopped upgrading; record who set a Profile then.

### A file under a Media path not mounted counts as held
**Chose:** before its items, a run asks `absent` of each Media path, counting a file the source names there as recorded, so an empty folder is absent too. A file under one is held: a show's Want leaves out its episodes, as for a file outside, and a film held only there gets none. The run counts it (`files_absent`) and raises the scan's `scan_refused` Warning; a scan that succeeds closes it.
**Over:** counting it not found, which wanted every held episode of a show again (#1456); refusing the whole run.
**Because:** an unmounted disk looks like one whose files were all deleted, and in Active a Want for them downloads the show a second time. The other Media paths still import.
**Revisit if:** a Media path is legitimately empty while Radarr or Sonarr name files in it. Until then such a Media path opens the Warning at each Shadow Import and a scan closes it; that churn is expected.

### A run only adds
**Chose:** a Title's Profile or Locked stays, and its Want only widens. The one thing a run takes away is the Locked an Import keeps beside a Profile (see 'Upgrades off at the source is Locked beside the mapped Profile'). A path the Library has any row for, gone ones too, is left, unless a Title of other ids holds it (see 'The source's ids win over a scan's guess'); a Tag is added only where the Title has no row for it, so one a person removed stays removed; a removed Title is skipped, found by its ids or, for a scan's Title with none, by the files it holds. A monitored Title set Locked keeps its files and gets no Want and no Profile. Anything without a TMDB, TVDB or IMDb id is skipped. Each skip keeps its reason (`skipped_by`, and per item in `import_get`).
**Over:** Takeover's re-run changing Wants and Profiles to match the source.
**Because:** after the import Bowerbird is the source of truth; running it again only finishes a run that stopped, or picks up what the source gained. The Locked an import gives a held item the source does not monitor stands like a person's, since nothing records who set it. So a run asks nothing for such an item once the source monitors it. For that reason a run sets Locked with no Profile only where the source monitors nothing. A monitored item whose files this run cannot see (not mounted, outside, not found) is left undecided, for a later run that can (#1672).
**Revisit if:** someone wants a second run to overwrite, or Titles held unmonitored at the first run are often monitored later.

### The source's ids win over a scan's guess
**Chose:** before naming a Title, an item looks for the Titles that hold its files. One whose ids do not contradict the item's (most often none: the scan could not match it) takes the item's ids, and its name and year while unmatched, and it is matched by those ids. A file held by a Title with other ids, or on other episodes of the same show than Sonarr names, moves to the Parts the source names. One `title_changed` is logged per Title it left, and one for the moves within the Title. Parts left with no file go `skipped`, as when a file goes from disk; the Want's widen then asks again for those in its Scope. A seasonless Part left with no file is deleted, unless a Job or refusal or an open Warning names it: it was only the scan's reading of a bare number or air date, and the match would leave it a stray `skipped` episode (#1496). A file a person adopted by hand (`MediaFile::by_hand`) stays where they put it.
**Over:** finding the Title by name and year alone, which made an empty second Title whenever the scan's folder name differed from the source's, and kept a scan's wrong match.
**Because:** Radarr and Sonarr know each file's film or show for certain; a scan only reads names. A Title holding the files is the one a person already sees. Scene numbering (anime and some other shows) names episodes differently from TheTVDB, which Sonarr maps to; left on the scan's guess, the real episode read missing and was searched for, in Shadow beside a copy Sonarr holds (#1453). A person's adoption is a decision, as a cancel is.
**Revisit if:** the scan learns ids for certain too (`.nfo`), so a scan and an import can disagree with both sure.

### Each item commits alone; the run's state is in memory
**Chose:** one transaction per film or show, counts and the first files outside kept in memory (`import_get`), a Nudge every 10 items, one `import_finished` per run that changed something. A restart stops the run; running it again finishes it.
**Over:** one transaction for the whole run, or a stored run that resumes after a restart.
**Because:** a stored run would need the key stored, and a run that only adds needs no resume. Per item, the Library fills while the page watches and no write waits on a whole run.
**Revisit if:** runs at full size take long enough that a restart mid-run is common.

### Paced as services on the person's own network
**Chose:** 30 calls a second after a burst of 30, four shows read at once; a show costs two calls (episodes, episode files), one not monitored and holding nothing costs none.
**Over:** the 10 or 120 a minute Trackers and TMDB get.
**Because:** Sonarr answers per show, so a library of 150 shows would take minutes, past what a setup page or an agent waits for. Invariant 4 is about Indexers; each call here is a local database read.
**Revisit if:** a Sonarr on a small machine slows down or answers 429, or `import_check` on a large Sonarr (two calls per show, no progress shown) takes too long to wait for.

### Import before the first scan
**Chose:** setup's steps are Media paths, Import, First scan.
**Over:** scanning first.
**Because:** the import adopts what Radarr and Sonarr know with their ids; the scan then finds those files known and adopts the rest by name. The other way round, each such Title is matched by name first, at the metadata source's pace, some needing a match.
**Revisit if:** the scan learns to read Radarr's and Sonarr's own files (`.nfo`) as well as the import does.

### An ended show is read as ended from Sonarr's status
**Chose:** Sonarr's series `status` decides that a show has ended, for the skip of an ended show asking only for new episodes with no file here (#2367).
**Over:** the show's status from Bowerbird's own metadata.
**Because:** an Import comes before Bowerbird looks the show up; a new Title has no status yet. Once matched, Bowerbird's status alone decides whether a Want is Closed.
**Revisit if:** the two disagree on a real show, such as one Sonarr reads ended that came back.
