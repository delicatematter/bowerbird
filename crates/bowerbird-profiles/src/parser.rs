//! Parsers: release names into `ParsedRelease`. The film and series parsers share the field
//! parsers (quality, group, language) and differ in title and numbering.

mod edition;
mod film;
mod group;
mod language;
mod name;
mod quality;
mod release_parse;
mod show;

pub use film::FilmParser;
pub use release_parse::{ReleaseParse, ReleaseParseInput, register};
pub use show::ShowParser;

use bowerbird_core::Kind;
use bowerbird_core::plugin::Parser;

/// The years a release name's number may be: an air date's, and a Year season's.
pub const YEARS: std::ops::Range<u32> = 1900..2100;

/// The one place a Kind picks its Parser.
pub fn for_kind(kind: Kind) -> &'static dyn Parser {
    match kind {
        Kind::Film => &FilmParser,
        Kind::Show => &ShowParser,
    }
}
