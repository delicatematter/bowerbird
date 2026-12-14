use std::collections::HashSet;
use std::time::Duration;

use bowerbird_core::plugin::{MetadataSource, TitleMetadata, TitleQuery};
use bowerbird_core::title::comparable;
use bowerbird_core::{ErrorKind, OperationError, Title};
use bowerbird_library::FilesName;

/// What a search for a Want's Title by name comes to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pick<'a> {
    /// Exactly one result has the Want's name and, if it has one, its year.
    One(&'a TitleMetadata),
    /// These do, in the source's order, and nothing narrows them: the Want needs a pick.
    Several {
        agree: Vec<&'a TitleMetadata>,
        reason: String,
    },
    /// None does; the reason says why.
    Nothing(String),
}

/// A wrong Title is worse than asking, so only an unambiguous result is taken. A result's
/// name agrees when, as `comparable` sees them, the Title's name equals its name, that
/// name without a trailing year or country (Skyhook's "Copper Street (2009)", "The Depot
/// (US)"), its original name or an alias. Its year must equal the Title's when the Title
/// has one; only when no agreeing result has that year does one a year off count, as
/// sources disagree on festival and release years. The source's order never breaks a tie.
///
/// The original name counts because TMDB searches it too: asked for "La casa de papel",
/// it answers Money Heist and another show named so, and the name alone would take the
/// other one.
pub fn pick<'a>(title: &Title, found: &'a [TitleMetadata]) -> Pick<'a> {
    let name = comparable(&title.name);
    let named: Vec<&TitleMetadata> = found.iter().filter(|t| agrees(&name, t)).collect();
    let years_off = |off: u16| -> Vec<&'a TitleMetadata> {
        named
            .iter()
            .copied()
            .filter(|t| match (title.year, t.year) {
                (None, _) => true,
                (Some(year), Some(theirs)) => year.abs_diff(theirs) == off,
                (Some(_), None) => false,
            })
            .collect()
    };
    let mut agree = years_off(0);
    if agree.is_empty() && title.year.is_some() {
        agree = years_off(1);
    }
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
            reason: format!("{} results have {fits}", many.len()),
            agree,
        },
    }
}

fn agrees(name: &str, result: &TitleMetadata) -> bool {
    [Some(result.name.as_str()), without_suffix(&result.name)]
        .into_iter()
        .chain([result.original_name.as_deref()])
        .flatten()
        .chain(result.aliases.iter().map(String::as_str))
        .any(|other| comparable(other) == name)
}

/// The name before a trailing " (2009)" or " (US)".
fn without_suffix(name: &str) -> Option<&str> {
    let (head, inside) = name.strip_suffix(')')?.rsplit_once(" (")?;
    let year = inside.len() == 4 && inside.bytes().all(|b| b.is_ascii_digit());
    let country = inside.len() == 2 && inside.bytes().all(|b| b.is_ascii_uppercase());
    (year || country).then_some(head)
}

/// Most results [`find`] looks up to see which holds the episodes on disk.
const MOST_LOOKED_UP: usize = 3;

/// The one of `agree` whose episodes include every `(season, episode)` in `on_disk`,
/// looked up one by one. `Ok(None)` when none or several do, or there are too many to
/// look up. A result the source no longer knows does not fit.
async fn only_fitting(
    source: &dyn MetadataSource,
    agree: &[&TitleMetadata],
    on_disk: &[(u32, u32)],
) -> Result<Option<TitleMetadata>, OperationError> {
    if on_disk.is_empty() || agree.len() > MOST_LOOKED_UP {
        return Ok(None);
    }
    let mut fitting = Vec::new();
    for candidate in agree {
        let show = match source.lookup(candidate.kind, &candidate.ids).await {
            Ok(show) => show,
            Err(error) if error.kind == ErrorKind::NotFound => continue,
            Err(error) => return Err(error),
        };
        let has: HashSet<(u32, u32)> = (show.parts.iter())
            .filter_map(|part| Some((part.season?, part.number?)))
            .collect();
        if on_disk.iter().all(|episode| has.contains(episode)) {
            fitting.push(show);
        }
    }
    Ok(match <[TitleMetadata; 1]>::try_from(fitting) {
        Ok([one]) => Some(one),
        Err(_) => None,
    })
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
/// else the one search result [`pick`] takes. Of several that agree, the only one holding
/// every `(season, episode)` in `on_disk` is the match; each is looked up, up to
/// [`MOST_LOOKED_UP`].
pub async fn find(
    source: &dyn MetadataSource,
    title: &Title,
    on_disk: &[(u32, u32)],
) -> Result<TitleMetadata, NoMatch> {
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
        Pick::Several { agree, reason } => {
            let fitting = only_fitting(source, &agree, on_disk).await;
            if let Some(show) = fitting.map_err(|e| failed(e, found.clone()))? {
                return Ok(show);
            }
            // Agreeing results first, each group in the source's order: the stored list
            // keeps only five.
            let (first, rest): (Vec<&TitleMetadata>, Vec<_>) =
                (found.iter()).partition(|t| agree.iter().any(|a| std::ptr::eq(*a, *t)));
            let candidates = first.into_iter().chain(rest).cloned().collect();
            Err(NoMatch {
                reason,
                candidates,
                needs_pick: true,
                kind: ErrorKind::Conflict,
                hint: None,
                retry_after: None,
            })
        }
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

/// When [`find`] found nothing for an adopted Title's name (`Night Raid 2 ()` holding
/// `Night Raid Second Strike (2024).mkv`), [`find`] once more by the name its files give;
/// not when that is the Title's own. Files giving different names make it a question:
/// guessing one would put the other's files on the wrong Title. The caller checks first
/// that `miss` found nothing and the Title holds no ids.
pub async fn find_by_files(
    source: &dyn MetadataSource,
    title: &Title,
    on_disk: &[(u32, u32)],
    files: FilesName,
    miss: NoMatch,
) -> Result<TitleMetadata, NoMatch> {
    let (name, year) = match files {
        FilesName::One { name, year } => (name, year.or(title.year)),
        FilesName::Several(names) => {
            return Err(NoMatch {
                reason: format!(
                    "{}; its files name {} Titles: {}",
                    miss.reason,
                    names.len(),
                    names.join(", ")
                ),
                needs_pick: true,
                kind: ErrorKind::Conflict,
                ..miss
            });
        }
        FilesName::Nothing => return Err(miss),
    };
    if comparable(&name) == comparable(&title.name) && year == title.year {
        return Err(miss);
    }
    let by_files = Title {
        name,
        year,
        ..title.clone()
    };
    match find(source, &by_files, on_disk).await {
        Err(second) if second.not_found() => Err(NoMatch {
            reason: format!(
                "{}; by its files' name {}: {}",
                miss.reason, by_files.name, second.reason
            ),
            candidates: if second.candidates.is_empty() {
                miss.candidates
            } else {
                second.candidates
            },
            ..second
        }),
        found => found,
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU64, Ordering};

    use bowerbird_core::id::TitleId;
    use bowerbird_core::{ExternalIds, Kind};
    use futures::future::BoxFuture;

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
                    agree: vec![&dunes[0], &dunes[1]],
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
                Pick::Several { agree, .. } if agree.len() == 2
            ),
            "one by its name, one by its original name"
        );
    }

    fn several(pick: Pick<'_>) -> Vec<&str> {
        match pick {
            Pick::Several { agree, .. } => agree.iter().map(|t| t.name.as_str()).collect(),
            other => panic!("expected Several, got {other:?}"),
        }
    }

    #[test]
    fn a_source_year_or_country_after_the_name_still_agrees() {
        let streets = [
            found("Copper Street (2009)", 2009, 1),
            found("Copper Street", 1975, 2),
        ];
        assert_eq!(
            pick(&title("Copper Street", Some(2009)), &streets),
            Pick::One(&streets[0])
        );
        assert_eq!(
            pick(&title("Copper Street", Some(1975)), &streets),
            Pick::One(&streets[1])
        );
        // Taking the one without a suffix put a newer show's files on the older one.
        assert_eq!(
            several(pick(&title("Copper Street", None), &streets)),
            ["Copper Street (2009)", "Copper Street"]
        );
        let lights = [found("Harbour Lights (US)", 2019, 3)];
        assert_eq!(
            pick(&title("Harbour Lights", Some(2019)), &lights),
            Pick::One(&lights[0])
        );
        let not_a_suffix = [found("Harbour Lights (Uncut)", 2019, 4)];
        assert!(matches!(
            pick(&title("Harbour Lights", Some(2019)), &not_a_suffix),
            Pick::Nothing(_)
        ));
    }

    #[test]
    fn an_alias_agrees_like_a_name() {
        let mut lady = found("The Lake Lady", 2005, 5);
        lady.aliases = vec!["Lady of the Lake".into()];
        let lady = [lady];
        assert_eq!(
            pick(&title("Lady of the Lake", Some(2005)), &lady),
            Pick::One(&lady[0])
        );
    }

    #[test]
    fn a_year_one_off_agrees_only_when_alone_and_nothing_has_the_year() {
        let one = [found("Glass Harbour", 2015, 6)];
        assert_eq!(
            pick(&title("Glass Harbour", Some(2014)), &one),
            Pick::One(&one[0])
        );
        let two = [
            found("Glass Harbour", 2015, 6),
            found("Glass Harbour", 2013, 7),
        ];
        assert_eq!(
            several(pick(&title("Glass Harbour", Some(2014)), &two)),
            ["Glass Harbour", "Glass Harbour"]
        );
        let exact = [
            found("Glass Harbour", 2015, 6),
            found("Glass Harbour", 2014, 8),
        ];
        assert_eq!(
            pick(&title("Glass Harbour", Some(2014)), &exact),
            Pick::One(&exact[1])
        );
        let two_off = [found("Glass Harbour", 2016, 9)];
        assert!(matches!(
            pick(&title("Glass Harbour", Some(2014)), &two_off),
            Pick::Nothing(_)
        ));
    }

    /// Searching answers every show, as Skyhook answers suffixed names; a lookup answers
    /// by TheTVDB id and is counted.
    #[derive(Default)]
    struct Shows {
        shows: Vec<TitleMetadata>,
        /// TheTVDB ids searching answers but looking up does not: a stale id.
        gone: Vec<u64>,
        lookups: std::sync::atomic::AtomicU64,
    }

    impl MetadataSource for Shows {
        fn search<'a>(
            &'a self,
            _: &'a TitleQuery,
        ) -> futures::future::BoxFuture<'a, Result<Vec<TitleMetadata>, OperationError>> {
            let found = (self.shows.iter())
                .map(|show| TitleMetadata {
                    parts: Vec::new(),
                    ..show.clone()
                })
                .collect();
            Box::pin(std::future::ready(Ok(found)))
        }

        fn lookup<'a>(
            &'a self,
            _: Kind,
            ids: &'a ExternalIds,
        ) -> futures::future::BoxFuture<'a, Result<TitleMetadata, OperationError>> {
            self.lookups
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let show = (self.shows.iter())
                .filter(|s| !s.ids.tvdb_id.is_some_and(|id| self.gone.contains(&id)))
                .find(|s| s.ids.tvdb_id == ids.tvdb_id);
            let show = show
                .cloned()
                .ok_or_else(|| OperationError::new(ErrorKind::NotFound, "no such show"));
            Box::pin(std::future::ready(show))
        }

        fn requests_sent(&self) -> u64 {
            self.lookups.load(std::sync::atomic::Ordering::Relaxed)
        }
    }

    fn show(name: &str, year: u16, tvdb_id: u64, seasons: u32, episodes: u32) -> TitleMetadata {
        let parts = (1..=seasons)
            .flat_map(|season| (1..=episodes).map(move |number| (season, number)))
            .map(|(season, number)| bowerbird_core::plugin::PartMetadata {
                season: Some(season),
                number: Some(number),
                name: None,
                release_dates: Default::default(),
                running_minutes: None,
                absolute: None,
            })
            .collect();
        TitleMetadata {
            kind: Kind::Show,
            ids: ExternalIds {
                tvdb_id: Some(tvdb_id),
                ..ExternalIds::default()
            },
            parts,
            ..found(name, year, tvdb_id)
        }
    }

    fn show_title(name: &str, year: Option<u16>) -> Title {
        Title {
            kind: Kind::Show,
            ..title(name, year)
        }
    }

    #[tokio::test]
    async fn of_two_shows_of_one_name_the_one_that_holds_the_files_matches() {
        let source = Shows {
            shows: vec![
                show("Copper Street (2005)", 2005, 10, 13, 22),
                show("Copper Street", 1963, 11, 2, 26),
            ],
            ..Shows::default()
        };
        let on_disk = [(1, 1), (7, 3), (13, 12)];
        let matched = find(&source, &show_title("Copper Street", None), &on_disk).await;
        assert_eq!(matched.map(|m| m.ids.tvdb_id).ok(), Some(Some(10)));
        assert_eq!(source.requests_sent(), 2, "one lookup per show of the name");

        // Both could hold season one's files: a question, never the older show.
        let miss = find(&source, &show_title("Copper Street", None), &[(1, 1)]).await;
        let miss = miss.err().map(|m| (m.needs_pick, m.candidates.len()));
        assert_eq!(miss, Some((true, 2)));
    }

    #[tokio::test]
    async fn a_show_the_source_no_longer_knows_does_not_hold_the_files() {
        let source = Shows {
            shows: vec![
                show("Copper Street (2005)", 2005, 10, 13, 22),
                show("Copper Street", 1963, 11, 2, 26),
            ],
            gone: vec![11],
            ..Shows::default()
        };
        let matched = find(&source, &show_title("Copper Street", None), &[(1, 1)]).await;
        assert_eq!(matched.map(|m| m.ids.tvdb_id).ok(), Some(Some(10)));
    }

    #[tokio::test]
    async fn the_list_to_pick_from_puts_the_agreeing_results_first_in_the_source_order() {
        let source = Shows {
            shows: vec![
                show("Copper Street Blues", 2001, 20, 1, 1),
                show("Copper Street (2005)", 2005, 21, 1, 1),
                show("Copper Streets", 2010, 22, 1, 1),
                show("Copper Street", 1963, 23, 1, 1),
            ],
            ..Shows::default()
        };
        let miss = find(&source, &show_title("Copper Street", None), &[]).await;
        let names: Vec<String> = (miss.err().into_iter())
            .flat_map(|m| m.candidates)
            .map(|c| c.name)
            .collect();
        assert_eq!(
            names,
            [
                "Copper Street (2005)",
                "Copper Street",
                "Copper Street Blues",
                "Copper Streets"
            ]
        );
        assert_eq!(
            source.requests_sent(),
            0,
            "nothing on disk, nothing looked up"
        );
    }

    /// Finds a title whose name contains the query, and counts every call.
    struct Counting {
        titles: Vec<TitleMetadata>,
        calls: AtomicU64,
    }

    impl MetadataSource for Counting {
        fn search<'a>(
            &'a self,
            query: &'a TitleQuery,
        ) -> BoxFuture<'a, Result<Vec<TitleMetadata>, OperationError>> {
            self.calls.fetch_add(1, Ordering::Relaxed);
            let asked = comparable(&query.name);
            let found = (self.titles.iter())
                .filter(|t| t.kind.is_show() == query.kind.is_show())
                .filter(|t| comparable(&t.name).contains(&asked))
                .filter(|t| query.year.is_none_or(|year| t.year == Some(year)))
                .cloned()
                .collect();
            Box::pin(std::future::ready(Ok(found)))
        }

        fn lookup<'a>(
            &'a self,
            _kind: Kind,
            ids: &'a ExternalIds,
        ) -> BoxFuture<'a, Result<TitleMetadata, OperationError>> {
            self.calls.fetch_add(1, Ordering::Relaxed);
            let found = (self.titles.iter())
                .find(|t| t.ids.tmdb_id == ids.tmdb_id)
                .cloned()
                .ok_or_else(|| OperationError::new(ErrorKind::NotFound, "no such id"));
            Box::pin(std::future::ready(found))
        }

        fn requests_sent(&self) -> u64 {
            self.calls.load(Ordering::Relaxed)
        }
    }

    fn tmdb_show(name: &str, year: u16, tmdb_id: u64) -> TitleMetadata {
        TitleMetadata {
            kind: Kind::Show,
            ..found(name, year, tmdb_id)
        }
    }

    fn catalogue() -> Counting {
        Counting {
            titles: vec![
                found("Night Raid", 2019, 1),
                found("Night Raid: Second Strike", 2024, 2),
                tmdb_show("The Lantern Files", 2016, 3),
                tmdb_show("The Depot", 2015, 4),
                tmdb_show("The Depot", 1987, 5),
                tmdb_show("Harbour Lights", 2011, 6),
            ],
            calls: AtomicU64::new(0),
        }
    }

    fn files(name: &str, year: Option<u16>) -> FilesName {
        FilesName::One {
            name: name.into(),
            year,
        }
    }

    /// As the worker matches an adopted Title: its own name, then its files'. The Title's
    /// tmdb id, or why not, and the calls it took.
    async fn adopted(
        name: &str,
        year: Option<u16>,
        kind: Kind,
        by_files: FilesName,
    ) -> (Result<u64, NoMatch>, u64) {
        let source = catalogue();
        let title = Title {
            kind,
            ..title(name, year)
        };
        let found = match find(&source, &title, &[]).await {
            Err(miss) if miss.not_found() => {
                find_by_files(&source, &title, &[], by_files, miss).await
            }
            found => found,
        };
        let id = found.map(|t| t.ids.tmdb_id.unwrap_or_default());
        (id, source.requests_sent())
    }

    #[tokio::test]
    async fn the_files_name_is_asked_when_the_folders_finds_nothing() {
        let night_raid = files("Night Raid Second Strike", Some(2024));
        let (found, calls) = adopted("Night Raid 2", Some(2024), Kind::Film, night_raid).await;
        assert_eq!((found.unwrap(), calls), (2, 3), "search, search, lookup");

        let lantern = files("The Lantern Files", None);
        let (found, calls) = adopted("Lantern Files", None, Kind::Show, lantern).await;
        assert_eq!((found.unwrap(), calls), (3, 3));

        // The folder lacks "The"; the year the scan took from the files tells the two apart.
        let depot = files("The Depot", Some(2015));
        let (found, calls) = adopted("Depot", Some(2015), Kind::Show, depot).await;
        assert_eq!((found.unwrap(), calls), (4, 3));
    }

    #[tokio::test]
    async fn a_folder_that_finds_its_title_wins_over_its_files() {
        let night_raid = files("Night Raid Second Strike", Some(2024));
        let (found, calls) = adopted("Night Raid", Some(2019), Kind::Film, night_raid).await;
        assert_eq!((found.unwrap(), calls), (1, 2), "search, lookup");

        // Several fit: a question, never the files' name.
        let other = files("Harbour Lights", Some(2011));
        let (found, calls) = adopted("The Depot", None, Kind::Show, other).await;
        let miss = found.unwrap_err();
        assert!(miss.needs_pick, "{miss:?}");
        assert_eq!(calls, 1);
    }

    #[tokio::test]
    async fn files_naming_the_title_or_nothing_cost_no_call() {
        for by_files in [files("Copper Street", Some(2005)), FilesName::Nothing] {
            let (found, calls) = adopted("Copper Street", Some(2005), Kind::Show, by_files).await;
            let miss = found.unwrap_err();
            assert!(miss.not_found() && !miss.needs_pick, "{miss:?}");
            assert_eq!(calls, 1);
        }
    }

    #[tokio::test]
    async fn files_naming_two_titles_are_a_question_with_the_reason() {
        let two = FilesName::Several(vec!["Harbour Lights".into(), "Copper Street".into()]);
        let (found, calls) = adopted("Mixed", None, Kind::Show, two).await;
        let miss = found.unwrap_err();
        assert!(miss.needs_pick, "{miss:?}");
        assert_eq!(
            miss.reason,
            "the metadata source found nothing; its files name 2 Titles: Harbour Lights, Copper Street"
        );
        assert_eq!(calls, 1, "no call to guess");
    }

    #[tokio::test]
    async fn a_files_name_that_finds_nothing_says_both() {
        let other = files("Nacht Angriff", Some(2024));
        let (found, calls) = adopted("Night Raid 2", Some(2024), Kind::Film, other).await;
        let miss = found.unwrap_err();
        assert!(miss.not_found(), "{miss:?}");
        assert_eq!(
            miss.reason,
            "the metadata source found nothing; by its files' name Nacht Angriff: \
             the metadata source found nothing"
        );
        assert_eq!(calls, 2);
    }
}
