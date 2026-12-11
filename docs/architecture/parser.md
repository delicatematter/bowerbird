# Parser

### Our own word scanner, not Radarr's regex tables
**Chose:** split the name into words and find where the title ends (a year run or the first word that can only be a release tag); small regexes for single fields.
**Over:** porting Radarr's `Parser.cs` and `QualityParser.cs` patterns.
**Because:** Radarr is GPL-3.0, so its code cannot be copied; its patterns lean on lookbehind, which the `regex` crate lacks (`fancy-regex` would bring backtracking).
**Revisit if:** series names push the scanner into special cases faster than they add passes. The series parser follows the same approach.

### Unknown source stays unknown
**Chose:** `Quality.source` is `None` when the name names no source.
**Over:** Radarr's guesses: source from the file extension (`.avi` is TV, `.mkv` WEB-DL), and TV for any name with only a resolution.
**Because:** a Rule can treat unknown as it likes; a guess hides that there was nothing to go on. These are the only film cases we fail on purpose (`known_failures.tsv`).
**Revisit if:** Profiles keep needing a guessed source to rank Releases.

### Show numbering as flat fields on the Parsed release
**Chose:** `seasons`, `numbers`, `absolute_numbers` and `air_date` on `ParsedRelease`, empty for a film; a season pack is seasons with no Part named (`is_season_pack`). One `SeriesParser` for every show Kind.
**Over:** a numbering enum (episodes, pack, daily, absolute), or one parser per Kind.
**Because:** names mix forms (`S01E05 - 005` is both standard and absolute), so the Matcher should see everything the name says and pick what its Kind trusts. Sonarr keeps only the absolute number there; we keep both on purpose.
**Revisit if:** a Kind needs a reading that contradicts another's on the same name, e.g. `Show EP11` as Part 11 of season 1 rather than absolute 11.

### Unclear numbering is no numbering
**Chose:** a date that reads two ways (`04-07-2019`) gives no air date; a partial season (`S02 Part 1`, `Vol.2`) keeps its `season_part` and is not a season pack, nor is a lone `OVA` or `Special` (season 0, nothing else).
**Over:** guessing day-first; reading partial seasons and lone specials as whole-season packs.
**Because:** a wrong air date grabs the wrong Part, and a Release taken to cover a whole season leaves its other Parts unsearched. The name does not say which Parts a `Part 1` holds, so it matches none until its files are read.
**Revisit if:** partial seasons are common enough that a Profile wants them grabbed and matched by their files.

### The cases as fixtures with a known-failures list
**Chose:** test inputs and expected values as TSV, run by one test that fails on any change in which cases fail.
**Over:** a pass-rate floor.
**Because:** a floor lets one fix hide a regression; the list makes each one visible and must shrink as fixes land.
