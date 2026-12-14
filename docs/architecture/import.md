# Import

### Radarr and Sonarr are read once, at setup, not followed
**Chose:** an Import (`import_check`, `import_run`, and the setup step after media paths) reads them once. Address and API key come in the call's input and live in memory for that call or run; no setting, table, Event or answer holds them. The keys are secret inputs (`writeOnly`).
**Over:** Takeover's `takeover.radarr`/`takeover.sonarr` settings with a key Secret, run any number of times as a plan and an apply.
**Because:** a product decision. Bowerbird replaces them, so the link matters once; a stored key is a secret kept for nothing.
**Revisit if:** people keep Radarr or Sonarr running beside Bowerbird for long and want their changes followed.

### A file counts where the source says it is, with no path mapping
**Chose:** a file is adopted only when the path Radarr or Sonarr reports lies under a Media path as Bowerbird sees it, and is on disk there. Others are counted and the first 20 listed (`outside`, `files_not_found`), never moved.
**Over:** path mappings, as `qbittorrent.path_mappings` has; moving or copying files into a Media path.
**Because:** both usually mount the library at the same paths (#101), and Bowerbird never moves what a library holds (#159 8.11).
**Revisit if:** a Radarr or Sonarr in another container mounts the library elsewhere, so every file shows as outside.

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

### Wanted is what the source monitors and has no file of
**Chose:** a monitored film without a file, or a show with a monitored episode without one (or that follows new seasons), gets a Want under the Profile its quality profile maps to; a Profile a person already gave the Title stands. A show's Want leaves out the episodes whose files lie outside every Media path, so a season held elsewhere is chosen by episode. Held with nothing missing, the Title takes the Profile; unmonitored and held, never upgrade.
**Over:** Takeover's rule that the Library decides what is missing.
**Because:** a file outside every Media path is still the person's (another disk, another mount); wanting it would fetch a second copy.
**Revisit if:** people ask for what lies outside to be fetched into a Media path.

### Each quality profile maps to the nearest built-in Profile
**Chose:** a source's quality profile maps by what it allows. SD allowed: `any`. Otherwise by the top resolution it aims at (the cutoff, when upgrades are on): 2160p with 1080p allowed is `4k-preferred`, 2160p alone `4k-bluray`, 1080p or lower `1080p`. Where the Profile takes something the source does not, or the other way round, `import_check` says how (`unlike`). Only a profile that allows nothing with a resolution, or an item with none, takes `profile_id`.
**Over:** one Profile for every item (what ran before); an input naming a Profile per source profile.
**Because:** a source can keep items on several profiles (4K only, 720p/1080p, any); one Profile would chase upgrades they never wanted. The built-ins cover those shapes, and a person changes a Title's Profile afterwards.
**Revisit if:** sources use profiles none of the built-ins is near, and people want a Config Profile picked at import.

### A run only adds
**Chose:** a Title with a Want, a Profile or never-upgrade keeps it; a path the Library has any row for, gone ones too, is left, unless a Title of other ids holds it (see 'The source's ids win over a scan's guess'); a Tag is added only where the Title has no row for it, so one a person removed stays removed; a removed Title is skipped, and so is anything without a TMDB, TVDB or IMDb id. Each skip keeps its reason (`skipped_by`, and per item in `import_get`).
**Over:** Takeover's re-run changing Wants and Profiles to match the source.
**Because:** after the import Bowerbird is the source of truth; running it again only finishes a run that stopped, or picks up what the source gained.
**Revisit if:** someone wants a second run to overwrite.

### The source's ids win over a scan's guess
**Chose:** before naming a Title, an item looks for the Titles that hold its files. One whose ids do not contradict the item's (most often none: the scan could not match it) takes the item's ids, and its name and year while unmatched, and it is matched by those ids. A file held by a Title with other ids moves to the item's Title, with one `title_changed` per Title it left; Parts left with no file go `skipped`, as when a file goes from disk.
**Over:** finding the Title by name and year alone, which made an empty second Title whenever the scan's folder name differed from the source's, and kept a scan's wrong match.
**Because:** Radarr and Sonarr know each file's film or show for certain; a scan only reads names. A Title holding the files is the one a person already sees.
**Revisit if:** the scan learns ids for certain too (`.nfo`), so a scan and an import can disagree with both sure.

### Each item commits alone; the run's state is in memory
**Chose:** one transaction per film or show, counts and the first files outside kept in memory (`import_get`), a Nudge every 10 items, one `import_finished` per run that changed something. A restart stops the run; running it again finishes it.
**Over:** one transaction for the whole run, or a stored run that resumes after a restart.
**Because:** a stored run would need the key stored, and a run that only adds needs no resume. Per item, the Library fills while the page watches and no write waits on a whole run.
**Revisit if:** runs at full size take long enough that a restart mid-run is common.

### Paced as services on the person's own network
**Chose:** 30 calls a second after a burst of 30, four shows read at once; a show costs two calls (episodes, episode files), one not monitored and holding nothing costs none.
**Over:** the 10 or 120 a minute Indexers and TMDB get.
**Because:** Sonarr answers per show, so a library of 150 shows would take minutes, past what a setup page or an agent waits for. Invariant 4 is about Indexers; each call here is a local database read.
**Revisit if:** a Sonarr on a small machine slows down or answers 429, or `import_check` on a large Sonarr (two calls per show, no progress shown) takes too long to wait for.

### Import before the first scan
**Chose:** setup's steps are Media paths, Import, First scan.
**Over:** scanning first.
**Because:** the import adopts what Radarr and Sonarr know with their ids; the scan then finds those files known and adopts the rest by name. The other way round, each such Title is matched by name first, at the metadata source's pace, some waiting for a pick.
**Revisit if:** the scan learns to read Radarr's and Sonarr's own files (`.nfo`) as well as the import does.
