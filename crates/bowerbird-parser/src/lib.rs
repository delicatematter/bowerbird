//! Parser plugin point: release names into `ParsedRelease`. Films for now; series parsers reuse
//! the field parsers (quality, group, language, edition) and add their own title and numbering.

mod edition;
mod film;
mod group;
mod language;
mod name;
mod parsed_release;
mod parser;
mod quality;
mod release_parse;

pub use film::FilmParser;
pub use language::Language;
pub use parsed_release::{
    Codec, HardcodedSubs, Modifier, ParsedRelease, Quality, Resolution, Revision, Source,
};
pub use parser::Parser;
pub use release_parse::{ReleaseParse, ReleaseParseInput, register};
