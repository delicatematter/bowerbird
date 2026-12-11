//! Parsers: release names into `ParsedRelease`. The film and series parsers share the field
//! parsers (quality, group, language) and differ in title and numbering.

mod edition;
mod film;
mod group;
mod language;
mod name;
mod quality;
mod release_parse;
mod series;

pub use film::FilmParser;
pub use release_parse::{ReleaseParse, ReleaseParseInput, register};
pub use series::SeriesParser;
