# Naming

A media server finds a film by its folder and file name, and the next scan reads the same names back. A name written wrong makes Jellyfin or Plex show the wrong film, or makes a scan create a second title. Read this before you change a folder or file name Bowerbird writes (`naming.rs`, `folder_id.rs`). How a scan reads names is in [library.md](library.md#matching-a-file-to-a-title).

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../diagrams/naming-dark.svg">
  <img src="../diagrams/naming-light.svg" alt="How a placed file gets its path. If the title already has a folder in the media path, the file joins it. If not, Bowerbird makes a folder named Title (Year), with an id when another title of that name and year is listed first; a title without a year gets no folder and nothing is placed. The file name is then built from title, year or episode numbers, quality and HDR. A name that is too long has its title and episode list cut and ends in letters of its own.">
</picture>

A path has two parts. The folder is the title's own when it has one, and is made only when it has none. The file name always follows the formats of the setting `naming`. As shipped:

| Kind | Path below the media path |
|---|---|
| Film | `Title (Year)/Title (Year) [Quality][HDR].mkv` |
| Film in pieces | the same, with ` - cd1` or ` - part1` before the extension |
| Episode | `Title (Year)/Season 01/Title - S01E05 [Quality][HDR].mkv` |
| Episode, show tagged `daily` | `Title (Year)/Season 01/Title - 2024-02-18 - Episode Name Quality.mkv` |
| Episode, show tagged `anime` | `Title (Year)/Season 01/Title - S01E05 - Episode Name Quality.mkv` |

A missing value drops its brackets, or the separator before it. Characters that would add a folder or break an SMB share are replaced or dropped.

## Folders

### What exists keeps its folder; what Bowerbird makes has the year
**Chose:** a placed file joins the folder the title's live files already have in that media path: its part's, else its season's, else the show's, with our season folder. Only a folder Bowerbird makes is named by its format, which starts with `{title} ({year})`, and a title without a year gets none, so nothing is placed for it. The file is named by its format either way.
**Over:** placing every file at the path its format gives.
**Because:** never renaming or moving what exists also means not splitting a title across a person's folder and ours on an upgrade (BEHAVIORS.md 8.11). The year keeps remakes apart.
**Revisit if:** people want an operation that renames to the formats.

### A namesake's folder carries its id
**Chose:** when the metadata source lists another title of the same name and year first (`namesakes`), the folder Bowerbird makes ends in an id. A film gets ` [tmdbid-1]`. A show gets ` [tvdbid-1]`, or its TMDB id when it has no TVDB id. Either gets its IMDb id when it has nothing else. The place in that list is kept at the match, so the folder is decided when first made and later files join it. A title matched without a place gets the plain folder. A format that holds an id writes it for every title, and none is added.
**Over:** an id on every folder as shipped; searching the source when the folder is made.
**Because:** the plain name then means the source's first, as the scan reads it, so what Bowerbird writes reads back to the same title. Ids on every folder would differ from the plain names already on disk.
**Revisit if:** two titles still meet in one folder.

## File names

### Names are formats a person sets, held to what a scan reads back
**Chose:** formats under `naming`, text with values in braces (`name_format.rs`). There is no condition or option syntax: a missing value takes its brackets or the separator before it along. A save checks the shape of a format, never what the parser makes of a name: a folder starts with title and year, a film's file too, an episode's file holds its numbers (in a rule, its air date or its absolute number can stand for them), and a season's folder is one `season_folder` reads. One exception: a new rule by the absolute number alone, at a save or an import, is tried on a few names through the parser (`absolute_reads_back`). A new format names new folders and files only.
**Over:** names fixed in code; a check through the parser; renaming what is there.
**Because:** a library brought over keeps the look it has. Settings are checked at each start, so a check through the parser would let a change to the parser refuse a format saved long before, and Bowerbird would not start. `names_read_back_whatever_the_format` holds the shapes to the parser instead. Which bare numbers are read as absolute depends on too much of the name for a shape, and a save is not a start. The shipped formats are what Jellyfin and Plex expect.
**Revisit if:** a media server needs another layout.

### A rule names the files of the titles its tags match
**Chose:** `naming.rules` is an ordered list of kind, tag conditions and format, and the first that holds names the file. The conditions are an automation's (`Condition`, `RuleMatch::holds_by_tags`), held to the fact `tag`. Where none holds, `film_file` or `episode_file` names it: settings, not rules, so they cannot be removed. Rules for `daily` and `anime` ship as the field's default. A format with the air date and no episode number is passed over for a file of several episodes, a special and an episode without a date. One with the absolute number alone is passed over for each file whose name, once written, does not read back to its own numbers (`reads_absolutes`).
**Over:** a setting for each type of episode; a condition language of its own; a second format inside a rule for what its first cannot name.
**Because:** a tag already tells daily and anime shows apart, and a person can add a name for any other. A dated name finds one episode by its date, so on a file of two a scan would lose the second. An absolute number is a bare number, which one in a title or an episode's name can hide, so there the name itself is read.
**Revisit if:** a name must depend on something other than a tag.

### Naming writes the quality as one short word
**Chose:** the quality in a name is `Bluray-1080p`, `WEBDL-2160p` or `Remux-2160p`: the source, a dash and the resolution. HDR follows in brackets of its own, as in `[WEBDL-2160p][DV HDR10]`. Only HDR that is stated or measured is written, never HDR read from the source.
**Over:** our own snake_case words (`blu_ray`).
**Because:** files Bowerbird places sit beside files Radarr placed, and the parser reads both back to the same quality on a rescan. A scan that finds no HDR in the headers takes it from the name.
**Revisit if:** the parser stops reading these names.

### A multi-episode file names every episode
**Chose:**

| Episodes | Name |
|---|---|
| 5 and 6 | `S02E05-E06` |
| 5 to 8 | `S02E05-E08` |
| 1, 3 and 5 | `S02E01-E03-E05` |
| too many for the name | the first numbers and a count: `S02E01-E03-E05 +97 more` |

A scan reads a full name back to the same episodes. The rows hold every episode, so a scan of a recorded file reads none from its name. Files already on disk keep their names.
**Over:** `S02E05E06`; naming the first episode only; a range for a list with gaps.
**Because:** `S02E05-E06` is the form Plex documents, and Jellyfin reads it as a run from first to last. Plex does not list the packed `E05E06`. The first episode alone hides the others. A range over a gap claims episodes the file lacks.
**Revisit if:** a media server reads the run differently; a file holds episodes of two seasons (only the first season's numbers are written, since the file sits in its folder); or files with gaps turn up (Jellyfin reads `S02E01-E03-E05` as 1 to 5).

### A long title is cut, not the name around it
**Chose:** the names of episodes take only the room that is left. The title in a name is at most 140 bytes, and less when the rest needs the room, cut on a character boundary. Year, quality and extension stay whole. A cut file name ends in 12 letters hashed from the whole name (`[qkzmwhtbxofa]`), so two names alike up to the cut stay apart.
**Over:** cutting the whole name to fit; refusing to place.
**Because:** a file name holds 255 bytes, and the [placing name](file-safety.md#a-placing-file-is-named-for-its-job-and-a-scan-removes-one-left-behind) adds about 33, so a long or non-Latin title made `place` fail. The quality is what the parser reads back on a rescan. The hash is letters only, because the parser reads digits as numbers.
**Revisit if:** placing names stop adding a suffix, or a filesystem with a shorter limit is supported.
