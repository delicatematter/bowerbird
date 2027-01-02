use std::collections::HashSet;
use std::time::Duration;

use bowerbird_core::plugin::{MetadataSource, TitleMetadata, TitleQuery};
use bowerbird_core::title::{comparable, name_and_year, split_qualifier};
use bowerbird_core::{ErrorKind, ExternalIds, Kind, Namesakes, OperationError, Title, text_enum};
use bowerbird_library::FilesName;
use schemars::JsonSchema;
use serde::Serialize;

use crate::by_name;

/// What a search for a Want's Title by name comes to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pick<'a> {
    /// Exactly one result has the Want's name and, if it has one, its year.
    One(&'a TitleMetadata),
    /// None does, and this is the only one that agrees otherwise: by a stripped suffix, an
    /// alias or a year off.
    Near(&'a TitleMetadata),
    /// Several have exactly its name (or original name) and year, in the source's order; a
    /// show with no year, exactly its name. Unless the files on disk narrow them, the first
    /// is taken.
    Tie(Vec<&'a TitleMetadata>),
    /// These do, in the source's order, and nothing narrows them: the Want needs a match.
    Several {
        agree: Vec<&'a TitleMetadata>,
        reason: String,
    },
    /// None does; the reason says why.
    Nothing(String),
}

/// A wrong Title is worse than asking, so only an unambiguous result is taken; the ranking
/// is in docs/architecture/matching.md. A result's name agrees when, as `comparable` sees
/// them, the Title's name equals its name, that name without a trailing year or country
/// (TheTVDB's "Copper Street (2009)", "The Depot (US)"), its original name or an alias.
/// Results that agree [`exactly`] shut out the rest, except that a show with no year keeps
/// its suffixed namesakes beside them. Its year must equal the Title's when the
/// Title has one; only when no agreeing result has that year does one a year off count,
/// as sources disagree on festival and release years. The source's order breaks only an
/// exact tie ([`Pick::Tie`]): a suffix, an alias or a year off is a person's call.
///
/// The original name counts because TMDB searches it too: asked for "La casa de papel",
/// it answers Money Heist and another show named so, and the name alone would take the
/// other one.
pub fn pick<'a>(title: &Title, found: &'a [TitleMetadata]) -> Pick<'a> {
    pick_named(title.kind, &title.name, title.year, found)
}

fn pick_named<'a>(
    kind: Kind,
    name: &str,
    year: Option<u16>,
    found: &'a [TitleMetadata],
) -> Pick<'a> {
    let name = comparable(name);
    let named: Vec<&TitleMetadata> = found.iter().filter(|t| agrees(&name, t)).collect();
    let yearless_show = kind.is_show() && year.is_none();
    // An alias or a suffix never turns an exact match into a question.
    let named = if named.iter().any(|t| exactly(&name, kind, year, t)) {
        (named.into_iter())
            .filter(|t| {
                exactly(&name, kind, year, t) || (yearless_show && suffixed_namesake(&name, t))
            })
            .collect()
    } else {
        named
    };
    let years_off = |off: u16| -> Vec<&'a TitleMetadata> {
        named
            .iter()
            .copied()
            .filter(|t| match (year, t.year) {
                (None, _) => true,
                (Some(year), Some(theirs)) => year.abs_diff(theirs) == off,
                (Some(_), None) => false,
            })
            .collect()
    };
    let mut agree = years_off(0);
    if agree.is_empty() && year.is_some() {
        agree = years_off(1);
    }
    let fits = if year.is_some() {
        "this name and year"
    } else {
        "this name"
    };
    let tie = agree.iter().all(|t| exactly(&name, kind, year, t));
    match agree.as_slice() {
        [one] if tie => Pick::One(one),
        [one] => Pick::Near(one),
        [] if found.is_empty() => Pick::Nothing("the metadata source found nothing".into()),
        [] => Pick::Nothing(format!("none of {} results has {fits}", found.len())),
        _ if tie => Pick::Tie(agree),
        many => Pick::Several {
            reason: format!("{} results have {fits}", many.len()),
            agree,
        },
    }
}

/// How a search's results fit the kind, name and year it asked for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct Fit {
    pub sure: Sure,
    /// `yes`: the one. `no`: the closest one. `several`: those that fit alike. `none`: empty.
    pub ids: Vec<ExternalIds>,
}

text_enum! {
    pub enum Sure ("fit") {
        /// Exactly one result has the name and year asked for.
        Yes = "yes",
        /// One fits, but by another name of its own or a year off.
        No = "no",
        /// More than one fits alike.
        Several = "several",
        /// None fits.
        None = "none",
    }
}

/// [`pick`] for a person to confirm: a tie is theirs to break.
pub(crate) fn fit(kind: Kind, name: &str, year: Option<u16>, found: &[TitleMetadata]) -> Fit {
    let (sure, picked) = match pick_named(kind, name, year, found) {
        Pick::One(one) => (Sure::Yes, vec![one]),
        Pick::Near(one) => (Sure::No, vec![one]),
        Pick::Tie(several) | Pick::Several { agree: several, .. } => (Sure::Several, several),
        Pick::Nothing(_) => (Sure::None, Vec::new()),
    };
    Fit {
        sure,
        ids: picked.into_iter().map(|one| one.ids.clone()).collect(),
    }
}

/// `name` as [`comparable`] writes it.
pub(crate) fn agrees(name: &str, result: &TitleMetadata) -> bool {
    names(result).any(|other| comparable(other) == name)
}

/// `result` is the name with the source's year or country after it: "Copper Street (2009)".
fn suffixed_namesake(name: &str, result: &TitleMetadata) -> bool {
    split_qualifier(&result.name).is_some_and(|(bare, _)| comparable(bare) == name)
}

/// Every name a result answers to.
fn names(result: &TitleMetadata) -> impl Iterator<Item = &str> {
    let bare = split_qualifier(&result.name).map(|(bare, _)| bare);
    [Some(result.name.as_str()), bare]
        .into_iter()
        .chain([result.original_name.as_deref()])
        .flatten()
        .chain(result.aliases.iter().map(String::as_str))
}

/// `result` has the asked name as its own or original name, not a stripped or alias one, and
/// its year; a show with no year needs only the name. A film with no year never does:
/// remakes share names.
fn exactly(name: &str, kind: Kind, year: Option<u16>, result: &TitleMetadata) -> bool {
    let named = [Some(result.name.as_str()), result.original_name.as_deref()]
        .into_iter()
        .flatten()
        .any(|other| comparable(other) == name);
    let dated = match year {
        Some(year) => result.year == Some(year),
        None => kind.is_show(),
    };
    named && dated
}

/// Where `found` places `picked` among the results of its Kind and year that answer to one
/// of its names. `None` when `picked` is not among them.
pub fn namesakes(picked: &TitleMetadata, found: &[TitleMetadata]) -> Option<Namesakes> {
    let own: Vec<String> = names(picked).map(comparable).collect();
    let alike: Vec<&TitleMetadata> = found
        .iter()
        .filter(|t| t.kind.is_show() == picked.kind.is_show() && t.year == picked.year)
        .filter(|t| own.iter().any(|name| agrees(name, t)))
        .collect();
    let place = alike
        .iter()
        .position(|t| t.ids.same_title(&picked.ids) == Some(true))?;
    Some(Namesakes {
        place: u32::try_from(place + 1).ok()?,
        of: u32::try_from(alike.len()).ok()?,
    })
}

/// Most results [`find`] looks up to see which holds the episodes on disk, or for their
/// aliases. A source lists one show per country under one name ("Late Hour Live (FR)"), so
/// a show with no year can have half a dozen; past this many it is a question.
const MOST_LOOKED_UP: usize = 8;

/// The episodes of `on_disk` that `show` does not list.
fn unlisted(show: &TitleMetadata, on_disk: &[(u32, u32)]) -> Vec<(u32, u32)> {
    let has: HashSet<(u32, u32)> = (show.parts.iter())
        .filter_map(|part| Some((part.season?, part.number?)))
        .collect();
    (on_disk.iter())
        .filter(|episode| !has.contains(episode))
        .copied()
        .collect()
}

/// A Near match may lack at most 1 in this many of the episodes on disk, all in seasons
/// after its last: a source files a newer season under a separate show, while a namesake
/// lacks far more.
const MOST_UNLISTED_PER: usize = 50;

/// Whether a Near match lacking `unlisted` is still the show (matching.md, rule 7).
fn only_newer_seasons(
    show: &TitleMetadata,
    unlisted: &[(u32, u32)],
    on_disk: &[(u32, u32)],
) -> bool {
    !unlisted.is_empty()
        && unlisted.len() * MOST_UNLISTED_PER <= on_disk.len()
        && (show.parts.iter().filter_map(|part| part.season).max())
            .is_some_and(|last| unlisted.iter().all(|&(season, _)| season > last))
}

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
        if unlisted(&show, on_disk).is_empty() {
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
    /// The Title's ids, as `tmdb:693423`, when looking each up found nothing.
    pub ids_tried: Vec<String>,
    /// The source answered and the store refused the match it gave.
    pub refused: bool,
}

impl NoMatch {
    pub fn not_found(&self) -> bool {
        self.kind == ErrorKind::NotFound
    }

    /// Whether the source answered; otherwise the call failed, or was refused for now.
    pub fn answered(&self) -> bool {
        self.retry_after.is_none() && (self.not_found() || self.refused || self.needs_pick)
    }

    /// Unix seconds, on the clock of `now`, until which asking again is refused.
    pub fn refused_until(&self, now: i64) -> Option<i64> {
        self.retry_after.map(|wait| {
            let wait = i64::try_from(wait.as_secs()).unwrap_or(i64::MAX);
            now.saturating_add(wait.max(1))
        })
    }
}

/// What [`find`] matched, and where the source placed it among its namesakes; `None`
/// when it was looked up by id and never searched.
#[derive(Debug, Clone)]
pub struct Matched {
    pub metadata: TitleMetadata,
    pub namesakes: Option<Namesakes>,
}

impl From<OperationError> for NoMatch {
    fn from(error: OperationError) -> Self {
        failed(error, Vec::new())
    }
}

fn failed(error: OperationError, candidates: Vec<TitleMetadata>) -> NoMatch {
    NoMatch {
        kind: error.kind,
        hint: error.hint.clone(),
        retry_after: error.retry_after,
        reason: error.to_string(),
        candidates,
        needs_pick: false,
        ids_tried: Vec::new(),
        refused: false,
    }
}

/// The Title's metadata as the worker finds it unasked: its own ids looked up as they are,
/// else the one search result [`pick`] takes. Of several that agree, the only one holding
/// every `(season, episode)` in `on_disk` is the match; each is looked up, up to
/// [`MOST_LOOKED_UP`]. Failing that, an exact tie takes the source's first. When nothing
/// agrees and the source's search lists no aliases, the results of the year are looked up
/// for them first.
pub async fn find(
    source: &dyn MetadataSource,
    title: &Title,
    on_disk: &[(u32, u32)],
) -> Result<Matched, NoMatch> {
    find_ranked(source, title, on_disk)
        .await
        .map(|(matched, _)| matched)
}

/// [`find`], and whether the match is a [`Pick::Near`].
async fn find_ranked(
    source: &dyn MetadataSource,
    title: &Title,
    on_disk: &[(u32, u32)],
) -> Result<(Matched, bool), NoMatch> {
    if !title.ids.is_empty() {
        let metadata = by_ids(source, title).await?;
        let matched = Matched {
            metadata,
            namesakes: None,
        };
        return Ok((matched, false));
    }
    let query = TitleQuery {
        kind: title.kind,
        name: title.name.clone(),
        year: title.year,
    };
    let mut found = by_name::search(source, &query)
        .await
        .map_err(|e| failed(e, Vec::new()))?;
    if matches!(pick(title, &found), Pick::Nothing(_)) && !source.search_lists_aliases(title.kind) {
        with_aliases(source, title, &mut found).await?;
    }
    let (agree, mut reason, tie) = match pick(title, &found) {
        Pick::One(picked) => return Ok((take(source, title, picked, &found).await?, false)),
        Pick::Near(picked) => return Ok((take(source, title, picked, &found).await?, true)),
        Pick::Tie(agree) => (agree, String::new(), true),
        Pick::Several { agree, reason } => (agree, reason, false),
        Pick::Nothing(reason) => {
            return Err(NoMatch {
                reason,
                candidates: found,
                needs_pick: false,
                kind: ErrorKind::NotFound,
                hint: None,
                retry_after: None,
                ids_tried: Vec::new(),
                refused: false,
            });
        }
    };
    let fitting = only_fitting(source, &agree, on_disk).await;
    if let Some(show) = fitting.map_err(|e| failed(e, found.clone()))? {
        let matched = Matched {
            namesakes: namesakes(&show, &found),
            metadata: show,
        };
        return Ok((matched, false));
    }
    if let (true, Some(first)) = (tie, agree.first()) {
        return Ok((take(source, title, first, &found).await?, false));
    }
    if !on_disk.is_empty() && agree.len() > MOST_LOOKED_UP {
        reason.push_str(&format!(", over {MOST_LOOKED_UP} to look up"));
    }
    // Agreeing results first, each group in the source's order: the stored list keeps
    // only five.
    let (first, rest): (Vec<&TitleMetadata>, Vec<_>) =
        (found.iter()).partition(|t| agree.iter().any(|a| std::ptr::eq(*a, *t)));
    let candidates = first.into_iter().chain(rest).cloned().collect();
    Err(needs_pick(reason, candidates))
}

/// The Title looked up by all its ids. When the source finds nothing by the one it reads,
/// each id is looked up alone: a source may have dropped one id and still know
/// another. Which id a source reads is its own, so the first lookup's comes again.
async fn by_ids(source: &dyn MetadataSource, title: &Title) -> Result<TitleMetadata, NoMatch> {
    let first = match source.lookup(title.kind, &title.ids).await {
        Ok(metadata) => return Ok(metadata),
        Err(error) => error,
    };
    if first.kind != ErrorKind::NotFound {
        return Err(failed(first, Vec::new()));
    }
    let alone = each_alone(title.kind, &title.ids);
    let mut miss = failed(first, Vec::new());
    if alone.len() < 2 {
        // The one id was the first lookup's.
        miss.ids_tried = alone.into_iter().map(|(label, _)| label).collect();
        return Err(miss);
    }
    for (label, ids) in alone {
        match source.lookup(title.kind, &ids).await {
            Ok(metadata) => return Ok(metadata),
            // An id the source cannot read is one it does not know.
            Err(error) if matches!(error.kind, ErrorKind::NotFound | ErrorKind::InvalidInput) => {
                miss.ids_tried.push(label);
            }
            Err(error) => return Err(failed(error, Vec::new())),
        }
    }
    Err(miss)
}

/// Each of the ids a Kind is looked up by, alone, with its label: a film's TMDB and IMDb
/// ids, a show's TheTVDB, IMDb and TMDB ids.
fn each_alone(kind: Kind, ids: &ExternalIds) -> Vec<(String, ExternalIds)> {
    let none = ExternalIds::default();
    let tmdb = ids.tmdb_id.map(|id| {
        let alone = ExternalIds {
            tmdb_id: Some(id),
            ..none.clone()
        };
        (format!("tmdb:{id}"), alone)
    });
    let imdb = ids.imdb_id.clone().map(|id| {
        (
            format!("imdb:{id}"),
            ExternalIds {
                imdb_id: Some(id),
                ..none.clone()
            },
        )
    });
    // For a film it only names the id tried: no source finds one by it.
    let only = tmdb.is_none() && imdb.is_none();
    let tvdb = ids.tvdb_id.filter(|_| kind.is_show() || only).map(|id| {
        (
            format!("tvdb:{id}"),
            ExternalIds {
                tvdb_id: Some(id),
                ..none.clone()
            },
        )
    });
    let order = if kind.is_show() {
        [tvdb, imdb, tmdb]
    } else {
        [tmdb, imdb, tvdb]
    };
    order.into_iter().flatten().collect()
}

/// Gives the results of the Title's year, at most [`MOST_LOOKED_UP`], their aliases from a
/// lookup: TMDB's search finds a film by an alternative title but answers without it.
async fn with_aliases(
    source: &dyn MetadataSource,
    title: &Title,
    found: &mut [TitleMetadata],
) -> Result<(), NoMatch> {
    let Some(year) = title.year else {
        return Ok(());
    };
    let dated: Vec<usize> = (0..found.len())
        .filter(|&i| found[i].year == Some(year))
        .take(MOST_LOOKED_UP)
        .collect();
    for i in dated {
        let result = &found[i];
        match source.lookup(result.kind, &result.ids).await {
            Ok(whole) => found[i].aliases = whole.aliases,
            Err(error) if error.kind == ErrorKind::NotFound => {}
            Err(error) => return Err(failed(error, found.to_vec())),
        }
    }
    Ok(())
}

/// `picked`, looked up: a search answer lacks what a lookup gives.
async fn take(
    source: &dyn MetadataSource,
    title: &Title,
    picked: &TitleMetadata,
    found: &[TitleMetadata],
) -> Result<Matched, NoMatch> {
    let metadata = source
        .lookup(title.kind, &picked.ids)
        .await
        .map_err(|e| failed(e, found.to_vec()))?;
    Ok(Matched {
        metadata,
        namesakes: namesakes(picked, found),
    })
}

/// [`find`] for a Want's Title. Bowerbird will make its folder, which needs its
/// [`Namesakes`], so a lookup by id is followed by a search for its name and year.
pub async fn find_for_want(source: &dyn MetadataSource, title: &Title) -> Result<Matched, NoMatch> {
    let matched = find(source, title, &[]).await?;
    if matched.namesakes.is_some() || title.ids.is_empty() {
        return Ok(matched);
    }
    Ok(with_namesakes(source, matched.metadata).await?)
}

/// `metadata`, which a lookup by id found, with its [`Namesakes`] from a search for its
/// name and year.
pub async fn with_namesakes(
    source: &dyn MetadataSource,
    metadata: TitleMetadata,
) -> Result<Matched, OperationError> {
    let query = TitleQuery {
        kind: metadata.kind,
        name: metadata.name.clone(),
        year: metadata.year,
    };
    let found = match by_name::search(source, &query).await {
        Ok(found) => found,
        Err(error) if error.kind == ErrorKind::NotFound => Vec::new(),
        Err(error) => return Err(error),
    };
    Ok(Matched {
        namesakes: namesakes(&metadata, &found),
        metadata,
    })
}

/// [`find`] for a Title a scan adopted, whose files can say more than its folder's name:
/// `on_disk` its episodes, `files` the name its video files give.
///
/// The ranking's files' name and episodes on disk steps are in docs/architecture/matching.md.
pub async fn find_adopted(
    source: &dyn MetadataSource,
    title: &Title,
    on_disk: &[(u32, u32)],
    files: FilesName,
) -> Result<Matched, NoMatch> {
    let (matched, near) = match find_ranked(source, title, on_disk).await {
        Err(miss) if miss.not_found() && title.ids.is_empty() => {
            by_files(source, title, on_disk, files, miss).await?
        }
        Err(miss) => return Err(miss),
        Ok((matched, false)) => return Ok(matched),
        Ok((near, true)) => match files_title(title, files) {
            None => (near, true),
            Some(other) => match find_ranked(source, &other, on_disk).await {
                Ok((theirs, false)) => return Ok(theirs),
                Ok((theirs, true))
                    if theirs.metadata.ids.same_title(&near.metadata.ids) != Some(true) =>
                {
                    let reason = format!(
                        "{}: near match; files' name finds {}",
                        name_and_year(&near.metadata.name, near.metadata.year),
                        name_and_year(&theirs.metadata.name, theirs.metadata.year)
                    );
                    return Err(needs_pick(reason, vec![near.metadata, theirs.metadata]));
                }
                Ok(_) => (near, true),
                Err(miss) if miss.not_found() => (near, true),
                Err(miss) if miss.needs_pick => {
                    let reason = format!(
                        "{}: near match; files' name: {}",
                        name_and_year(&near.metadata.name, near.metadata.year),
                        miss.reason
                    );
                    let candidates = std::iter::once(near.metadata).chain(miss.candidates);
                    return Err(needs_pick(reason, candidates.collect()));
                }
                // A failed call: the files' name may outrank the Near match, so try again later.
                Err(miss) => return Err(miss),
            },
        },
    };
    let unlisted = unlisted(&matched.metadata, on_disk);
    if near
        && !only_newer_seasons(&matched.metadata, &unlisted, on_disk)
        && let Some((season, episode)) = unlisted.first()
    {
        let reason = format!(
            "{}: near match, lacks {} of {} episodes on disk, S{season:02}E{episode:02} first",
            name_and_year(&matched.metadata.name, matched.metadata.year),
            unlisted.len(),
            on_disk.len(),
        );
        return Err(needs_pick(reason, vec![matched.metadata]));
    }
    Ok(matched)
}

/// The Title as its files name it, unless they name none, several, or the Title itself.
fn files_title(title: &Title, files: FilesName) -> Option<Title> {
    let FilesName::One { name, year } = files else {
        return None;
    };
    let year = year.or(title.year);
    if comparable(&name) == comparable(&title.name) && year == title.year {
        return None;
    }
    Some(Title {
        name,
        year,
        ..title.clone()
    })
}

/// [`find_ranked`] once more by the name `files` give, after the Title's own found nothing
/// (`miss`).
async fn by_files(
    source: &dyn MetadataSource,
    title: &Title,
    on_disk: &[(u32, u32)],
    files: FilesName,
    miss: NoMatch,
) -> Result<(Matched, bool), NoMatch> {
    if let FilesName::Several(names) = &files {
        let reason = format!(
            "{}; its files name {} titles: {}",
            miss.reason,
            names.len(),
            names.join(", ")
        );
        return Err(needs_pick(reason, miss.candidates));
    }
    let Some(by_files) = files_title(title, files) else {
        return Err(miss);
    };
    match find_ranked(source, &by_files, on_disk).await {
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

/// A Title that waits for a person's pick among `candidates`.
fn needs_pick(reason: String, candidates: Vec<TitleMetadata>) -> NoMatch {
    NoMatch {
        reason,
        candidates,
        needs_pick: true,
        kind: ErrorKind::Conflict,
        hint: None,
        retry_after: None,
        ids_tried: Vec::new(),
        refused: false,
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU64, Ordering};

    use bowerbird_core::fake::FakeMetadataSource;
    use bowerbird_core::id::TitleId;
    use bowerbird_core::{ExternalIds, Kind};
    use futures::future::BoxFuture;

    use super::*;

    fn title(name: &str, year: Option<u16>) -> Title {
        Title {
            id: TitleId::generate(),
            ..Title::new(Kind::Film, name, year)
        }
    }

    fn found(name: &str, year: u16, tmdb_id: u64) -> TitleMetadata {
        TitleMetadata {
            ids: ExternalIds {
                tmdb_id: Some(tmdb_id),
                ..ExternalIds::default()
            },
            ..TitleMetadata::new(Kind::Film, name, Some(year))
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
            ("Dune: Part Two", None, &dunes, Pick::Near(&dunes[2])),
            (
                "Spider Man No Way Home",
                None,
                &spider_man,
                Pick::Near(&spider_man[0]),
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

    /// A Search row from the relay still carries the names a folder is matched by.
    #[test]
    fn matching_by_folder_name_still_works_on_a_search_answer() {
        let mut lantern = found("Copper Lantern", 2031, 900_201);
        lantern.original_name = Some("La Lanterne de Cuivre".into());
        lantern.aliases = vec!["The Copper Lamp".into()];
        lantern.overview = Some("A keeper and a ledger.".into());
        let older = found("Copper Lantern", 1988, 900_202);
        let bytes = bowerbird_metadata_api::relay::encode_search(&[lantern, older]).unwrap();
        let rows = bowerbird_metadata_api::relay::decode_search(&bytes).unwrap();
        for folder in ["La Lanterne de Cuivre", "The Copper Lamp", "Copper Lantern"] {
            let picked = match pick(&title(folder, Some(2031)), &rows) {
                Pick::One(picked) | Pick::Near(picked) => picked.ids.tmdb_id,
                other => panic!("{folder}: {other:?}"),
            };
            assert_eq!(picked, Some(900_201), "{folder}");
        }
    }

    #[test]
    fn an_original_name_agrees_like_a_name() {
        let mut heist = found("Money Heist", 2017, 71_446);
        heist.original_name = Some("La casa de papel".into());
        let same_name = found("La casa de papel", 2017, 345_514);
        assert_eq!(
            pick(&title("la casa de papel", None), &[heist.clone()]),
            Pick::Near(&heist)
        );
        assert!(
            matches!(
                pick(&title("La casa de papel", None), &[heist, same_name]),
                Pick::Several { agree, .. } if agree.len() == 2
            ),
            "one by its name, one by its original name"
        );
    }

    /// The best known Title takes the plain name; the others get their id in it.
    #[test]
    fn an_exact_tie_takes_the_sources_first() {
        let halloweens = [
            found("Halloween", 2007, 2082),
            found("Halloween", 2007, 900_001),
            found("Halloween", 1978, 948),
        ];
        let shows: Vec<TitleMetadata> = (halloweens.iter())
            .map(|t| TitleMetadata {
                kind: Kind::Show,
                ..t.clone()
            })
            .collect();
        assert_eq!(
            pick(&title("halloween", Some(2007)), &halloweens),
            Pick::Tie(vec![&halloweens[0], &halloweens[1]])
        );
        assert_eq!(
            pick(&show_title("Halloween", None), &shows),
            Pick::Tie(shows.iter().collect())
        );
        // A film with no year: remakes share names.
        assert_eq!(
            several(pick(&title("Halloween", None), &halloweens)),
            ["Halloween"; 3]
        );
        // A year off, a stripped suffix or an alias is not exact: a person's call.
        assert_eq!(
            several(pick(&title("Halloween", Some(2008)), &halloweens)),
            ["Halloween"; 2]
        );
        let suffixed = [
            found("Halloween (2007)", 2007, 1),
            found("Halloween (US)", 2007, 2),
        ];
        assert_eq!(
            several(pick(&title("Halloween", Some(2007)), &suffixed)),
            ["Halloween (2007)", "Halloween (US)"]
        );
        let mut aliased = found("All Hallows", 2007, 3);
        aliased.aliases = vec!["Halloween".into()];
        let mut also = found("Hallows Eve", 2007, 4);
        also.aliases = vec!["Halloween".into()];
        let aliased = [aliased, also];
        assert_eq!(
            several(pick(&title("Halloween", Some(2007)), &aliased)),
            ["All Hallows", "Hallows Eve"]
        );
    }

    /// What a person confirms at the import: only an exact and single result is sure, and a tie
    /// a Want would break itself is theirs.
    #[test]
    fn only_one_exact_result_fits_for_sure() {
        let films = [
            found("Halloween", 2007, 1),
            found("Halloween", 2007, 2),
            found("Dune", 2021, 3),
        ];
        let fits = |name, year| {
            let Fit { sure, ids } = fit(Kind::Film, name, Some(year), &films);
            (sure, ids.iter().filter_map(|ids| ids.tmdb_id).collect())
        };
        assert_eq!(fits("Dune", 2021), (Sure::Yes, vec![3]));
        assert_eq!(fits("Dune", 2020), (Sure::No, vec![3]));
        assert_eq!(fits("Halloween", 2007), (Sure::Several, vec![1, 2]));
        assert_eq!(fits("Dune", 1984), (Sure::None, vec![]));
    }

    /// A result that agrees only by an alias or a suffix never turns an exact match
    /// into a question.
    #[test]
    fn an_exact_name_and_year_wins_over_an_alias_or_a_suffix() {
        let mut iron_tide = found("Iron Tide", 1994, 2);
        iron_tide.aliases = vec!["Velocity".into()];
        let films = [found("Velocity", 1994, 1), iron_tide];
        assert_eq!(
            pick(&title("Velocity", Some(1994)), &films),
            Pick::One(&films[0])
        );
        let suffixed = [
            found("Halloween (US)", 2007, 1),
            found("Halloween", 2007, 2),
        ];
        assert_eq!(
            pick(&title("Halloween", Some(2007)), &suffixed),
            Pick::One(&suffixed[1])
        );

        let mut comic = show("Lantern: Motion Comic", 2008, 4, 1, 12);
        comic.aliases = vec!["Lantern".into()];
        let shows = [show("Lantern", 2019, 3, 1, 10), comic];
        assert_eq!(
            pick(&show_title("Lantern", None), &shows),
            Pick::One(&shows[0])
        );
        // A show with no year keeps its suffixed namesakes beside the exact one.
        let streets = [
            show("Copper Street (2009)", 2009, 5, 1, 1),
            show("Copper Street", 1975, 6, 1, 1),
        ];
        assert_eq!(
            several(pick(&show_title("Copper Street", None), &streets)),
            ["Copper Street (2009)", "Copper Street"]
        );
    }

    #[test]
    fn namesakes_place_the_match_among_its_name_and_year() {
        let halloweens = [
            found("Halloween", 2007, 2082),
            found("Halloween", 1978, 948),
            found("Halloween (2007)", 2007, 900_001),
        ];
        let place = |at: usize| namesakes(&halloweens[at], &halloweens);
        assert_eq!(place(0), Some(Namesakes { place: 1, of: 2 }));
        assert_eq!(place(2), Some(Namesakes { place: 2, of: 2 }));
        assert_eq!(
            place(1),
            Some(Namesakes { place: 1, of: 1 }),
            "alone in its year"
        );
        let elsewhere = found("Halloween", 2007, 5);
        assert_eq!(namesakes(&elsewhere, &halloweens), None, "not among them");
    }

    /// A lookup by id cannot see namesakes; the search after it does, at one more call.
    #[tokio::test]
    async fn a_want_matched_by_id_learns_its_place_from_one_search() {
        let source = Counted {
            source: FakeMetadataSource {
                titles: vec![
                    found("Halloween", 2007, 2082),
                    found("Halloween", 2007, 900_001),
                ],
            },
            sent: AtomicU64::new(0),
        };
        let mut want = title("Halloween", Some(2007));
        want.ids.tmdb_id = Some(900_001);
        let matched = find_for_want(&source, &want).await.unwrap();
        assert_eq!(matched.metadata.ids.tmdb_id, Some(900_001));
        assert_eq!(matched.namesakes, Some(Namesakes { place: 2, of: 2 }));
        assert_eq!(source.requests_sent(), 2, "a lookup and a search");

        // The worker's lookup for an adopted Title is all.
        source.sent.store(0, Ordering::Relaxed);
        let adopted = find(&source, &want, &[]).await.unwrap();
        assert_eq!(adopted.namesakes, None);
        assert_eq!(source.requests_sent(), 1);

        // No id: the search that picks places it too.
        want.ids = ExternalIds::default();
        let picked = find_for_want(&source, &want).await.unwrap();
        assert_eq!(picked.metadata.ids.tmdb_id, Some(2082));
        assert_eq!(picked.namesakes, Some(Namesakes { place: 1, of: 2 }));
    }

    struct Counted {
        source: FakeMetadataSource,
        sent: AtomicU64,
    }

    impl MetadataSource for Counted {
        fn search<'a>(
            &'a self,
            query: &'a TitleQuery,
        ) -> futures::future::BoxFuture<'a, Result<Vec<TitleMetadata>, OperationError>> {
            self.sent.fetch_add(1, Ordering::Relaxed);
            self.source.search(query)
        }

        fn lookup<'a>(
            &'a self,
            kind: Kind,
            ids: &'a ExternalIds,
        ) -> futures::future::BoxFuture<'a, Result<TitleMetadata, OperationError>> {
            self.sent.fetch_add(1, Ordering::Relaxed);
            self.source.lookup(kind, ids)
        }

        fn requests_sent(&self) -> u64 {
            self.sent.load(Ordering::Relaxed)
        }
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
            Pick::Near(&streets[0])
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
            Pick::Near(&lights[0])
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
            Pick::Near(&lady[0])
        );
    }

    #[test]
    fn a_year_one_off_agrees_only_when_alone_and_nothing_has_the_year() {
        let one = [found("Glass Harbour", 2015, 6)];
        assert_eq!(
            pick(&title("Glass Harbour", Some(2014)), &one),
            Pick::Near(&one[0])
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

    /// Searching answers every show, as TheTVDB answers suffixed names; a lookup answers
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
                tvdb_id: None,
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
        assert_eq!(matched.map(|m| m.metadata.ids.tvdb_id).ok(), Some(Some(10)));
        assert_eq!(source.requests_sent(), 2, "one lookup per show of the name");

        // Both could hold season one's files: a question, never the older show.
        let miss = find(&source, &show_title("Copper Street", None), &[(1, 1)]).await;
        let miss = miss.err().map(|m| (m.needs_pick, m.candidates.len()));
        assert_eq!(miss, Some((true, 2)));
    }

    /// An exact tie of shows asks the files on disk first, then takes the source's first.
    #[tokio::test]
    async fn a_show_tie_takes_the_one_that_holds_the_files_else_the_first() {
        let source = Shows {
            shows: vec![
                show("Copper Street", 2005, 10, 1, 22),
                show("Copper Street", 2005, 11, 13, 22),
            ],
            ..Shows::default()
        };
        let title = show_title("Copper Street", Some(2005));
        let matched = find(&source, &title, &[(7, 3)]).await.ok();
        assert_eq!(
            matched.map(|m| (m.metadata.ids.tvdb_id, m.namesakes)),
            Some((Some(11), Some(Namesakes { place: 2, of: 2 })))
        );
        let matched = find(&source, &title, &[(1, 1)]).await.ok();
        assert_eq!(matched.map(|m| m.metadata.ids.tvdb_id), Some(Some(10)));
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
        assert_eq!(matched.map(|m| m.metadata.ids.tvdb_id).ok(), Some(Some(10)));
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

    /// Finds a title whose name contains the query, listing its aliases as TheTVDB does, and
    /// counts every call.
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

        fn search_lists_aliases(&self, _: Kind) -> bool {
            true
        }
    }

    fn tmdb_show(name: &str, year: u16, tmdb_id: u64) -> TitleMetadata {
        TitleMetadata {
            kind: Kind::Show,
            ..found(name, year, tmdb_id)
        }
    }

    fn catalog() -> Counting {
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
        let source = catalog();
        let title = Title {
            kind,
            ..title(name, year)
        };
        let found = find_adopted(&source, &title, &[], by_files).await;
        let id = found.map(|t| t.metadata.ids.tmdb_id.unwrap_or_default());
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

        // An exact tie takes the source's first, never the files' name.
        let other = files("Harbour Lights", Some(2011));
        let (found, calls) = adopted("The Depot", None, Kind::Show, other).await;
        assert_eq!((found.unwrap(), calls), (4, 2), "search, lookup");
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
            "the metadata source found nothing; its files name 2 titles: Harbour Lights, Copper Street"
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

    /// A source lists one show per country under one name.
    #[tokio::test]
    async fn every_namesake_up_to_eight_is_checked_against_the_episodes() {
        let mut shows = vec![show("Late Hour Live", 1975, 30, 50, 5)];
        for (id, country) in (31..).zip(["FR", "FI", "JP"]) {
            shows.push(show(
                &format!("Late Hour Live ({country})"),
                2012,
                id,
                2,
                10,
            ));
        }
        let source = Shows {
            shows: shows.clone(),
            ..Shows::default()
        };
        let title = show_title("Late Hour Live", None);
        let on_disk = [(49, 3), (50, 2)];
        let matched = find(&source, &title, &on_disk).await;
        assert_eq!(matched.map(|m| m.metadata.ids.tvdb_id).ok(), Some(Some(30)));
        assert_eq!(source.requests_sent(), 4);

        for (id, country) in (40..).zip(["DE", "NL", "SE", "NO", "DK"]) {
            shows.push(show(&format!("Late Hour Live ({country})"), 2015, id, 1, 1));
        }
        let source = Shows {
            shows,
            ..Shows::default()
        };
        let miss = find(&source, &title, &on_disk).await.unwrap_err();
        assert!(miss.needs_pick, "{miss:?}");
        assert_eq!(miss.reason, "9 results have this name, over 8 to look up");
        assert_eq!(source.requests_sent(), 0, "no lookup");
    }

    /// The TheTVDB id a scanned show folder gets, as the worker matches it.
    async fn adopted_show(
        source: &Shows,
        folder: &str,
        files: &str,
        on_disk: &[(u32, u32)],
    ) -> Result<u64, NoMatch> {
        let title = show_title(folder, None);
        let files = FilesName::One {
            name: files.into(),
            year: None,
        };
        let matched = find_adopted(source, &title, on_disk, files).await?;
        Ok(matched.metadata.ids.tvdb_id.unwrap_or_default())
    }

    /// The files' name outranks a folder name that agrees only by a suffix or an
    /// alias.
    #[tokio::test]
    async fn the_files_name_outranks_a_near_match_by_the_folder() {
        let q_files = Shows {
            shows: vec![
                show("Q-Files (2027)", 2027, 50, 1, 10),
                show("The Q-Files", 1993, 51, 11, 24),
            ],
            ..Shows::default()
        };
        let on_disk = [(1, 1), (11, 6)];
        let matched = adopted_show(&q_files, "Q-Files", "The Q-Files", &on_disk).await;
        assert_eq!(matched.ok(), Some(51));

        let mut four_body = show("Four-Body", 2023, 52, 1, 8);
        four_body.aliases = vec!["Four-Body Problem".into()];
        let source = Shows {
            shows: vec![four_body, show("4 Body Problem", 2024, 53, 1, 8)],
            ..Shows::default()
        };
        let on_disk = [(1, 1), (1, 8)];
        let matched = adopted_show(&source, "Four-Body Problem", "4 Body Problem", &on_disk).await;
        assert_eq!(matched.ok(), Some(53));
    }

    #[tokio::test]
    async fn a_near_match_that_lacks_the_episodes_or_differs_from_the_files_is_a_question() {
        let source = Shows {
            shows: vec![show("Q-Files (2027)", 2027, 50, 1, 10)],
            ..Shows::default()
        };
        // The files give the folder's own name: only the episodes can say no.
        let miss = adopted_show(&source, "Q-Files", "Q-Files", &[(1, 1), (2, 1), (3, 1)])
            .await
            .unwrap_err();
        assert!(miss.needs_pick, "{miss:?}");
        assert_eq!(
            miss.reason,
            "Q-Files (2027): near match, lacks 2 of 3 episodes on disk, S02E01 first"
        );
        let held = adopted_show(&source, "Q-Files", "Q-Files", &[(1, 1)]).await;
        assert_eq!(held.ok(), Some(50), "it lists them: taken");

        let mut other = show("The Q-Files (UK)", 1993, 51, 1, 10);
        other.aliases = vec!["Q Files Classic".into()];
        let source = Shows {
            shows: vec![show("Q-Files (2027)", 2027, 50, 1, 10), other],
            ..Shows::default()
        };
        let miss = adopted_show(&source, "Q-Files", "The Q-Files", &[(1, 1)])
            .await
            .unwrap_err();
        assert!(miss.needs_pick, "{miss:?}");
        assert_eq!(miss.candidates.len(), 2);
    }

    /// Every episode of seasons 1 to `seasons` of `episodes` each, then `extra`.
    fn episodes(seasons: u32, episodes: u32, extra: &[(u32, u32)]) -> Vec<(u32, u32)> {
        let listed = (1..=seasons).flat_map(|season| (1..=episodes).map(move |n| (season, n)));
        listed.chain(extra.iter().copied()).collect()
    }

    /// The source files the newest season under a separate show.
    #[tokio::test]
    async fn a_near_match_lacking_a_few_episodes_of_a_newer_season_is_taken() {
        let source = Shows {
            shows: vec![show("Copper Street (2005)", 2005, 60, 9, 17)],
            ..Shows::default()
        };
        let on_disk = episodes(9, 17, &[(10, 1), (10, 2)]);
        assert_eq!(on_disk.len(), 155);
        let matched = adopted_show(&source, "Copper Street", "Copper Street", &on_disk).await;
        assert_eq!(matched.ok(), Some(60));

        // The same 2 inside the last season it lists: a question.
        let on_disk = episodes(9, 17, &[(9, 18), (9, 19)]);
        let miss = adopted_show(&source, "Copper Street", "Copper Street", &on_disk)
            .await
            .unwrap_err();
        assert!(miss.needs_pick, "{miss:?}");
        assert_eq!(
            miss.reason,
            "Copper Street (2005): near match, lacks 2 of 155 episodes on disk, S09E18 first"
        );

        // Past 1 in 50: 4 of 155.
        let on_disk = episodes(9, 17, &[(10, 1), (10, 2), (10, 3), (10, 4)]);
        let miss = adopted_show(&source, "Copper Street", "Copper Street", &on_disk).await;
        assert!(miss.is_err_and(|miss| miss.needs_pick));
    }

    #[tokio::test]
    async fn a_namesake_listing_fewer_seasons_than_the_files_span_is_a_question() {
        let source = Shows {
            shows: vec![show("Copper Street (2027)", 2027, 61, 1, 17)],
            ..Shows::default()
        };
        let on_disk = episodes(9, 17, &[(10, 1), (10, 2)]);
        let miss = adopted_show(&source, "Copper Street", "Copper Street", &on_disk)
            .await
            .unwrap_err();
        assert!(miss.needs_pick, "{miss:?}");
        assert_eq!(
            miss.reason,
            "Copper Street (2027): near match, lacks 138 of 155 episodes on disk, S02E01 first"
        );
    }
}
