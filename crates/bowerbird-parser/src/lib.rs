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

use bowerbird_core::Kind;
use bowerbird_core::plugin::Parser;

/// The one place a Kind picks its Parser.
pub fn for_kind(kind: Kind) -> &'static dyn Parser {
    match kind {
        Kind::Film => &FilmParser,
        Kind::Series | Kind::DailyShow | Kind::Anime => &SeriesParser,
    }
}
