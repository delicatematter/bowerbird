# Import

An Import brings what Radarr and Sonarr hold into Bowerbird: their films and shows, the files on disk, and what they still look for. Read this before you change `bowerbird-compare/src/import/`. It runs over a library somebody already has, so a mistake here downloads things twice or undoes a person's choice.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../diagrams/import-dark.svg">
  <img src="../diagrams/import-light.svg" alt="One film or show from Radarr or Sonarr. With no id, or removed here before, it is skipped. Each of its files is sorted: on disk under a Media path is adopted, missing on disk can be wanted, under no Media path or on one not mounted is left alone and not wanted. The item then finds its Title by ids, else by the files a Title holds, else a new one. A monitored item gets a Want or widens the one it has. A canceled Want or a Locked Title stays as it is. A held item the source does not monitor is set Locked.">
</picture>

A run lists each source's films and shows, then takes them one at a time through the steps above. It only adds, so running it again is safe. Setup runs it once, in two parts: the Titles on its first step, their files when its Media paths are saved. In Shadow the Compare poller runs it again and again ([compare.md](compare.md)).

## When it runs

### Radarr and Sonarr are read at setup or when asked; only Shadow follows them
**Chose:** an Import (setup, or `import_check` and `import_run` whenever you ask) reads them once. Address and API key come in the call's input and live in memory for that call or run. No table, Event or answer holds them, and the keys are secret inputs (`writeOnly`). Setup's Import step stores the connection, so it shows after a reload what was connected: settings `compare`, the key a Secret (`bowerbird-compare`). In Shadow the Compare poller runs the Import again over the stored connections: once each first answers, then every hour, and over what was added at each poll between.
**Over:** Takeover's `takeover.radarr`/`takeover.sonarr` settings with a key Secret, run any number of times as a plan and an apply; storing the Import's own key for every setup.
**Because:** Bowerbird replaces them, so the link matters only while an Import runs, and setup can skip the step. An Import outside setup stores no key: it would be a secret kept for nothing. Shadow runs beside them for a while and reads them every few minutes, so there the key is needed.
**Revisit if:** people keep Radarr or Sonarr running beside Bowerbird for long outside Shadow.

### Each Shadow poll imports what was added since
**Chose:** between hourly runs, each Compare poll lists each source's films or shows and runs the Import over those `added` at or after the last import began, less a minute. Nothing added starts no run.
**Over:** the hourly run alone; taking a film from their grab's history record.
**Because:** they search the moment something is added and grab within a minute, while the hourly run brought it after their file was in. An addition they have not grabbed still gets its Want, so a Feed's Release for it is taken as early. An Import starts no search ([searching.md](searching.md#what-an-import-or-a-scan-finds-missing-starts-no-search)). The list is one call per source, as the full run makes. The cost: `import_get` shows the small run as the last.
**Revisit if:** a large source's list is slow to answer every 15 minutes.

### Setup imports the Titles first, and their files once the Media paths are saved
**Chose:** Connect (`import_check`) reads only each source's lists: counts and quality profiles. The run after it reads everything. With no Media path it makes only the Titles, keeps the rest (`import_waiting`) and waits (`waits_for_path`). Its root folders fill in the Media paths step. An `import_run` without an address then goes on from what was kept. What a scan finds that is no Title waits on the Scan step ([library.md](library.md)).
**Over:** a check that reads every episode and looks for every file, which took minutes on a large library; the whole Import before the Media paths, with every file outside.
**Because:** a person sees that it works and sees their films and shows at once. A file counts only under a Media path, and the sources already know the folders. What an Import takes in leaves the list of what waits (`unmatched::settle_held`), whichever ends first.

### Setup's first scan does not wait for the Import
**Chose:** a Media path saved in setup is scanned at once, like any other ([library.md](library.md)).
**Over:** scanning only after the Import, which spares each file Radarr or Sonarr knows a place on the list of what waits.
**Because:** adding a Media path starts a scan everywhere else. Waiting left a Library empty until its Schedule ran.

### In setup, a run waits while a source's folder is not seen here
**Chose:** in setup a run reads every item first, then groups the files not found by the highest folder where none is found (`unseen::groups`). With such a folder it brings no file in until `import_rescan` answers each: the folder here, kept beside the root folders (`import_root_folder`, and `import_unseen_folder` for the place inside the Media path), or none. It then goes on with what it read, so it needs no key again. `unseen::suggest` proposes a folder only on file sizes, never on names alone. The exact rule is in BEHAVIORS.md 8.7.
**Over:** a list to fix after the import; matching after each scan ends; a mapping setting kept after setup.
**Because:** before the first file, nothing has to be undone: no Want for a held film. The wait is in the server, so an agent is held as a page is. Walking the disk does not depend on when a scan ends. After setup a run may be Shadow's, with no one to ask, so it never waits.
**Cost:** setup's run holds every item in memory.
**Revisit if:** people move their disks after setup and ask for the same help.

### Setup offers their download client and Trackers, without the keys
**Chose:** a run in setup also reads each source's `downloadclient` and `indexer` lists. It keeps the first qBittorrent, Transmission, Deluge or rTorrent and the Torznab indexers that are on (`import_offered`, one row per source), and `import_get` gives them as `offers` until setup ends. Several numbered addresses on one host, or a name ending in `(Prowlarr)`, are one Prowlarr.
**Over:** importing them; storing a key where an older version sends one.
**Because:** both apps answer a password or key as `********`, so a person has to type it anyway. Their category is not offered: with it, Bowerbird would manage their downloads. Its name is kept, because its folder in the client is where the Media paths of that app's root folders save, and neither gives a save path itself. For Transmission, which has no categories, it is the folder that app names, or else the category's name under the default folder.
**Cost:** two more calls per source. When one fails, nothing is offered from that source and the import goes on.
**Revisit if:** they give the keys to a client they trust.

### Setup offers their lists, each with a tick
Which come in, which are off and why one refuses: [lists.md](lists.md#lists-from-radarr-and-sonarr).

### Setup's run is kept in the store once it has read its sources
**Chose:** a run in setup writes what it read (`import_waiting`, and `import_waiting_item` with a row per film or show) before it looks on disk, and deletes it when all of it is in. A start goes on with it (`Importer::resume`): it looks on disk again, then waits or brings the rest in. What a person typed and has not confirmed stays in the page.
**Over:** asking for the addresses and keys again; keeping the keys; keeping the folders found, which the disk may contradict by then.
**Because:** a restart is routine, and the person has answered already. The items hold no key.
What was read is counted per source in `import_found`, which stays after the run, so the step shows it again.
**Cost:** a restart before the sources are read stops the run, as after setup.
**Revisit if:** an import after setup has to go on after a restart too.

### Each item commits alone; the run's state is in memory
**Chose:** one transaction per film or show, counts and the first files outside kept in memory (`import_get`), a Nudge every 10 items, one `import.finished` per run that changed something. A restart stops the run; running it again finishes it. In setup it goes on by itself ([above](#setups-run-is-kept-in-the-store-once-it-has-read-its-sources)).
**Over:** one transaction for the whole run, or every run stored until it ends.
**Because:** a run that only adds needs no resume: Shadow runs it again within the hour. Per item, the Library fills while the page watches and no write waits on a whole run.
**Revisit if:** runs take long enough that a restart mid-run is common.

### Calls are paced as to a service on your own network
**Chose:** 30 calls a second after a burst of 30, four shows read at once. A show costs two calls (episodes, episode files). One not monitored and holding nothing costs none.
**Over:** the 10 or 120 a minute Trackers and TMDB get.
**Because:** Sonarr answers per show, so at those rates a library of 150 shows would take minutes, longer than a setup page or an agent waits for. Invariant 4 is about Indexers; each call here is a local database read.
**Revisit if:** a Sonarr on a small machine slows down or answers 429, or `import_check` on a large Sonarr (two calls per show, no progress shown) takes too long to wait for.

## Files

### A file counts where the source says it is, or at the same place under a root folder's Media path
**Chose:** a file is adopted only when the path Radarr or Sonarr reports lies under a Media path as Bowerbird sees it, and is on disk there. A file under a root folder a person named a Media path for is looked for at the same place under that Media path, and is taken from there when it is on disk. One that is not keeps its reported path, so it is outside and held, not missing: a wrong folder would else ask for a whole library again. Others are counted and the first 20 outside are listed (`outside`, `files_not_found`), never moved.
In setup a folder not seen is asked about ([above](#in-setup-a-run-waits-while-a-sources-folder-is-not-seen-here)).
**Over:** a setting for path mappings, as `qbittorrent.path_mappings` is; moving or copying files into a Media path.
**Because:** both usually mount the library at the same paths, and Bowerbird never moves what a library holds (BEHAVIORS.md 8.11).
**Revisit if:** files a mapped root folder lacks should read missing, as those under a Media path do.

### What the source knows of a file fills what the file does not say
**Chose:** each file takes from its `sceneName`, else the Release it was grabbed as, and then from its quality (`source_quality`), only what its own name and headers leave open. Its grab becomes its `recognized` Release and `grabbed_at`. The grab is found through the history: the import record names the file's id and its download, and the grab record of that download names the Release, the indexer and the date. The indexer is matched to a Tracker as Compare matches theirs, and stays empty when none or several fit. Every run does this for held files too.
**Over:** the file's name alone; a quality or a grab kept in fields of its own; asking each film's or show's history.
**Because:** a renamed file often says no source, so a remux read as unknown and a smaller encode could replace it. `recognized` is what Tracker points and the Title page read already. Two reads of the whole history cost a call per 1000 records.
**Limits:** `HDTV-*` and `SDTV` give only a resolution, since the source also uses them where it does not know. Their Release group has no place of its own: it is in the Release name. Seeding rules and cross-seeding go by a Job's download, so an imported grab changes neither.
**Cost:** a run holds the grabs in memory. An error in the history leaves them out of that run.
**Revisit if:** a history is so long that an hourly run takes minutes.

### A file under a Media path not mounted counts as held
**Chose:** before its items, a run asks `absent` of each Media path, counting a file the source names there as recorded, so an empty folder is absent too. A file under an absent one is held: a show's Want leaves out its episodes, as for a file outside, and a film held only there gets none. The run counts it (`files_absent`) and raises the scan's `scan_refused` Warning; a scan that succeeds closes it.
**Over:** counting it not found, which wanted every held episode of a show again; refusing the whole run.
**Because:** an unmounted disk looks like one whose files were all deleted, and in Active a Want for them downloads the show a second time. The other Media paths still import.
**Revisit if:** a Media path is legitimately empty while Radarr or Sonarr name files in it. Until then such a Media path opens the Warning at each Shadow Import and a scan closes it, which is expected.

### A source's root folder picks its Titles' Media path
**Chose:** each film's and show's `rootFolderPath` is matched to a Media path, which becomes the Title's pick (`picked_media_path_id`) unless it has one, so a Want goes where the source kept it. No Tag is added. `import_check` lists each root folder with its count and Media path.

| Root folder | Media path |
| --- | --- |
| named in `radarr_root_folders` or `sonarr_root_folders` | the one named, wherever it is |
| at the path of a Media path (a trailing `/` aside) | that Media path |
| neither | none, listed so: Tags and order choose |

**Over:** the Tag the Media path held (`holds`, since removed); the folder's name as a Tag (`/standup` → `standup`); a Media path guessed from a similar path.
**Because:** a Radarr or Sonarr may sort by root folder and use no tags. A pick says where the source kept a Title without inventing a Tag the rules would then have to name. The folder's name is the source's word. `import_run` keeps the names its input gives in the table `import_root_folder`, so Shadow's hourly run follows them.
**Revisit if:** sources' root folders stop lining up with Media paths one to one.

## Titles

### The source's ids win over a scan's guess
**Chose:** before naming a Title, an item looks for the Titles that hold its files.
- **A Title whose ids do not contradict the item's** takes the item's ids, and its name and year while unmatched. Most often it has none, because the scan could not match it. It is then matched by those ids.
- **A file held by a Title with other ids,** or on other episodes of the same show than Sonarr names, moves to the Parts the source names. One `title.file_matched` is logged per Title it left, and one for the moves within the Title.
- **A Part left with no file** goes `skipped`, as when a file goes from disk. The Want's widen then asks again for those in its Scope.
- **A seasonless Part left with no file** is deleted, unless a Job, a refusal or an open Warning names it. It was only the scan's reading of a bare number or air date, and the match would leave it a stray `skipped` episode.
- **A file a person adopted by hand** (`MediaFile::by_hand`) stays where they put it.

**Over:** finding the Title by name and year alone. That made an empty second Title whenever the scan's folder name differed from the source's, and kept a scan's wrong match.
**Because:** Radarr and Sonarr know each file's film or show for certain; a scan only reads names. A Title holding the files is the one a person already sees. Scene numbering (anime and some other shows) names episodes differently from TheTVDB, which Sonarr maps to. Left on the scan's guess, the real episode read missing and was searched for, in Shadow beside a copy Sonarr holds. A person's adoption is a decision, as a cancel is.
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
- A file not on disk under a mounted Media path is missing, not held: a monitored film of it is wanted, as an episode is.

**Over:** a Want only for what is missing, and a Profile with no Want for what is held (what ran before one Want per Title).
**Because:** a held Title with no Want had nothing saying why it was or was not finished, and a done Want blocked the import from asking for episodes outside its Scope. A person's cancel is a decision about this Title, as a chosen Profile is. A file outside every Media path is still the person's, and wanting it would fetch a second copy. A Want a person narrowed without canceling widens back to what the source monitors: telling a narrowing from a Scope that was never wider needs a record of who set it, which nothing keeps.
**Revisit if:** people ask for what lies outside to be fetched into a Media path, want an import to undo a cancel, or complain a re-import undid their narrowing.

### A held item the source does not monitor is Locked
**Chose:** a run sets a Title Locked, under the mapped Profile and with no Want, when it holds a file and the source monitors nothing of it. A held item the source monitors that gets no Want takes the Profile alone: its files are ones this run cannot see (not mounted, outside, not found), or its only monitored season is monitored in part. Once the source monitors a Locked item, a run asks for it and leaves it Locked.
**Because:** Locked only means no upgrades, so a Title needs its Profile like any other. A Locked Title with no Profile, from an older build, stays as it is: nothing records who set it.

### Upgrades off at the source locks nothing
**Chose:** an item whose quality profile has upgrades off comes in as any other: its Want under the mapped Profile, not Locked. Only what is monitored decides Locked. A Locked an earlier Import set for it stays.
**Over:** a switch for the whole import that locks them; Locked beside the mapped Profile, following the source's switch at each run.
**Because:** Bowerbird looks only at monitored or not. An earlier Import's Locked stays, since a person may have come to rely on it; Organize unlocks many at once.
**Revisit if:** people import and are surprised by the upgrades.

### Each quality profile maps to a Profile by its name, and a person confirms it
**Chose:** a quality profile's name picks its Profile. Setup shows each one with its count, and a person can change it before Import.

| The name says | Profile | Older install |
|---|---|---|
| 4K: `2160`, `4K`, `UHD` or `Ultra HD` | `2160p-compressed` | `4k-web` |
| 4K, and a disc: `Bluray`, `disc` or `remux` | `2160p-lossless` | `4k-web` |
| `1080`, and a disc | `1080p-lossless` | `1080p-web` |
| no resolution, and `remux` | `2160p-lossless` | `4k-web` |
| no resolution, and `Bluray` or `disc` without `remux` | `2160p-compressed` | `4k-web` |
| anything else | `1080p-compressed` | `1080p-web` |

`HD` and `SD` count as a resolution.

- **Kept:** an `import_run` keeps the Profiles its input names (`radarr_profiles`, `sonarr_profiles`) by source and name, in the table `import_profile`. A later run that names none takes them, so Shadow's hourly run follows what was confirmed. Setup in Shadow can go on without an import, and then calls it with `keep_only`, before it saves the addresses: Shadow imports from its next poll on. A quality profile first seen by such a run takes its name's.
- **Fallback:** `profile_id` is used for an item with no quality profile, or where the Profile was removed here.

**Over:** the nearest Profile by the resolutions and cutoff the source allows; one Profile for every item; a setting for the mapping.
**Because:** people name a quality profile for what they want from it, and what it allows is often wider. A wrong guess is changed in one place before anything comes in. The mapping belongs to an import and is asked for there, so it needs no place in Settings.
**Revisit if:** people change most of the suggested Profiles.

### An ended show is read as ended from Sonarr's status
**Chose:** Sonarr's series `status` decides that a show has ended. An ended show that asks only for new episodes, with no file here, is skipped.
**Over:** the show's status from Bowerbird's own metadata.
**Because:** an Import comes before Bowerbird looks the show up, so a new Title has no status yet. Once matched, Bowerbird's status alone decides whether a Want is Closed.
**Revisit if:** the two disagree on a real show, such as one Sonarr reads ended that came back.

## Names

### Their names are offered as formats, and a person saves them
**Chose:** `import_check` reads `/api/v3/config/naming` and lists each name with the format it becomes under `naming` (`source_name.rs`), or a fixed reason. Setup saves the ticked ones through `settings_save`. A part with no value here is left out of the format and listed.

| Theirs | Here |
|---|---|
| Title, clean title, title with its article last, title without year | `{title}` |
| Title with its year | `{title} ({year})` |
| Release year, year | `{year}` |
| Full quality | `{quality} {revision}` |
| Quality title; proper | `{quality}`; `{revision}` |
| Dynamic range | `{hdr}` |
| Video codec, audio codec, both | `{codec}`, `{audio}`, `{codec} {audio}` |
| Edition, release group | `{edition}`, `{group}` |
| Season with two digits, with one | `{season}`, `{season_short}` |
| Episode, absolute number, air date, episode title | `{episode}`, `{absolute}`, `{air_date}`, `{episode_name}` |
| An id or edition in a media server's form | `{id}`, `{plex_id}`, `{plex_edition}` |

The daily and anime formats go into the `naming.rules` rule for that Tag, or a new first rule where it is gone. An id of another service (`{imdb-…}`) becomes ours and is listed in `other_ids`. What no setting changes here, a colon, another forbidden character and the numbers of several episodes, is listed with what Bowerbird writes (`fixed`) where the source writes it otherwise. The names and the Automations are kept in `import_found` alone, never beside the items an import waits with.

**Over:** the import saving them itself; keeping their syntax as ours.
**Because:** an import that runs again would undo what a person set. Two syntaxes would need two checks.
**Revisit if:** many formats come over with the same part missing.
