# Import

An import brings what Radarr and Sonarr hold into Bowerbird: their films and shows, the files on disk, and what they still look for. Read this before you change `bowerbird-compare/src/import/`. It runs over a library somebody already has, so a mistake here downloads things twice or undoes a person's choice.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../diagrams/import-dark.svg">
  <img src="../diagrams/import-light.svg" alt="One film or show from Radarr or Sonarr. With no id, or removed here before, it is skipped. Each of its files is sorted: on disk under a media path is adopted, missing on disk can be wanted, under no media path or on one not mounted is left alone and not wanted. The item then finds its title by ids, else by the files a title holds, else a new one. A monitored item gets a want or widens the one it has. A canceled want or a locked title stays as it is. A held item the source does not monitor is set Locked.">
</picture>

A run lists each source's films and shows, then takes them one at a time through the steps above. It only adds, so running it again is safe. Setup runs it once, in two parts: the titles on its first step, their files when its media paths are saved. In shadow the Compare poller runs it again and again ([compare.md](compare.md)).

## When it runs

### Radarr and Sonarr are read at setup or when asked; only shadow follows them
**Chose:** an import (setup, or `import_check` and `import_run` whenever you ask) reads them once. Address and API key come in the call's input and live in memory for that call or run. No table, event or answer holds them, and the keys are secret inputs (`writeOnly`). Setup's Import step stores the connection, so it shows after a reload what was connected: settings `compare`, the key a secret (`bowerbird-compare`). In shadow the Compare poller runs the import again over the stored connections: once each first answers, then every hour, and over what was added at each poll between.
**Over:** Takeover's `takeover.radarr`/`takeover.sonarr` settings with a key secret, run any number of times as a plan and an apply; storing the import's own key for every setup.
**Because:** Bowerbird replaces them, so the link matters only while an import runs, and setup can skip the step. An import outside setup stores no key: it would be a secret kept for nothing. Shadow runs beside them for a while and reads them every few minutes, so there the key is needed.
**Exception:** a site that comes through a connected Prowlarr can be moved to one of Bowerbird's own adapters after setup too, so a person can leave Prowlarr one site at a time ([indexers.md](indexers.md#a-site-moves-off-prowlarr-by-an-edit-of-its-tracker)).
**Revisit if:** people keep Radarr or Sonarr running beside Bowerbird for long outside shadow.

### Each shadow poll imports what was added since
**Chose:** between hourly runs, each Compare poll lists each source's films or shows and runs the import over those `added` at or after the last import began, less a minute. Nothing added starts no run.
**Over:** the hourly run alone; taking a film from their grab's history record.
**Because:** they search the moment something is added and grab within a minute, while the hourly run brought it after their file was in. An addition they have not grabbed gets its want, and is searched at once ([searching.md](searching.md#what-shadow-takes-over-after-setup-is-searched-at-once)). The list is one call per source, as the full run makes. The cost: `import_get` shows the small run as the last.
**Revisit if:** a large source's list is slow to answer every 15 minutes.

### Setup imports the titles first, and their files once the media paths are saved
**Chose:** Connect (`import_check`) reads only each source's lists: counts and quality profiles. The run after it reads everything. With no media path it makes only the titles, keeps the rest (`import_waiting`) and waits (`waits_for_path`). Its root folders fill in the media paths step. An `import_run` without an address then goes on from what was kept. What a scan finds that is no title waits on the Scan step ([library.md](library.md)).
**Over:** a check that reads every episode and looks for every file, which took minutes on a large library; the whole import before the media paths, with every file outside.
**Because:** a person sees that it works and sees their films and shows at once. A file counts only under a media path, and the sources already know the folders. What an import takes in leaves the list of what waits (`unmatched::settle_held`), whichever ends first.

### Setup's first scan does not wait for the import
**Chose:** a media path saved in setup is scanned at once, like any other ([library.md](library.md)).
**Over:** scanning only after the import, which spares each file Radarr or Sonarr knows a place on the list of what waits.
**Because:** adding a media path starts a scan everywhere else. Waiting left a library empty until its schedule ran.

### In setup, a run waits while a source's folder is not seen here
**Chose:** in setup a run reads every item first, then groups the files not found by the highest folder where none is found (`unseen::groups`). With such a folder it brings no file in until `import_rescan` answers each: the folder here, kept beside the root folders (`import_root_folder`, and `import_unseen_folder` for the place inside the media path), or none. It then goes on with what it read, so it needs no key again. `unseen::suggest` proposes a folder only on file sizes, never on names alone. The exact rule is in BEHAVIORS.md 8.7.
**Over:** a list to fix after the import; matching after each scan ends; a mapping setting kept after setup.
**Because:** before the first file, nothing has to be undone: no want for a held film. The wait is in the server, so an agent is held as a page is. Walking the disk does not depend on when a scan ends. After setup a run may be shadow's, with no one to ask, so it never waits.
**Cost:** setup's run holds every item in memory.
**Revisit if:** people move their disks after setup and ask for the same help.

### Setup offers their download client and trackers, without the keys
**Chose:** a run in setup also reads each source's `downloadclient` and `indexer` lists. It keeps the first qBittorrent, Transmission, Deluge or rTorrent and the Torznab indexers that are on (`import_offered`, one row per source), and `import_get` gives them as `offers` until setup ends. One that another shipped adapter reads goes in `direct` with that adapter and its address, for the person to add with its keys. Of a feed only the host is kept, because the rest may hold a key. Any other indexer goes in the offers' `left_out` with its reason, and so does one switched off in every source that has it, unless a Prowlarr gave it. Several numbered addresses on one host, or a name ending in `(Prowlarr)`, are one Prowlarr.
**Over:** importing them; storing a key where an older version sends one.
**Because:** both apps answer a password or key as `********`, so a person has to type it anyway. Their category is not offered: with it, Bowerbird would manage their downloads. Its name is kept, because its folder in the client is where the media paths of that app's root folders save, and neither gives a save path itself. For Transmission, which has no categories, it is the folder that app names, or else the category's name under the default folder.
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
**Chose:** one transaction per film or show, counts and the first files outside kept in memory (`import_get`), a nudge every 10 items, one `import.finished` per run that changed something. A restart stops the run; running it again finishes it. In setup it goes on by itself ([above](#setups-run-is-kept-in-the-store-once-it-has-read-its-sources)).
**Over:** one transaction for the whole run, or every run stored until it ends.
**Because:** a run that only adds needs no resume: shadow runs it again within the hour. Per item, the library fills while the page watches and no write waits on a whole run.
**Revisit if:** runs take long enough that a restart mid-run is common.

### Calls are paced as to a service on your own network
**Chose:** 30 calls a second after a burst of 30, four shows read at once. A show costs two calls (episodes, episode files). One not monitored and holding nothing costs none.
**Over:** the 10 or 120 a minute trackers and TMDB get.
**Because:** Sonarr answers per show, so at those rates a library of 150 shows would take minutes, longer than a setup page or an agent waits for. Invariant 4 is about indexers; each call here is a local database read.
**Revisit if:** a Sonarr on a small machine slows down or answers 429, or `import_check` on a large Sonarr (two calls per show, no progress shown) takes too long to wait for.

## Files

### A file counts where the source says it is, or at the same place under a root folder's media path
**Chose:** a file is adopted only when the path Radarr or Sonarr reports lies under a media path as Bowerbird sees it, and is on disk there. A file under a root folder a person named a media path for is looked for at the same place under that media path, and is taken from there when it is on disk. One that is not keeps its reported path, so it is outside and held, not missing: a wrong folder would else ask for a whole library again. Others are counted and the first 20 outside are listed (`outside`, `files_not_found`), never moved.
In setup a folder not seen is asked about ([above](#in-setup-a-run-waits-while-a-sources-folder-is-not-seen-here)).
**Over:** a setting for path mappings, as `qbittorrent.path_mappings` is; moving or copying files into a media path.
**Because:** both usually mount the library at the same paths, and Bowerbird never moves what a library holds (BEHAVIORS.md 8.11).
**Revisit if:** files a mapped root folder lacks should read missing, as those under a media path do.

### What the source knows of a file fills what the file does not say
**Chose:** each file takes from its `sceneName`, else the release it was grabbed as, and then from its quality (`source_quality`), only what its own name and headers leave open. Its grab becomes its `recognized` release and `grabbed_at`. The grab is found through the history: the import record names the file's id and its download, and the grab record of that download names the release, the indexer and the date. The indexer is matched to a tracker as Compare matches theirs, and stays empty when none or several fit. Every run does this for held files too.
**Over:** the file's name alone; a quality or a grab kept in fields of its own; asking each film's or show's history.
**Because:** a renamed file often says no source, so a remux read as unknown and a smaller encode could replace it. `recognized` is what tracker points and the title page read already. Two reads of the whole history cost a call per 1000 records.
**Limits:** `HDTV-*` and `SDTV` give only a resolution, since the source also uses them where it does not know. Their release group has no place of its own: it is in the release name. Seeding rules and cross-seeding go by a job's download, so an imported grab changes neither.
**Cost:** a run holds the grabs in memory. An error in the history leaves them out of that run.
**Revisit if:** a history is so long that an hourly run takes minutes.

### A file under a media path not mounted counts as held
**Chose:** before its items, a run asks `absent` of each media path, counting a file the source names there as recorded, so an empty folder is absent too. A file under an absent one is held: a show's want leaves out its episodes, as for a file outside, and a film held only there gets none. The run counts it (`files_absent`) and raises the scan's `scan_refused` warning; a scan that succeeds closes it.
**Over:** counting it not found, which wanted every held episode of a show again; refusing the whole run.
**Because:** an unmounted disk looks like one whose files were all deleted, and in active a want for them downloads the show a second time. The other media paths still import.
**Revisit if:** a media path is legitimately empty while Radarr or Sonarr name files in it. Until then such a media path opens the warning at each shadow import and a scan closes it, which is expected.

### A source's root folder picks its titles' media path
**Chose:** each film's and show's `rootFolderPath` is matched to a media path, which becomes the title's pick (`picked_media_path_id`) unless it has one, so a want goes where the source kept it. No tag is added. A folder named in `radarr_root_folders` or `sonarr_root_folders` takes the media path named there, and one at the path of a media path takes that one. With neither, tags and order choose. `import_check` lists each root folder with its count and media path.
**Over:** the media path's own tag; the folder's name as a tag (`/standup` → `standup`); a media path guessed from a similar path.
**Because:** a Radarr or Sonarr may sort by root folder and use no tags. A pick says where the source kept a title without inventing a tag the rules would then have to name. The folder's name is the source's word. `import_run` keeps the names its input gives in the table `import_root_folder`, so shadow's hourly run follows them.
**Revisit if:** sources' root folders stop lining up with media paths one to one.

## Titles

### The source's ids win over a scan's guess
**Chose:** before naming a title, an item looks for the titles that hold its files.
- **A title whose ids do not contradict the item's** takes the item's ids, and its name and year while unmatched. Most often it has none, because the scan could not match it. It is then matched by those ids.
- **A file held by a title with other ids,** or on other episodes of the same show than Sonarr names, moves to the parts the source names. One `title.file_matched` is logged per title it left, and one for the moves within the title.
- **A part left with no file** goes `skipped`, as when a file goes from disk. The want's widen then asks again for those in its scope.
- **A seasonless part left with no file** is deleted, unless a job, a refusal or an open warning names it. It was only the scan's reading of a bare number or air date, and the match would leave it a stray `skipped` episode.
- **A file a person adopted by hand** (`MediaFile::by_hand`) stays where they put it.

**Over:** finding the title by name and year alone. That made an empty second title whenever the scan's folder name differed from the source's, and kept a scan's wrong match.
**Because:** Radarr and Sonarr know each file's film or show for certain; a scan only reads names. A title holding the files is the one a person already sees. Scene numbering (anime and some other shows) names episodes differently from TheTVDB, which Sonarr maps to. Left on the scan's guess, the real episode read missing and was searched for, in shadow beside a copy Sonarr holds. A person's adoption is a decision, as a cancel is.
**Revisit if:** the scan learns ids for certain too (`.nfo`), so a scan and an import can disagree with both sure.

### A run only adds
**Chose:** what a person decided here stays (BEHAVIORS.md 8.7), and so does what is here already:
- A path the library has any row for, gone ones too, is left, unless a title of other ids holds it (see [The source's ids win over a scan's guess](#the-sources-ids-win-over-a-scans-guess)).
- A removed title is found by its ids or, for a scan's title with none, by the files it holds.
- An item without a TMDB, TVDB or IMDb id is skipped.

Each skip keeps its reason (`skipped_by`, and per item in `import_get`).
**Over:** Takeover's re-run changing wants and profiles to match the source.
**Because:** after the import Bowerbird is the source of truth. Running it again only finishes a run that stopped, or picks up what the source gained.
**Revisit if:** someone wants a second run to overwrite.

## Wants and profiles

### Every monitored item gets its one want
**Chose:** each monitored film or show gets its one want, whatever it holds (BEHAVIORS.md 8.7). Its scope is the seasons the source monitors whole, less those with a file outside every media path.

**Over:** a want only for what is missing, and a profile with no want for what is held.
**Because:** a held title with no want had nothing saying why it was or was not finished, and a done want blocked the import from asking for episodes outside its scope. A person's cancel is a decision about this title, as a chosen profile is. A file outside every media path is still the person's, and wanting it would fetch a second copy. A want a person narrowed without canceling widens back to what the source monitors: telling a narrowing from a scope that was never wider needs a record of who set it, which nothing keeps.
**Revisit if:** people ask for what lies outside to be fetched into a media path, want an import to undo a cancel, or complain a re-import undid their narrowing.

### A held item the source does not monitor is locked
**Chose:** a run sets a title locked, under the mapped profile and with no want, when it holds a file and the source monitors nothing of it. A held item the source monitors that gets no want takes the profile alone: its files are ones this run cannot see (not mounted, outside, not found), or its only monitored season is monitored in part. Once the source monitors a locked item, a run asks for it and leaves it locked.
**Because:** Locked only means no upgrades, so a title needs its profile like any other. A locked title with no profile, from an older build, stays as it is: nothing records who set it.

### Upgrades off at the source locks nothing
**Chose:** an item whose quality profile has upgrades off comes in as any other: its want under the mapped profile, not locked. Only what is monitored decides Locked.
**Over:** a switch for the whole import that locks them; Locked beside the mapped profile, following the source's switch at each run.
**Because:** Bowerbird looks only at monitored or not. An earlier import's Locked stays, since a person may have come to rely on it; Organize unlocks many at once.
**Revisit if:** people import and are surprised by the upgrades.

### Each quality profile maps to a profile by its name, and a person confirms it
**Chose:** a quality profile's name picks its profile, by the rule in BEHAVIORS.md 8.7. Setup shows each one with its count, and a person can change it before Import. An older install without these profiles takes `4k-web` for a 2160p one and `1080p-web` for a 1080p one.

- **Kept:** an `import_run` keeps the profiles its input names (`radarr_profiles`, `sonarr_profiles`) by source and name, in the table `import_profile`. A later run that names none takes them, so shadow's hourly run follows what was confirmed. Setup in shadow can go on without an import, and then calls it with `keep_only`, before it saves the addresses: shadow imports from its next poll on. A quality profile first seen by such a run takes its name's.
- **Fallback:** `profile_id` is used for an item with no quality profile, or where the profile was removed here.

**Over:** the nearest profile by the resolutions and cutoff the source allows; one profile for every item; a setting for the mapping.
**Because:** people name a quality profile for what they want from it, and what it allows is often wider. A wrong guess is changed in one place before anything comes in. The mapping belongs to an import and is asked for there, so it needs no place in Settings.
**Revisit if:** people change most of the suggested profiles.

### An ended show is read as ended from Sonarr's status
**Chose:** Sonarr's series `status` decides that a show has ended. An ended show that asks only for new episodes, with no file here, is skipped.
**Over:** the show's status from Bowerbird's own metadata.
**Because:** an import comes before Bowerbird looks the show up, so a new title has no status yet. Once matched, Bowerbird's status alone decides whether a want is closed.
**Revisit if:** the two disagree on a real show, such as one Sonarr reads ended that came back.

## Names

### Their names are offered as formats, and a person saves them
**Chose:** `import_check` reads `/api/v3/config/naming` and lists each name with the format it becomes under `naming` (`source_name.rs`), or a fixed reason. Setup saves the ticked ones through `settings_save`. A part with no value here is left out of the format and listed.
The names and the automations are kept in `import_found` alone, never beside the items an import waits with.
**Over:** the import saving them itself; keeping their syntax as ours.
**Because:** an import that runs again would undo what a person set. Two syntaxes would need two checks.
**Revisit if:** many formats come over with the same part missing.
