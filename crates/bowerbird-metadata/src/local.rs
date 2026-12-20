//! Local search: `title_search` with `local: true` ranks what Bowerbird already knows by
//! name and never asks the Metadata source, so the search bar can answer every keystroke.
//! It knows every Title row and the Metadata source's recent search answers (the Searched
//! cache).

use std::cmp::{Ordering, Reverse};
use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use bowerbird_cache::{CacheError, Caches, MemoryCache};
use bowerbird_core::Kind;
use bowerbird_core::plugin::{TitleFacts, TitleMetadata};
use bowerbird_core::title::comparable;
use bowerbird_wants::want::KnownTitle;

use crate::operations::{Found, Known};

/// About TMDB's own File cache lifetime; their terms allow far longer.
const SEARCHED_TTL: Duration = Duration::from_secs(24 * 3600);
/// A few hundred searches' answers: enough to remember a session's typing.
const SEARCHED_MAX: usize = 5000;

/// Films and shows share TMDB ids only within their kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct SearchedKey {
    show: bool,
    tmdb_id: u64,
}

/// One search answer of the Metadata source, with its names ready to rank.
#[derive(Clone)]
pub(crate) struct Searched {
    title: Arc<TitleMetadata>,
    names: Arc<[Names]>,
}

/// A Title row with no TMDB id, as a search answer would name it.
#[derive(PartialEq, Eq, Hash)]
struct UnmatchedKey {
    show: bool,
    name: String,
    year: Option<u16>,
}

pub(crate) type SearchedCache = MemoryCache<SearchedKey, Searched>;

pub(crate) fn searched_cache(caches: &Caches) -> Result<SearchedCache, CacheError> {
    caches.memory_cache("searched_titles", SEARCHED_TTL, SEARCHED_MAX)
}

/// Keeps what the Metadata source answered, for local search to find.
pub(crate) fn remember(cache: &SearchedCache, found: &[Found]) {
    for result in found {
        let Some(tmdb_id) = result.title.ids.tmdb_id else {
            continue;
        };
        let title = &result.title;
        let mut names = vec![Names::new(&title.name)];
        names.extend(title.original_name.as_deref().map(Names::new));
        let key = SearchedKey {
            show: title.kind.is_show(),
            tmdb_id,
        };
        let searched = Searched {
            title: Arc::new(title.clone()),
            names: names.into(),
        };
        cache.insert(key, searched);
    }
}

/// How well a name fits what was typed; better first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Rank {
    /// The whole name, as `title::comparable` sees it.
    Exact,
    /// The start of the name.
    Start,
    /// The start of a later word in it.
    Word,
}

/// A name in the comparable forms ranking reads: the whole, then from each later word on.
#[derive(Debug, Clone)]
pub(crate) struct Names {
    whole: String,
    words: Vec<String>,
}

impl Names {
    pub(crate) fn new(name: &str) -> Self {
        let mut words = Vec::new();
        let mut in_word = false;
        for (at, c) in name.char_indices() {
            let letter = c.is_alphanumeric();
            if letter && !in_word && at > 0 {
                let rest = comparable(&name[at..]);
                if !rest.is_empty() {
                    words.push(rest);
                }
            }
            in_word = letter;
        }
        Self {
            whole: comparable(name),
            words,
        }
    }

    /// `typed` is already comparable and not empty.
    pub(crate) fn rank(&self, typed: &str) -> Option<Rank> {
        if self.whole == typed {
            Some(Rank::Exact)
        } else if self.whole.starts_with(typed) {
            Some(Rank::Start)
        } else if self.words.iter().any(|word| word.starts_with(typed)) {
            Some(Rank::Word)
        } else {
            None
        }
    }
}

fn best(names: &[Names], typed: &str) -> Option<Rank> {
    names.iter().filter_map(|names| names.rank(typed)).min()
}

/// What local search looks for.
pub(crate) struct Query<'a> {
    /// Films, or every show Kind; `None`: both.
    pub kind: Option<Kind>,
    pub name: &'a str,
    pub year: Option<u16>,
    pub limit: usize,
}

/// Where a search result stands; lower first. The one ranking of every search answer, films
/// and shows alike (BEHAVIORS 1.9): the name's fit, the asked year, a Title Bowerbird has,
/// then the more Votes. Where the source counts no Votes, each language it names the title
/// in stands in for `VOTES_PER_NAME_LANGUAGE`; with neither, zero.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
struct SearchOrder {
    fit: Rank,
    other_year: bool,
    not_ours: bool,
    votes: Reverse<u64>,
}

impl SearchOrder {
    fn new(fit: Rank, year: Option<u16>, found: &Found) -> Self {
        Self {
            fit,
            other_year: year.is_some_and(|asked| found.title.year != Some(asked)),
            not_ours: found.known.is_none(),
            votes: Reverse(votes(&found.title.facts)),
        }
    }
}

/// See docs/architecture/metadata.md: TheTVDB counts no Votes (#2031).
const VOTES_PER_NAME_LANGUAGE: u64 = 500;

fn votes(facts: &TitleFacts) -> u64 {
    (facts.votes)
        .or_else(|| {
            facts
                .name_languages
                .map(|n| u64::from(n) * VOTES_PER_NAME_LANGUAGE)
        })
        .unwrap_or(0)
}

struct Ranked {
    order: SearchOrder,
    sort_name: String,
    found: Found,
}

impl Ranked {
    /// Search order, name, newest year, then each id. Total: equal keys would keep the Searched
    /// cache's hash order, which changes between calls.
    fn order(&self, other: &Self) -> Ordering {
        let (a, b) = (&self.found, &other.found);
        self.order
            .cmp(&other.order)
            .then_with(|| self.sort_name.cmp(&other.sort_name))
            .then_with(|| b.title.year.cmp(&a.title.year))
            .then_with(|| identity(a).cmp(&identity(b)))
    }
}

fn identity(found: &Found) -> impl Ord + '_ {
    let ids = &found.title.ids;
    (
        found.title.kind.is_show(),
        ids.tmdb_id,
        ids.tvdb_id,
        ids.imdb_id.as_deref(),
        found.known.as_ref().map(|known| &known.title_id),
    )
}

/// Title rows and the Searched cache's answers, ranked; each title once. A Title row wins
/// over a search answer with its TMDB id, or, while it has none, its Kind, name and year.
pub(crate) fn local(
    titles: Vec<KnownTitle>,
    searched: &SearchedCache,
    query: &Query<'_>,
) -> Vec<Found> {
    let typed = comparable(query.name);
    if typed.is_empty() {
        return Vec::new();
    }
    let fits = |kind: Kind, year: Option<u16>| {
        query
            .kind
            .is_none_or(|asked| asked.is_show() == kind.is_show())
            && query.year.is_none_or(|asked| year == Some(asked))
    };
    let mut ids: HashSet<SearchedKey> = HashSet::new();
    let mut unmatched: HashSet<UnmatchedKey> = HashSet::new();
    let mut ranked: Vec<Ranked> = Vec::new();
    for known in titles {
        let title = &known.title;
        let show = title.kind.is_show();
        let mut names = vec![Names::new(&title.name)];
        match title.ids.tmdb_id {
            Some(tmdb_id) => {
                ids.insert(SearchedKey { show, tmdb_id });
            }
            None => {
                unmatched.insert(UnmatchedKey {
                    show,
                    name: names[0].whole.clone(),
                    year: title.year,
                });
            }
        }
        if !fits(title.kind, title.year) {
            continue;
        }
        names.extend(title.aliases.iter().map(|alias| Names::new(alias)));
        let Some(rank) = best(&names, &typed) else {
            continue;
        };
        let found = found_of(known);
        ranked.push(Ranked {
            order: SearchOrder::new(rank, query.year, &found),
            sort_name: names.swap_remove(0).whole,
            found,
        });
    }
    let answers = searched.filter_map(|key, searched| {
        let title = &searched.title;
        let whole = &searched.names.first()?.whole;
        if ids.contains(key)
            || unmatched.contains(&UnmatchedKey {
                show: key.show,
                name: whole.clone(),
                year: title.year,
            })
            || !fits(title.kind, title.year)
        {
            return None;
        }
        let rank = best(&searched.names, &typed)?;
        let found = Found {
            title: TitleMetadata::clone(title),
            known: None,
        };
        Some(Ranked {
            order: SearchOrder::new(rank, query.year, &found),
            sort_name: whole.clone(),
            found,
        })
    });
    ranked.extend(answers);
    ranked.sort_by(Ranked::order);
    // Remembered answers fill only what our own Titles leave: as the Searched cache fills,
    // the same text must not lose its Library row to better-fitting strangers.
    let ours = ranked.iter().filter(|r| r.found.known.is_some()).count();
    let mut ours_left = query.limit;
    let mut others_left = query.limit.saturating_sub(ours);
    ranked.retain(|ranked| {
        let left = if ranked.found.known.is_some() {
            &mut ours_left
        } else {
            &mut others_left
        };
        let keep = *left > 0;
        *left = left.saturating_sub(1);
        keep
    });
    ranked.into_iter().map(|ranked| ranked.found).collect()
}

/// The Metadata sources' answers to `name` and `year`, films and shows together, by
/// `SearchOrder`. When any result fits the name, those that do not are left out; when none
/// does, the source matched on something we cannot see, so all stay. The sources' order
/// breaks the remaining ties.
pub(crate) fn rank_answer(found: Vec<Found>, name: &str, year: Option<u16>) -> Vec<Found> {
    let typed = comparable(name);
    let mut fitted: Vec<(Option<Rank>, Found)> = found
        .into_iter()
        .map(|found| {
            let title = &found.title;
            let names: Vec<Names> = std::iter::once(&title.name)
                .chain(&title.original_name)
                .chain(&title.aliases)
                .map(|name| Names::new(name))
                .collect();
            let rank = (!typed.is_empty()).then(|| best(&names, &typed)).flatten();
            (rank, found)
        })
        .collect();
    if fitted.iter().any(|(rank, _)| rank.is_some()) {
        fitted.retain(|(rank, _)| rank.is_some());
    }
    // After the retain every rank is set or none is, so a missing one ties.
    fitted.sort_by_cached_key(|(rank, found)| {
        SearchOrder::new(rank.unwrap_or(Rank::Word), year, found)
    });
    fitted.into_iter().map(|(_, found)| found).collect()
}

pub(crate) fn found_of(known: KnownTitle) -> Found {
    let KnownTitle {
        title,
        want_id,
        held,
        gone,
        kept,
    } = known;
    Found {
        known: Some(Known {
            removed: title.removed,
            title_id: title.id,
            want_id,
            held,
            gone,
            kept,
            want_state: None,
            ask_again: None,
        }),
        title: TitleMetadata {
            kind: title.kind,
            name: title.name,
            year: title.year,
            ids: title.ids,
            parts: Vec::new(),
            poster: title.poster,
            aliases: title.aliases,
            original_name: None,
            overview: None,
            status: None,
            facts: TitleFacts {
                show_type: title.show_type,
                ..TitleFacts::default()
            },
            orders: Vec::new(),
            language_names: title.language_names,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_ranks_whole_then_start_then_word() {
        let names = Names::new("Spider-Man: No Way Home");
        assert_eq!(names.rank("spidermannowayhome"), Some(Rank::Exact));
        assert_eq!(names.rank(&comparable("spider man")), Some(Rank::Start));
        assert_eq!(names.rank(&comparable("way home")), Some(Rank::Word));
        assert_eq!(names.rank("man"), Some(Rank::Word), "after the hyphen");
        assert_eq!(names.rank("ayhome"), None, "not mid-word");
    }

    fn answer(tmdb_id: u64, votes: Option<u64>) -> Found {
        Found {
            title: TitleMetadata {
                kind: Kind::Film,
                name: "Harbor Lights".into(),
                year: Some(2016),
                ids: bowerbird_core::ExternalIds {
                    tmdb_id: Some(tmdb_id),
                    ..Default::default()
                },
                parts: Vec::new(),
                poster: None,
                aliases: Vec::new(),
                original_name: None,
                overview: None,
                status: None,
                facts: TitleFacts {
                    votes,
                    ..TitleFacts::default()
                },
                orders: Vec::new(),
                language_names: Vec::new(),
            },
            known: None,
        }
    }

    /// #1897: one name and year tied on every key, so the hash map's walk ordered them.
    #[test]
    fn one_name_and_year_reads_the_better_known_first_every_time() {
        let query = Query {
            kind: None,
            name: "harbor lights",
            year: Some(2016),
            limit: 8,
        };
        let short = answer(900001, Some(3));
        let feature = answer(900002, Some(12000));
        let unrated = answer(900003, None);
        let twin = answer(900004, Some(3));
        let mut orders = HashSet::new();
        for remembered in [
            [&short, &feature, &unrated, &twin],
            [&unrated, &twin, &feature, &short],
            [&twin, &feature, &unrated, &short],
        ] {
            let dir = tempfile::tempdir().unwrap();
            let cache = searched_cache(&Caches::new(dir.path().to_owned())).unwrap();
            remember(&cache, &remembered.map(Found::clone));
            for _ in 0..3 {
                let found = local(Vec::new(), &cache, &query);
                let ids: Vec<_> = found.iter().map(|f| f.title.ids.tmdb_id).collect();
                orders.insert(ids);
            }
        }
        let orders: Vec<_> = orders.into_iter().collect();
        let best_known = [900002, 900001, 900004, 900003].map(Some).to_vec();
        assert_eq!(orders, [best_known]);
    }

    fn ours(name: &str) -> KnownTitle {
        KnownTitle {
            title: bowerbird_core::title::Title {
                id: bowerbird_core::id::TitleId::generate(),
                kind: Kind::Film,
                name: name.into(),
                year: Some(2004),
                ids: bowerbird_core::ExternalIds::default(),
                poster: None,
                aliases: Vec::new(),
                profile_id: None,
                locked: false,
                removed: false,
                needs_pick: false,
                tags: Vec::new(),
                show_type: None,
                status: None,
                namesakes: None,
                genre: None,
                rating: None,
                language_names: Vec::new(),
            },
            want_id: None,
            held: true,
            gone: false,
            kept: 0,
        }
    }

    /// The header search gave "In Library" on the first run and lost it once the Searched
    /// cache held more names starting with the text.
    #[test]
    fn a_library_title_stays_in_the_answer_as_the_searched_cache_fills() {
        let query = Query {
            kind: None,
            name: "treasure",
            year: None,
            limit: 8,
        };
        let dir = tempfile::tempdir().unwrap();
        let cache = searched_cache(&Caches::new(dir.path().to_owned())).unwrap();
        let first = local(vec![ours("National Treasure")], &cache, &query);
        assert_eq!(first.len(), 1);
        let strangers: Vec<_> = (0..12)
            .map(|n| {
                let mut found = answer(900_100 + n, Some(100));
                found.title.name = format!("Treasure {n}");
                found
            })
            .collect();
        remember(&cache, &strangers);
        let later = local(vec![ours("National Treasure")], &cache, &query);
        assert_eq!(later.len(), 8);
        assert!(
            later.iter().any(|found| found.known.is_some()),
            "the Library row is still listed"
        );
    }

    #[test]
    fn accents_and_ampersands_rank_as_spelled_plainly() {
        let names = Names::new("Amélie & Co");
        assert_eq!(names.rank(&comparable("amelie and")), Some(Rank::Start));
        assert_eq!(names.rank("co"), Some(Rank::Word));
    }
}
