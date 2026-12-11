//! Parsers: release names into `ParsedRelease`. Films for now; series parsers reuse the field
//! parsers (quality, group, language, edition) and add their own title and numbering.

mod edition;
mod film;
mod group;
mod language;
mod name;
mod quality;
mod release_parse;

pub use film::FilmParser;
pub use release_parse::{ReleaseParse, ReleaseParseInput, register};
