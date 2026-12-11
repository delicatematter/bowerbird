use crate::parsed_release::ParsedRelease;

/// The Parser plugin point: a release name in, facts out. Pure: no I/O, never fails; what a name
/// does not say is left `None`.
pub trait Parser: Send + Sync {
    fn parse(&self, name: &str) -> ParsedRelease;
}
