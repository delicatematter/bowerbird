# Parser

### Our own word scanner, not Radarr's regex tables
**Chose:** split the name into words and find where the title ends (a year run or the first word that can only be a release tag); small regexes for single fields.
**Over:** porting Radarr's `Parser.cs` and `QualityParser.cs` patterns.
**Because:** Radarr is GPL-3.0, so its code cannot be copied; its patterns lean on lookbehind, which the `regex` crate lacks (`fancy-regex` would bring backtracking).
**Revisit if:** series names push the scanner into special cases faster than they add passes.

### Unknown source stays unknown
**Chose:** `Quality.source` is `None` when the name names no source.
**Over:** Radarr's guesses: source from the file extension (`.avi` is TV, `.mkv` WEB-DL), and TV for any name with only a resolution.
**Because:** a Rule can treat unknown as it likes; a guess hides that there was nothing to go on. These are the only film cases we fail on purpose (`known_failures.tsv`).
**Revisit if:** Profiles keep needing a guessed source to rank Releases.

### The cases as fixtures with a known-failures list
**Chose:** test inputs and expected values as TSV, run by one test that fails on any change in which cases fail.
**Over:** a pass-rate floor.
**Because:** a floor lets one fix hide a regression; the list makes each one visible and must shrink as fixes land.
