use std::time::Duration;

use bowerbird_core::plugin::{MetadataSource, TitleMetadata, TitleQuery};
use bowerbird_core::title::comparable;
use bowerbird_core::{ErrorKind, OperationError, Title};

/// What a search for a Want's Title by name comes to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pick<'a> {
    /// Exactly one result has the Want's name and, if it has one, its year.
    One(&'a TitleMetadata),
    /// `count` do, and nothing narrows them: the Want needs a pick.
    Several { count: usize, reason: String },
    /// None does; the reason says why.
    Nothing(String),
}

/// A wrong film is worse than asking, so only an unambiguous result is taken: name or
/// original name equal as `comparable` sees it, year equal when the Want has one. The
/// source's order never breaks a tie.
///
/// The original name counts because TMDB searches it too: asked for "La casa de papel",
/// it answers Money Heist and another show named so, and the name alone would take the
/// other one.
pub fn pick<'a>(title: &Title, found: &'a [TitleMetadata]) -> Pick<'a> {
    let name = comparable(&title.name);
    let agree: Vec<&TitleMetadata> = found
        .iter()
        .filter(|t| {
            comparable(&t.name) == name
                || t.original_name
                    .as_deref()
                    .is_some_and(|o| comparable(o) == name)
        })
        .filter(|t| title.year.is_none_or(|year| t.year == Some(year)))
        .collect();
    let fits = if title.year.is_some() {
        "this name and year"
    } else {
        "this name"
    };
    match agree.as_slice() {
        [one] => Pick::One(one),
        [] if found.is_empty() => Pick::Nothing("the metadata source found nothing".into()),
        [] => Pick::Nothing(format!("none of {} results has {fits}", found.len())),
        many => Pick::Several {
            count: many.len(),
            reason: format!("{} results have {fits}", many.len()),
        },
    }
}

/// Why [`find`] took nothing.
#[derive(Debug, Clone)]
pub struct NoMatch {
    pub reason: String,
    /// What a search found, best first, for someone to pick from.
    pub candidates: Vec<TitleMetadata>,
    /// Several fit: asking again only asks the same question.
    pub needs_pick: bool,
    /// The error kind. `not_found` means the source answered and nothing fits: unlike a
    /// failed call, asking again soon is unlikely to help.
    pub kind: ErrorKind,
    /// The source's own hint when its call failed, as "check tmdb.api_key".
    pub hint: Option<String>,
    /// The failed call's `OperationError::retry_after`.
    pub retry_after: Option<Duration>,
}

impl NoMatch {
    pub fn not_found(&self) -> bool {
        self.kind == ErrorKind::NotFound
    }

    /// Unix seconds, on the clock of `now`, until which asking again is refused.
    pub fn refused_until(&self, now: i64) -> Option<i64> {
        self.retry_after.map(|wait| {
            let wait = i64::try_from(wait.as_secs()).unwrap_or(i64::MAX);
            now.saturating_add(wait.max(1))
        })
    }
}

/// The Title's metadata as the worker finds it unasked: its own ids looked up as they are,
/// else the one search result [`pick`] takes.
pub async fn find(source: &dyn MetadataSource, title: &Title) -> Result<TitleMetadata, NoMatch> {
    let failed = |error: OperationError, candidates: Vec<TitleMetadata>| NoMatch {
        kind: error.kind,
        hint: error.hint.clone(),
        retry_after: error.retry_after,
        reason: error.to_string(),
        candidates,
        needs_pick: false,
    };
    if !title.ids.is_empty() {
        return source
            .lookup(title.kind, &title.ids)
            .await
            .map_err(|e| failed(e, Vec::new()));
    }
    let query = TitleQuery {
        kind: title.kind,
        name: title.name.clone(),
        year: title.year,
    };
    let found = source
        .search(&query)
        .await
        .map_err(|e| failed(e, Vec::new()))?;
    match pick(title, &found) {
        Pick::One(picked) => {
            if source.searches_whole(title.kind) {
                return Ok(picked.clone());
            }
            source
                .lookup(title.kind, &picked.ids)
                .await
                .map_err(|e| failed(e, found))
        }
        Pick::Several { reason, .. } => Err(NoMatch {
            reason,
            candidates: found,
            needs_pick: true,
            kind: ErrorKind::Conflict,
            hint: None,
            retry_after: None,
        }),
        Pick::Nothing(reason) => Err(NoMatch {
            reason,
            candidates: found,
            needs_pick: false,
            kind: ErrorKind::NotFound,
            hint: None,
            retry_after: None,
        }),
    }
}

#[cfg(test)]
mod tests {
    use bowerbird_core::id::TitleId;
    use bowerbird_core::{ExternalIds, Kind};

    use super::*;

    fn title(name: &str, year: Option<u16>) -> Title {
        Title {
            id: TitleId::generate(),
            kind: Kind::Film,
            name: name.into(),
            year,
            ids: ExternalIds::default(),
            poster: None,
            aliases: Vec::new(),
            profile_id: None,
            never_upgrade: false,
            follow: false,
            removed: false,
            needs_pick: false,
            tags: Vec::new(),
            show_type: None,
            status: None,
        }
    }

    fn found(name: &str, year: u16, tmdb_id: u64) -> TitleMetadata {
        TitleMetadata {
            kind: Kind::Film,
            status: None,
            name: name.into(),
            year: Some(year),
            ids: ExternalIds {
                tmdb_id: Some(tmdb_id),
                ..ExternalIds::default()
            },
            parts: Vec::new(),
            poster: None,
            aliases: Vec::new(),
            original_name: None,
            overview: None,
            facts: Default::default(),
        }
    }

    #[test]
    fn takes_only_an_unambiguous_result() {
        let dunes = [
            found("Dune", 2021, 438_631),
            found("Dune", 1984, 841),
            found("Dune: Part Two", 2024, 693_134),
        ];
        let spider_man = [found("Spider-Man: No Way Home", 2021, 634_649)];
        let cases: [(&str, Option<u16>, &[TitleMetadata], Pick); 6] = [
            ("Dune: Part Two", None, &dunes, Pick::One(&dunes[2])),
            (
                "Spider Man No Way Home",
                None,
                &spider_man,
                Pick::One(&spider_man[0]),
            ),
            (
                "Dune",
                None,
                &dunes,
                Pick::Several {
                    count: 2,
                    reason: "2 results have this name".into(),
                },
            ),
            ("dune", Some(2021), &dunes, Pick::One(&dunes[0])),
            (
                "Dune",
                Some(2000),
                &dunes,
                Pick::Nothing("none of 3 results has this name and year".into()),
            ),
            (
                "Dune",
                None,
                &[],
                Pick::Nothing("the metadata source found nothing".into()),
            ),
        ];
        for (name, year, results, expected) in cases {
            assert_eq!(
                pick(&title(name, year), results),
                expected,
                "{name} {year:?}"
            );
        }
    }

    #[test]
    fn an_original_name_agrees_like_a_name() {
        let mut heist = found("Money Heist", 2017, 71_446);
        heist.original_name = Some("La casa de papel".into());
        let same_name = found("La casa de papel", 2017, 345_514);
        assert_eq!(
            pick(&title("la casa de papel", None), &[heist.clone()]),
            Pick::One(&heist)
        );
        assert!(
            matches!(
                pick(&title("La casa de papel", None), &[heist, same_name]),
                Pick::Several { count: 2, .. }
            ),
            "one by its name, one by its original name"
        );
    }
}
