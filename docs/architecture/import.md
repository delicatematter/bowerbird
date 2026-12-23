# Import

An Import brings what Radarr and Sonarr hold into Bowerbird: their films and shows, the files on disk, and what they still look for. Read this before you change `bowerbird-compare/src/import/`. It runs over a library somebody already has, so a mistake here downloads things twice or undoes a person's choice.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../diagrams/import-dark.svg">
  <img src="../diagrams/import-light.svg" alt="One film or show from Radarr or Sonarr. With no id, or removed here before, it is skipped. Each of its files is sorted: on disk under a Media path is adopted, missing on disk can be wanted, under no Media path or on one not mounted is left alone and not wanted. The item then finds its Title by ids, else by the files a Title holds, else a new one. A monitored item gets a Want or widens the one it has. A canceled Want or a Locked Title stays as it is. A held item the source does not monitor is set Locked.">
</picture>

A run lists each source's films and shows, then takes them one at a time through the steps above. It only adds, so running it again is safe. Setup runs it once. In Shadow the Compare poller runs it again and again ([compare.md](compare.md)).

## When it runs

### Radarr and Sonarr are read once, at setup; only Shadow follows them
**Chose:** an Import (`import_check`, `import_run`, and the setup step after media paths) reads them once. Address and API key come in the call's input and live in memory for that call or run. No setting, table, Event or answer holds them, and the keys are secret inputs (`writeOnly`). Only Shadow stores a connection: settings `compare`, the key a Secret (`bowerbird-compare`). There the Compare poller runs the Import again over the stored connections: once each first answers, then every hour, and over what was added at each poll between.
**Over:** Takeover's `takeover.radarr`/`takeover.sonarr` settings with a key Secret, run any number of times as a plan and an apply; storing the Import's own key for every setup.
**Because:** Bowerbird replaces them, so the link matters once, as a setup step that can be skipped. A stored key would be a secret kept for nothing. Shadow (#1234) runs beside them for a while and reads them every few minutes, so there the key is needed.
**Revisit if:** people keep Radarr or Sonarr running beside Bowerbird for long outside Shadow.

### Each Shadow poll imports what was added since
**Chose:** between hourly runs, each Compare poll lists each source's films or shows and runs the Import over those `added` at or after the last import began, less a minute. Nothing added starts no run.
**Over:** the hourly run alone; taking a film from their grab's history record.
**Because:** they search the moment something is added and grab within a minute, while the hourly run brought it after their file was in (#1774). An addition they have not grabbed still gets its Want, so a Feed's Release for it is taken as early. An Import starts no search ([searching.md](searching.md#what-an-import-or-a-scan-finds-missing-starts-no-search)). The list is one call per source, as the full run makes. The cost: `import_get` shows the small run as the last.
**Revisit if:** a large source's list is slow to answer every 15 minutes.

### Setup's first scan does not wait for the Import
**Chose:** a Media path saved in setup is scanned at once, like any other ([library.md](library.md)); the First scan step shows that scan.
**Over:** scanning only after the Import step, which spares each Title Radarr or Sonarr knows a match by name.
**Because:** adding a Media path starts a scan everywhere else (#395). Waiting left a Library empty until its Schedule ran (#3312). An Import gives the Titles a scan made their ids.

### Each item commits alone; the run's state is in memory
**Chose:** one transaction per film or show, counts and the first files outside kept in memory (`import_get`), a Nudge every 10 items, one `import_finished` per run that changed something. A restart stops the run; running it again finishes it.
**Over:** one transaction for the whole run, or a stored run that resumes after a restart.
**Because:** a stored run would need the key stored, and a run that only adds needs no resume. Per item, the Library fills while the page watches and no write waits on a whole run.
**Revisit if:** runs take long enough that a restart mid-run is common.

### Calls are paced as to a service on your own network
**Chose:** 30 calls a second after a burst of 30, four shows read at once. A show costs two calls (episodes, episode files). One not monitored and holding nothing costs none.
**Over:** the 10 or 120 a minute Trackers and TMDB get.
**Because:** Sonarr answers per show, so at those rates a library of 150 shows would take minutes, longer than a setup page or an agent waits for. Invariant 4 is about Indexers; each call here is a local database read.
**Revisit if:** a Sonarr on a small machine slows down or answers 429, or `import_check` on a large Sonarr (two calls per show, no progress shown) takes too long to wait for.

## Files

### A file counts where the source says it is, with no path mapping
**Chose:** a file is adopted only when the path Radarr or Sonarr reports lies under a Media path as Bowerbird sees it, and is on disk there. Others are counted and the first 20 outside are listed (`outside`, `files_not_found`), never moved.
**Over:** path mappings, as `qbittorrent.path_mappings` has; moving or copying files into a Media path.
**Because:** both usually mount the library at the same paths (#101), and Bowerbird never moves what a library holds (BEHAVIORS.md 8.11).
**Revisit if:** a Radarr or Sonarr in another container mounts the library elsewhere, so every file shows as outside.

### A file under a Media path not mounted counts as held
**Chose:** before its items, a run asks `absent` of each Media path, counting a file the source names there as recorded, so an empty folder is absent too. A file under an absent one is held: a show's Want leaves out its episodes, as for a file outside, and a film held only there gets none. The run counts it (`files_absent`) and raises the scan's `scan_refused` Warning; a scan that succeeds closes it.
**Over:** counting it not found, which wanted every held episode of a show again (#1456); refusing the whole run.
**Because:** an unmounted disk looks like one whose files were all deleted, and in Active a Want for them downloads the show a second time. The other Media paths still import.
**Revisit if:** a Media path is legitimately empty while Radarr or Sonarr name files in it. Until then such a Media path opens the Warning at each Shadow Import and a scan closes it, which is expected.

### A source's root folder picks its Titles' Media path
**Chose:** each film's and show's `rootFolderPath` is matched to a Media path, which becomes the Title's pick (`picked_media_path_id`) unless it has one, so a Want goes where the source kept it. No Tag is added. `import_check` lists each root folder with its count and Media path.

| Root folder | Media path |
| --- | --- |
| named in `radarr_root_folders` or `sonarr_root_folders` | the one named, wherever it is |
| at the path of a Media path (a trailing `/` aside) | that Media path |
| neither | none, listed so: the placement rules choose |

**Over:** the Tag the Media path held (#952 removed `holds`); the folder's name as a Tag (`/standup` → `standup`); a Media path guessed from a similar path.
**Because:** a Radarr or Sonarr may sort by root folder and use no tags (#531). A pick says where the source kept a Title without inventing a Tag the rules would then have to name. The folder's name is the source's word. The mapping only names a Media path; files still count at the path the source gives.
**Revisit if:** sources' root folders stop lining up with Media paths one to one.

## Titles

### The source's ids win over a scan's guess
**Chose:** before naming a Title, an item looks for the Titles that hold its files.
- **A Title whose ids do not contradict the item's** takes the item's ids, and its name and year while unmatched. Most often it has none, because the scan could not match it. It is then matched by those ids.
- **A file held by a Title with other ids,** or on other episodes of the same show than Sonarr names, moves to the Parts the source names. One `title_changed` is logged per Title it left, and one for the moves within the Title.
- **A Part left with no file** goes `skipped`, as when a file goes from disk. The Want's widen then asks again for those in its Scope.
- **A seasonless Part left with no file** is deleted, unless a Job, a refusal or an open Warning names it. It was only the scan's reading of a bare number or air date, and the match would leave it a stray `skipped` episode (#1496).
- **A file a person adopted by hand** (`MediaFile::by_hand`) stays where they put it.

**Over:** finding the Title by name and year alone. That made an empty second Title whenever the scan's folder name differed from the source's, and kept a scan's wrong match.
**Because:** Radarr and Sonarr know each file's film or show for certain; a scan only reads names. A Title holding the files is the one a person already sees. Scene numbering (anime and some other shows) names episodes differently from TheTVDB, which Sonarr maps to. Left on the scan's guess, the real episode read missing and was searched for, in Shadow beside a copy Sonarr holds (#1453). A person's adoption is a decision, as a cancel is.
**Revisit if:** the scan learns ids for certain too (`.nfo`), so a scan and an import can disagree with both sure.

### A run only adds
**Chose:** what is here already stays:
- A Title's Profile or Locked stays, and its Want only widens.
- A path the Library has any row for, gone ones too, is left, unless a Title of other ids holds it (see [The source's ids win over a scan's guess](#the-sources-ids-win-over-a-scans-guess)).
- A Tag is added only where the Title has no row for it, so one a person removed stays removed.
- A removed Title is skipped. It is found by its ids or, for a scan's Title with none, by the files it holds.
- A monitored Title set Locked with no Profile keeps its files, and gets no Want and no Profile.
- An item without a TMDB, TVDB or IMDb id is skipped.

Each skip keeps its reason (`skipped_by`, and per item in `import_get`).
**Over:** Takeover's re-run changing Wants and Profiles to match the source.
**Because:** after the import Bowerbird is the source of truth. Running it again only finishes a run that stopped, or picks up what the source gained.
**Revisit if:** someone wants a second run to overwrite.

## Wants and Profiles

### Every monitored item gets its one Want
**Chose:** each monitored film or show gets its one Want, whatever it holds.
- Its Scope is the seasons the source monitors whole, less those with a file outside every Media path.
- Its Profile is the one its quality profile maps to; a Profile a person chose stands.
- A Title with a Want widens it; a canceled one stays canceled.
- A file not on disk under a mounted Media path is missing, not held: a monitored film of it is wanted, as an episode is (#1671).

**Over:** a Want only for what is missing, and a Profile with no Want for what is held (what ran before one Want per Title, #1057).
**Because:** a held Title with no Want had nothing saying why it was or was not finished, and a done Want blocked the import from asking for episodes outside its Scope (#1172). A person's cancel is a decision about this Title, as a chosen Profile is. A file outside every Media path is still the person's, and wanting it would fetch a second copy. A Want a person narrowed without canceling widens back to what the source monitors: telling a narrowing from a Scope that was never wider needs a record of who set it, which nothing keeps.
**Revisit if:** people ask for what lies outside to be fetched into a Media path, want an import to undo a cancel, or complain a re-import undid their narrowing.

### A held item the source does not monitor is Locked
**Chose:** a run sets a Title Locked, with no Profile, when it holds a file and the source monitors nothing of it. A monitored item whose files this run cannot see (not mounted, outside, not found) is left undecided, for a later run that can (#1672). So is a show whose only monitored season is monitored in part: it gets no Want and is not Locked.
**Because:** nothing records who set Locked, so one an import set stands like a person's. A later run asks nothing for such an item, even once the source monitors it.
**Revisit if:** Titles held unmonitored at the first run are often monitored later.

### One choice says how what the source never upgrades comes in
**Chose:** settings `compare.lock_never_upgraded`, off by default. On, an item whose quality profile has upgrades off gets its Want under the mapped Profile and is Locked; off, it comes in as any other. A run applies it only to a Title nobody decided on: no Want, no Profile, Locked never set. `import_check` counts those (`never_upgraded`) by the same function (`undecided`). `import_run` takes `lock_never_upgraded` for one run.
**Over:** always unlocked (#3321); always Locked, following the source's switch at each run (#1780, #1802); a choice per quality profile or per Title.
**Because:** some people turn upgrades off there to keep the files they have, others to stop files being replaced again and again, and only the person knows which. The default is unlocked: by default only what is not monitored there is Locked. It is a setting because Shadow's hourly run has no person to ask.
**Revisit if:** people want it to differ between Radarr and Sonarr.

### Each quality profile maps to the nearest shipped Profile
**Chose:** a source's quality profile maps by what it allows. The top resolution it aims at is its cutoff when upgrades are on, else the highest it allows.

| The source's profile | Profile | Older install |
|---|---|---|
| allows SD | `any` | `any` |
| aims at 2160p | `2160p-compressed` | `4k-web` |
| aims at 2160p, only remuxes or full discs | `2160p-lossless` | `4k-web` |
| aims at 1080p or lower | `1080p-compressed` | `1080p-web` |
| aims at 1080p or lower, only remuxes or full discs | `1080p-lossless` | `1080p-web` |

The last column is used when the install lacks the first. Where the Profile takes something the source does not, or the other way round, `import_check` says how (`unlike`). `profile_id` is used only for a profile that allows nothing with a resolution, an item with no profile, or one whose shipped Profile was renamed or removed here.
**Over:** one Profile for every item (what ran before); an input naming a Profile per source profile.
**Because:** a source can keep items on several profiles (4K only, 720p/1080p, any); one Profile would chase upgrades they never wanted. The shipped ones cover those shapes, and a person changes a Title's Profile afterwards.
**Revisit if:** sources use profiles none of the shipped ones is near, or people rename those, and want a Profile picked at import.

### An ended show is read as ended from Sonarr's status
**Chose:** Sonarr's series `status` decides that a show has ended. An ended show that asks only for new episodes, with no file here, is skipped (#2367).
**Over:** the show's status from Bowerbird's own metadata.
**Because:** an Import comes before Bowerbird looks the show up, so a new Title has no status yet. Once matched, Bowerbird's status alone decides whether a Want is Closed.
**Revisit if:** the two disagree on a real show, such as one Sonarr reads ended that came back.
