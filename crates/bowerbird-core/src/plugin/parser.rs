use std::path::Path;

use crate::parsed_release::ParsedRelease;
use crate::plugin::unchecked;
use crate::release::Release;

/// A release name in, facts out. Pure: no I/O, never fails; what a name does not say is
/// left `None`.
pub trait Parser: Send + Sync {
    /// A Release's name.
    fn parse(&self, name: &str) -> ParsedRelease;

    /// Judge a Release through here, so its Category's language counts.
    fn parse_release(&self, release: &Release) -> ParsedRelease {
        self.parse(&release.name)
            .in_category(release.category_language)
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
