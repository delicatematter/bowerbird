use std::collections::BTreeSet;

use bowerbird_core::plugin::{MetadataSource, TitleMetadata, TitleQuery};
use bowerbird_core::title::comparable;
use bowerbird_core::{ErrorKind, ExternalIds, OperationError, Title};

/// What a search for a Want's Title by name comes to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pick {
    /// Exactly one result has the Want's name and, if it has one, its year.
    One(ExternalIds),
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
pub fn pick(title: &Title, found: &[TitleMetadata]) -> Pick {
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
        [one] => Pick::One(one.ids.clone()),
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
    /// The source answered and nothing fits; unlike a failed call, asking again soon is
    /// unlikely to help.
    pub not_found: bool,
}

/// The Title's metadata as the worker finds it unasked: its own ids looked up as they are,
/// else the one search result [`pick`] takes.
pub async fn find(source: &dyn MetadataSource, title: &Title) -> Result<TitleMetadata, NoMatch> {
    let failed = |error: OperationError, candidates: Vec<TitleMetadata>| NoMatch {
        not_found: error.kind == ErrorKind::NotFound,
        reason: error.to_string(),
        candidates,
        needs_pick: false,
    };
    let ids = &title.ids;
    if ids.tmdb_id.is_some() || ids.imdb_id.is_some() || ids.tvdb_id.is_some() {
        return source
            .lookup(title.kind, ids)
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
        Pick::One(ids) => source
            .lookup(title.kind, &ids)
            .await
            .map_err(|e| failed(e, found)),
        Pick::Several { reason, .. } => Err(NoMatch {
            reason,
            candidates: found,
            needs_pick: true,
            not_found: false,
        }),
        Pick::Nothing(reason) => Err(NoMatch {
            reason,
            candidates: found,
            needs_pick: false,
            not_found: true,
        }),
    }
}

/// How many requests [`find`] made for `title`, as TMDB answers: a search or an id
/// translation, then the Title, and a show's seasons [`SEASONS_PER_CALL`] at a time.
/// Cached answers count too: an estimate on the safe side, for pacing.
pub fn calls(title: &Title, found: &Result<TitleMetadata, NoMatch>) -> u32 {
    let ids = &title.ids;
    let has_ids = ids.tmdb_id.is_some() || ids.imdb_id.is_some() || ids.tvdb_id.is_some();
    let before = u32::from(ids.tmdb_id.is_none());
    match found {
        Ok(metadata) if metadata.kind.is_show() => {
            let seasons: BTreeSet<Option<u32>> = metadata.parts.iter().map(|p| p.season).collect();
            let seasons = u32::try_from(seasons.len()).unwrap_or(u32::MAX);
            before + 1 + seasons.div_ceil(SEASONS_PER_CALL)
        }
        Ok(_) => before + 1,
        Err(_) if has_ids => before + 1,
        // The search alone, or a lookup of the one pick that failed.
        Err(no_match) => 1 + u32::from(no_match.candidates.len() == 1 && !no_match.needs_pick),
    }
}

/// TMDB's `append_to_response` limit, which a show's seasons are fetched under.
const SEASONS_PER_CALL: u32 = 20;

#[cfg(test)]
mod tests {
    use bowerbird_core::Kind;
    use bowerbird_core::id::TitleId;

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

    fn one(tmdb_id: u64) -> Pick {
        Pick::One(ExternalIds {
            tmdb_id: Some(tmdb_id),
            ..ExternalIds::default()
        })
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
            ("Dune: Part Two", None, &dunes, one(693_134)),
            ("Spider Man No Way Home", None, &spider_man, one(634_649)),
            (
                "Dune",
                None,
                &dunes,
                Pick::Several {
                    count: 2,
                    reason: "2 results have this name".into(),
                },
            ),
            ("dune", Some(2021), &dunes, one(438_631)),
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
            one(71_446)
        );
        assert!(
            matches!(
                pick(&title("La casa de papel", None), &[heist, same_name]),
                Pick::Several { count: 2, .. }
            ),
            "one by its name, one by its original name"
        );
    }

    #[test]
    fn calls_count_a_search_the_title_and_a_shows_seasons() {
        let film = found("Dune", 2021, 438_631);
        let by_name = title("Dune", Some(2021));
        assert_eq!(
            calls(&by_name, &Ok(film.clone())),
            2,
            "search, then the film"
        );
        let mut with_id = by_name.clone();
        with_id.ids.tmdb_id = Some(438_631);
        assert_eq!(calls(&with_id, &Ok(film.clone())), 1);
        let mut show = found("Doctor Who", 1963, 121);
        show.kind = Kind::Show;
        show.parts = (0..=26)
            .map(|season| bowerbird_core::plugin::PartMetadata {
                running_minutes: None,
                season: Some(season),
                number: Some(1),
                ..Default::default()
            })
            .collect();
        assert_eq!(calls(&with_id, &Ok(show)), 3, "27 seasons, 20 a request");
        let nothing = NoMatch {
            reason: String::new(),
            candidates: Vec::new(),
            needs_pick: false,
            not_found: true,
        };
        assert_eq!(calls(&by_name, &Err(nothing.clone())), 1);
        assert_eq!(calls(&with_id, &Err(nothing)), 1);
    }
}
