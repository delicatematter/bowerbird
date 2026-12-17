//! Every search of a Metadata source by a Title's name goes through [`search`].

use bowerbird_core::plugin::{MetadataSource, TitleMetadata, TitleQuery};
use bowerbird_core::{ErrorKind, OperationError};

/// Where a long name is cut for its one retry. "and" and "&" stay: they join names
/// ("Salt & Pepper"), where a cut finds another show.
const JOINS: [&str; 3] = [" with ", ": ", " - "];

/// What `source` finds for `query`. A name it finds nothing for is asked once more, cut
/// before its first [`JOINS`] (#2023): a source can miss a long name whole that it finds
/// by its start. Callers rank the answers against the whole name, so one named exactly
/// that is still an exact fit, and anything else is no better than before.
///
/// A blank name finds nothing with no call, and a year not of 4 digits is left off (#2318):
/// the relay refuses both, so every source answers them alike.
pub(crate) async fn search(
    source: &dyn MetadataSource,
    query: &TitleQuery,
) -> Result<Vec<TitleMetadata>, OperationError> {
    if query.name.trim().is_empty() {
        return Ok(Vec::new());
    }
    let query = &TitleQuery {
        year: query.year.filter(|year| (1000..=9999).contains(year)),
        ..query.clone()
    };
    let found = source.search(query).await;
    let nothing = match &found {
        Ok(found) => found.is_empty(),
        Err(error) => error.kind == ErrorKind::NotFound,
    };
    let Some(name) = shorter(&query.name).filter(|_| nothing) else {
        return found;
    };
    let retry = TitleQuery {
        name: name.to_owned(),
        ..query.clone()
    };
    // A failed retry keeps the first answer: "nothing" still reads as nothing.
    source.search(&retry).await.or(found)
}

fn shorter(name: &str) -> Option<&str> {
    // ASCII lowercasing keeps every byte offset, and each join starts with a space.
    let lower = name.to_ascii_lowercase();
    let cut = JOINS.iter().filter_map(|join| lower.find(join)).min()?;
    let short = name.get(..cut)?.trim();
    (!short.is_empty()).then_some(short)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_name_is_cut_before_its_first_join() {
        assert_eq!(
            shorter("Night Kitchen With Ada Vale"),
            Some("Night Kitchen")
        );
        assert_eq!(shorter("Copper Street: The Return"), Some("Copper Street"));
        assert_eq!(shorter("Copper Street - Lost Tapes"), Some("Copper Street"));
        assert_eq!(
            shorter("Tide: Dinner with Friends"),
            Some("Tide"),
            "the first join"
        );
        assert_eq!(shorter("Salt & Pepper"), None, "joins a name");
        assert_eq!(shorter("Withering Heights"), None);
        assert_eq!(shorter(": Untitled"), None, "nothing before the cut");
    }
}
