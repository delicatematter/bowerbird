use crate::parsed_release::ParsedRelease;
use crate::release::Release;

/// A release name in, facts out. Pure: no I/O, never fails; what a name does not say is
/// left `None`.
pub trait Parser: Send + Sync {
    fn parse(&self, name: &str) -> ParsedRelease;

    /// Judge a Release through here, so its Category's language counts.
    fn parse_release(&self, release: &Release) -> ParsedRelease {
        self.parse(&release.name)
            .in_category(release.category_language)
    }
}
