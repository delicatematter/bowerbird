//! Local search: `title_search` with `local: true` ranks what Bowerbird already knows by
//! name and never asks the Metadata source, so the search bar can answer every keystroke.
//! It knows every Title row and the Metadata source's recent search answers (the Searched
//! cache). An offline title index would be a third source in [`local`], with no change
//! to the operation.

use std::cmp::Ordering;
use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use bowerbird_cache::{CacheError, Caches, MemoryCache};
use bowerbird_core::Kind;
use bowerbird_core::plugin::{TitleFacts, TitleMetadata};
use bowerbird_core::title::comparable;
use bowerbird_store::want::KnownTitle;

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

struct Ranked {
    rank: Rank,
    /// Title rows before the Searched cache's, at one rank.
    ours: bool,
    sort_name: String,
    found: Found,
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
        ranked.push(Ranked {
            rank,
            ours: true,
            sort_name: names.swap_remove(0).whole,
            found: found_of(known),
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
        Some(Ranked {
            rank,
            ours: false,
            sort_name: whole.clone(),
            found: Found {
                title: TitleMetadata::clone(title),
                known: None,
            },
        })
    });
    ranked.extend(answers);
    ranked.sort_by(|a, b| {
        a.rank
            .cmp(&b.rank)
            .then(b.ours.cmp(&a.ours))
            .then_with(|| a.sort_name.cmp(&b.sort_name))
            .then_with(|| compare_years(a, b))
    });
    ranked.truncate(query.limit);
    ranked.into_iter().map(|ranked| ranked.found).collect()
}

/// Newest first: the remake before the original of the same name.
fn compare_years(a: &Ranked, b: &Ranked) -> Ordering {
    b.found.title.year.cmp(&a.found.title.year)
}

fn found_of(known: KnownTitle) -> Found {
    let KnownTitle {
        title,
        want_id,
        held,
    } = known;
    Found {
        known: Some(Known {
            title_id: title.id,
            want_id,
            held,
            want_state: None,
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

    #[test]
    fn accents_and_ampersands_rank_as_spelled_plainly() {
        let names = Names::new("Amélie & Co");
        assert_eq!(names.rank(&comparable("amelie and")), Some(Rank::Start));
        assert_eq!(names.rank("co"), Some(Rank::Word));
    }
}
