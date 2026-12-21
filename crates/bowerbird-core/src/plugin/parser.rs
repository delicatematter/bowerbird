use std::path::Path;

use crate::parsed_release::ParsedRelease;
use crate::plugin::unchecked;
use crate::release::Release;

/// A release name in, facts out. Pure: no I/O, never fails; what a name does not say is
/// left `None`.
pub trait Parser: Send + Sync {
    /// A Release's name.
    fn parse(&self, name: &str) -> ParsedRelease;

    /// Judge a Release through here, so what its Tracker says of its languages counts.
    fn parse_release(&self, release: &Release) -> ParsedRelease {
        self.parse(&release.name)
            .listed_as(release.category_language, release.added_dub)
    }

    /// A file's name, or its path in the Library: it proves only the HDR it states.
    fn parse_file(&self, name: &str) -> ParsedRelease {
        let parsed = self.parse(name);
        ParsedRelease {
            quality: parsed.quality.as_file(unchecked(Path::new(name))),
            ..parsed
        }
    }
}
