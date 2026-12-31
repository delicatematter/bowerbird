# Parser

The parser reads a release name or a file name and says only what the name says: title, year, episode, quality, group. Read this before you change it. Everything that chooses or places a file trusts these fields, so a guess here takes the wrong release or leaves an episode unsearched, and nothing later can tell it was a guess.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../diagrams/parser-dark.svg">
  <img src="../diagrams/parser-light.svg" alt="A name is split into words. The title ends at the year, the numbering or the first word that can only be a release tag. What follows is read as numbering and as tags. A part that reads one way fills its field. A part that reads two ways, or is not there, leaves its field empty. Rules and the matcher then decide what an empty field means.">
</picture>

There are two parsers: one for films, one for every show kind. A show name with no numbering is read as a film's. Both leave a field empty when the name is unclear, and the reader of the field decides what empty means.

## How a name is read

### Our own word scanner, not Radarr's regex tables
**Chose:** split the name into words and find where the title ends: at a year, or at the first word that can only be a release tag. Shows work the same way, with numbering as one more place the title can end. Quality does not go by words: small regexes search the whole name, and the last source tag wins, because a title comes first and can hold a word that looks like one.
**Over:** porting the patterns in Radarr's `Parser.cs` and `QualityParser.cs`.
**Because:** Radarr is GPL-3.0, so its code cannot be copied. Its patterns lean on lookbehind, which the `regex` crate lacks; `fancy-regex` would bring backtracking.
**Revisit if:** show names push the scanner into special cases faster than they add passes.

### The cases are fixtures with a list of known failures
**Chose:** test inputs and expected values are kept as TSV, written for the rule each one proves, under a made-up title. `names.tsv` checks every field of a name; the other files check one topic. One test fails on any change in which cases fail (`known_failures.tsv`, each group with its reason).
**Over:** a minimum pass rate.
**Because:** with a minimum, one fix can hide a regression. The list shows each one, and must shrink as fixes land.

## Unclear stays empty

### An unknown source stays unknown
**Chose:** `Quality.source` is `None` when the name names no source.
**Over:** Radarr's guesses: a source from the file extension (`.avi` is TV, `.mkv` is WEB-DL), and TV for any name with only a resolution.
**Because:** a rule can treat unknown as it likes. A guess hides that there was nothing to go on.
**Revisit if:** profiles keep needing a guessed source to rank releases.

### Unclear numbering is no numbering
**Chose:** these name no episode or season pack:

| In the name | Read as |
| --- | --- |
| `04-07-2019`, a date that reads two ways | no air date |
| `S02 Part 1`, `Vol.2` | a partial season: `season_part` is set, and it is no season pack |
| a lone `OVA` or `Special` | season 0 and nothing else |
| `- 01 - OVA`, `EP01 OVA` | season 0, and a number that no episode is matched by (`matchable_absolutes`) |
| `OVA - 01` | season 0, with the `01` left in the words after it |
| `S02 OVA - 01` | extras |
| `01-12 + OVA`, `01-12+OVA` | episodes 1 to 12: a word added to a range names what comes beside it |

**Over:** guessing that the day comes first; reading partial seasons and lone specials as whole-season packs; taking an OVA's number for the episode or the special of that number.
**Because:** a wrong air date takes the wrong part. A release taken for a whole season leaves its other parts unsearched. The name does not say which parts a `Part 1` holds, so it matches none until its files are read. An OVA's number counts the show's OVAs. No source says which special that is, so any reading of it is a guess, and most guesses are another episode.
**Revisit if:** partial seasons are common enough to be taken and matched by their files, or a source numbers a show's OVAs.

## Show numbering

### Numbering is flat fields, not one form per name
**Chose:** `seasons`, `numbers`, `absolute_numbers` and `air_date` on `ParsedRelease`, all empty for a film. A season pack has a season and names no episode (`is_season_pack`). One `ShowParser` serves every show kind.
**Over:** an enum of forms (episodes, pack, daily, absolute); a parser per kind.
**Because:** names mix forms: `S01E05 - 005` is both standard and absolute. The matcher sees everything the name says and picks what its kind trusts, though a season and number win. Sonarr keeps only the absolute number there; keeping both is on purpose.
**Revisit if:** two kinds need opposite readings of one name, such as `Show EP11` as episode 11 of season 1 or as absolute number 11.

### `01e18` counts in a file's name, not in a release's
**Chose:** `parse_file` reads two digits, `e` and two or three digits as season and episode, unless the name also has `S01E18` or `1x18`. `parse` does not, so a release named so is not taken.
**Over:** reading it in both; reading it only inside a season pack; `1e5` too.
**Because:** packs hold files named so, and the episode stayed missing with its file downloaded. A downloaded file is placed only where its season and episode are wanted. A release's name decides what is downloaded, and none was seen named so. A UUID's groups look like `12e4`, so shorter numbers stay unread.
**Revisit if:** trackers list releases named so.

### `Season 1/01-Beginnings` is read by the matcher, from the whole download
**Chose:** in a download, the season folder and a leading two-digit number name the episode, only in a folder that also has a `01`. They win over any number later in the name, unless that is `S01E18`, `1x18` or an air date.
**Over:** the parser reading the path; checking the number against the show's name.
**Because:** the parser sees one name, and only the folder's other files tell an episode's number from a show's (`24 - Pilot`) or from one that runs on from the season before (`Season 2/08`). Later numbers belong to the episode's title: `06-Finale Part 2`.
**Revisit if:** packs without their first episode are refused for this.

### Anime's `S2 - 04` is season 2, episode 4
**Chose:** a plain season, then a dashed or bracketed number, gives that episode, whatever the title's numbering: `Show S2 - 04`, `Show - S02 - 04`, `Show S2 [04]`. A bare number of three digits or more after the season (`Show S19 873`) stays an absolute number, and `S19` stays in the title.
**Over:** Sonarr's reading: `S2` in the title, and absolute number 4.
**Because:** the matcher places an anime file by its absolute number. Sonarr's reading would put season 2's fourth episode on the show's fourth episode overall.
**Revisit if:** groups number `S2 - 16` counting across seasons, so files miss their parts.

### A show's bare trailing year is at most next year
**Chose:** a four-digit number that ends a show's name is its year only up to next year, by the clock. In brackets it is always a year: `Glass City (2099)`.
**Over:** any number from 1800 to 2099; a fixed latest year.
**Because:** "Glass City 2099" lost its 2099 as a year and found nothing. A show is listed before it airs, so next year still counts. A fixed year would go stale.
**Revisit if:** a source lists shows more than a year ahead.
